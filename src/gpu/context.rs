use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::thread::ThreadId;

use vello_gpu::{Renderer, Resources, TextureBindings, TextureId};

use crate::canvas::{Canvas, Texture};
use crate::prim::Dimensions;
use crate::text::Fonts;
use crate::{Error, Result};

/// Every canvas and texture purple creates uses this format, so a single
/// vello renderer can draw into all of them and sample all of them.
pub const CANVAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Handle to the GPU shared by every canvas, texture and (later) window.
///
/// Cheap to clone: it is an `Arc` around the device, queue and the one
/// vello renderer. Clone it into whatever needs it.
#[derive(Clone)]
pub struct Gpu {
	pub(crate) inner: Arc<GpuInner>,
}

pub(crate) struct GpuInner {
	/// Kept so windows can create surfaces. `None` for [`Gpu::from_wgpu`].
	#[cfg_attr(not(feature = "window"), allow(dead_code))]
	pub(crate) instance: Option<(wgpu::Instance, wgpu::Adapter)>,
	pub(crate) device: wgpu::Device,
	pub(crate) queue: wgpu::Queue,
	/// One vello renderer (with its glyph and image caches) per thread
	/// that creates canvases, so windows on their own threads don't
	/// contend over one. Entries die with the last canvas using them.
	cores: Mutex<Vec<(ThreadId, Weak<Mutex<RenderCore>>)>>,
	/// Every live `Texture`, so any canvas can draw any other. Read-locked
	/// while rendering, write-locked to add or remove a texture.
	bindings: RwLock<TextureBindings>,
	next_texture_id: AtomicU64,
	fonts: Fonts,
	/// Serializes submits, presents and surface reconfiguration (see [`Gpu::submit`]).
	submit: Mutex<()>,
	/// WebGL2 only: the canvas the context was made on, until a window adopts it.
	#[cfg(target_arch = "wasm32")]
	web_canvas: Mutex<Option<(web_sys::HtmlCanvasElement, wgpu::Surface<'static>)>>,
}

/// A vello renderer and the caches that belong to it. A canvas keeps the
/// core it was made with: its scene refers to glyphs in that core's atlas.
pub(crate) struct RenderCore {
	pub(crate) renderer: Renderer,
	/// Glyph atlas and image cache for the canvases using this core.
	pub(crate) resources: Resources,
}

pub(crate) type SharedCore = Arc<Mutex<RenderCore>>;

/// How [`Gpu::new_with`] picks a GPU.
#[derive(Clone, Debug)]
pub struct GpuOptions {
	/// Which wgpu backends may be used. Default: all compiled in (overridable
	/// with the `WGPU_BACKEND` environment variable on native).
	pub backends: wgpu::Backends,
	pub power_preference: wgpu::PowerPreference,
}

impl Default for GpuOptions {
	fn default() -> Self {
		Self {
			backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all()),
			power_preference: wgpu::PowerPreference::HighPerformance,
		}
	}
}

impl GpuOptions {
	/// Only WebGL2 on the web (to test the fallback); Vulkan/Metal/DX12/GL stay as given on native.
	pub fn force_webgl(mut self) -> Self {
		self.backends.remove(wgpu::Backends::BROWSER_WEBGPU);
		self
	}
}

impl Gpu {
	/// Request an adapter and device with default settings.
	///
	/// On the web this uses WebGPU when the browser really supports it and
	/// falls back to WebGL2 otherwise. WebGL2 can only present to the canvas
	/// its context was made on, so purple makes that canvas here and the
	/// first window adopts it (see [`WindowConfig::canvas_id`](crate::window::WindowConfig::canvas_id)).
	pub async fn new() -> Result<Self> {
		Self::new_with(GpuOptions::default()).await
	}

	pub async fn new_with(options: GpuOptions) -> Result<Self> {
		#[cfg_attr(not(target_arch = "wasm32"), allow(unused_mut))]
		let mut backends = options.backends;
		#[cfg(target_arch = "wasm32")]
		if backends.contains(wgpu::Backends::BROWSER_WEBGPU) && !wgpu::util::is_browser_webgpu_supported().await {
			backends.remove(wgpu::Backends::BROWSER_WEBGPU);
		}
		let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
		desc.backends = backends;
		let instance = wgpu::Instance::new(desc);

		// WebGL2 picks its adapter from a surface, so make a canvas for it.
		#[cfg(target_arch = "wasm32")]
		let web_canvas = if backends.contains(wgpu::Backends::BROWSER_WEBGPU) {
			None
		} else {
			let canvas = web::create_canvas()?;
			let surface = instance
				.create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
				.map_err(|e| Error::NoAdapter(format!("WebGL2 is not available: {e}")))?;
			Some((canvas, surface))
		};
		#[cfg(target_arch = "wasm32")]
		let compatible_surface = web_canvas.as_ref().map(|(_, surface)| surface);
		#[cfg(not(target_arch = "wasm32"))]
		let compatible_surface = None;

		let adapter = instance
			.request_adapter(&wgpu::RequestAdapterOptions {
				power_preference: options.power_preference,
				compatible_surface,
				force_fallback_adapter: false,
				apply_limit_buckets: false,
			})
			.await
			.map_err(|e| Error::NoAdapter(e.to_string()))?;
		let (device, queue) = adapter
			.request_device(&wgpu::DeviceDescriptor {
				label: Some("purple"),
				required_features: wgpu::Features::empty(),
				required_limits: adapter.limits(),
				memory_hints: Default::default(),
				trace: wgpu::Trace::Off,
				experimental_features: wgpu::ExperimentalFeatures::disabled(),
			})
			.await
			.map_err(|e| Error::RequestDevice(e.to_string()))?;
		let gpu = Self::from_parts(Some((instance, adapter)), device, queue);
		#[cfg(target_arch = "wasm32")]
		{
			*gpu.inner.web_canvas.lock().unwrap_or_else(|e| e.into_inner()) = web_canvas;
		}
		Ok(gpu)
	}

	/// The backend in use (Vulkan, Metal, Dx12, Gl, BrowserWebGpu), if known.
	pub fn backend(&self) -> Option<wgpu::Backend> {
		self.inner
			.instance
			.as_ref()
			.map(|(_, adapter)| adapter.get_info().backend)
	}

	/// The adapter's name, driver and backend, if known.
	pub fn adapter_info(&self) -> Option<wgpu::AdapterInfo> {
		self.inner.instance.as_ref().map(|(_, adapter)| adapter.get_info())
	}

	/// Whether this GPU can only present to a single canvas (WebGL2 on the web).
	pub fn single_canvas(&self) -> bool {
		cfg!(target_arch = "wasm32") && self.backend() == Some(wgpu::Backend::Gl)
	}

	/// Hand the WebGL2 canvas and its surface to the first window.
	#[cfg(target_arch = "wasm32")]
	#[cfg_attr(not(feature = "window"), allow(dead_code))]
	pub(crate) fn take_web_canvas(&self) -> Option<(web_sys::HtmlCanvasElement, wgpu::Surface<'static>)> {
		self.inner.web_canvas.lock().unwrap_or_else(|e| e.into_inner()).take()
	}

	/// Blocking version of [`Gpu::new`] for native targets.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn new_blocking() -> Result<Self> {
		pollster::block_on(Self::new())
	}

	/// Use a device you already have, e.g. to draw into another engine's frames.
	///
	/// A `Gpu` made this way can't open purple windows (no instance or adapter
	/// to create surfaces with); use [`Gpu::from_wgpu_with_adapter`] for that.
	pub fn from_wgpu(device: wgpu::Device, queue: wgpu::Queue) -> Self {
		Self::from_parts(None, device, queue)
	}

	/// Use your own instance, adapter and device, keeping window support.
	pub fn from_wgpu_with_adapter(
		instance: wgpu::Instance,
		adapter: wgpu::Adapter,
		device: wgpu::Device,
		queue: wgpu::Queue,
	) -> Self {
		Self::from_parts(Some((instance, adapter)), device, queue)
	}

	fn from_parts(instance: Option<(wgpu::Instance, wgpu::Adapter)>, device: wgpu::Device, queue: wgpu::Queue) -> Self {
		Self {
			inner: Arc::new(GpuInner {
				instance,
				device,
				queue,
				cores: Mutex::new(Vec::new()),
				bindings: RwLock::new(TextureBindings::new()),
				next_texture_id: AtomicU64::new(1),
				fonts: Fonts::new(),
				submit: Mutex::new(()),
				#[cfg(target_arch = "wasm32")]
				web_canvas: Mutex::new(None),
			}),
		}
	}

	/// The shared font collection.
	pub fn fonts(&self) -> &Fonts {
		&self.inner.fonts
	}

	/// Submit command buffers. Use this instead of `queue().submit` when
	/// windows run on their own threads: reconfiguring a window's surface
	/// (on resize) waits for the GPU to go idle and fails if another thread
	/// submits during that wait, so submits and reconfigures share a lock.
	pub fn submit(&self, commands: impl IntoIterator<Item = wgpu::CommandBuffer>) -> wgpu::SubmissionIndex {
		let _guard = self.lock_submit();
		self.inner.queue.submit(commands)
	}

	#[cfg_attr(not(feature = "window"), allow(dead_code))]
	pub(crate) fn configure_surface(&self, surface: &wgpu::Surface<'_>, config: &wgpu::SurfaceConfiguration) {
		let _guard = self.lock_submit();
		surface.configure(&self.inner.device, config);
	}

	#[cfg_attr(not(feature = "window"), allow(dead_code))]
	pub(crate) fn present(&self, frame: wgpu::SurfaceTexture) {
		let _guard = self.lock_submit();
		self.inner.queue.present(frame);
	}

	fn lock_submit(&self) -> MutexGuard<'_, ()> {
		self.inner.submit.lock().unwrap_or_else(|e| e.into_inner())
	}

	/// The wgpu device, for custom pipelines and shaders.
	pub fn device(&self) -> &wgpu::Device {
		&self.inner.device
	}

	/// The wgpu queue, for custom pipelines and shaders.
	pub fn queue(&self) -> &wgpu::Queue {
		&self.inner.queue
	}

	/// Largest canvas or texture side this device supports (vello caps it at `u16::MAX`).
	pub fn max_texture_size(&self) -> u32 {
		self.inner.device.limits().max_texture_dimension_2d.min(u16::MAX as u32)
	}

	/// A new transparent canvas, `width` × `height` physical pixels.
	pub fn create_canvas(&self, width: u32, height: u32) -> Result<Canvas> {
		Canvas::new(self, Dimensions::new(width, height))
	}

	/// A new transparent texture, for uploading pixels into.
	pub fn create_texture(&self, width: u32, height: u32) -> Result<Texture> {
		Texture::new(self, Dimensions::new(width, height), wgpu::TextureUsages::empty())
	}

	/// The render core for canvases made on the current thread, created
	/// on first use (or again after its last canvas was dropped).
	pub(crate) fn thread_core(&self) -> SharedCore {
		let id = std::thread::current().id();
		let mut cores = self.inner.cores.lock().unwrap_or_else(|e| e.into_inner());
		if let Some(core) = cores.iter().find(|(t, _)| *t == id).and_then(|(_, c)| c.upgrade()) {
			return core;
		}
		cores.retain(|(t, core)| *t != id && core.strong_count() > 0);
		let (renderer, resources) = Renderer::new(
			&self.inner.device,
			&self.inner.queue,
			&vello_gpu::RenderTargetConfig {
				format: CANVAS_FORMAT,
				width: 1,
				height: 1,
			},
		);
		let core = Arc::new(Mutex::new(RenderCore { renderer, resources }));
		cores.push((id, Arc::downgrade(&core)));
		core
	}

	pub(crate) fn read_bindings(&self) -> RwLockReadGuard<'_, TextureBindings> {
		self.inner.bindings.read().unwrap_or_else(|e| e.into_inner())
	}

	pub(crate) fn write_bindings(&self) -> RwLockWriteGuard<'_, TextureBindings> {
		self.inner.bindings.write().unwrap_or_else(|e| e.into_inner())
	}

	pub(crate) fn next_texture_id(&self) -> TextureId {
		TextureId(self.inner.next_texture_id.fetch_add(1, Ordering::Relaxed))
	}

	pub(crate) fn check_size(&self, size: Dimensions<u32>) -> Result<()> {
		let max = self.max_texture_size();
		if size.width == 0 || size.height == 0 || size.width > max || size.height > max {
			return Err(Error::InvalidSize {
				width: size.width,
				height: size.height,
				max,
			});
		}
		Ok(())
	}
}

#[cfg(target_arch = "wasm32")]
mod web {
	use web_sys::wasm_bindgen::JsCast;

	use crate::{Error, Result};

	pub(super) fn create_canvas() -> Result<web_sys::HtmlCanvasElement> {
		web_sys::window()
			.and_then(|w| w.document())
			.and_then(|d| d.create_element("canvas").ok())
			.and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
			.ok_or_else(|| Error::NoAdapter("could not create a <canvas> for WebGL2".into()))
	}
}

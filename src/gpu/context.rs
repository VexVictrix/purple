use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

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
	/// Rendering has to go through one renderer at a time; scenes can be
	/// built on any thread, but `render` + `submit` happen under this lock.
	pub(crate) render: Mutex<RenderCore>,
	next_texture_id: AtomicU64,
	fonts: Fonts,
	/// Serializes submits, presents and surface reconfiguration (see [`Gpu::submit`]).
	submit: Mutex<()>,
}

pub(crate) struct RenderCore {
	pub(crate) renderer: Renderer,
	/// Glyph atlas and image cache, shared by every canvas.
	pub(crate) resources: Resources,
	/// Every live `Texture`, so any canvas can draw any other.
	pub(crate) bindings: TextureBindings,
}

impl Gpu {
	/// Request an adapter and device with default settings.
	///
	/// On the web with the WebGL2 fallback this needs a surface to pick an
	/// adapter; that path arrives with windowing. WebGPU works headless.
	pub async fn new() -> Result<Self> {
		let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
		let adapter = instance
			.request_adapter(&wgpu::RequestAdapterOptions {
				power_preference: wgpu::PowerPreference::HighPerformance,
				compatible_surface: None,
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
		Ok(Self::from_parts(Some((instance, adapter)), device, queue))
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
		let (renderer, resources) = Renderer::new(
			&device,
			&queue,
			&vello_gpu::RenderTargetConfig {
				format: CANVAS_FORMAT,
				width: 1,
				height: 1,
			},
		);
		Self {
			inner: Arc::new(GpuInner {
				instance,
				device,
				queue,
				render: Mutex::new(RenderCore {
					renderer,
					resources,
					bindings: TextureBindings::new(),
				}),
				next_texture_id: AtomicU64::new(1),
				fonts: Fonts::new(),
				submit: Mutex::new(()),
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

	pub(crate) fn lock_render(&self) -> MutexGuard<'_, RenderCore> {
		// A panic while rendering leaves nothing half-written that later
		// renders depend on, so poisoning is ignored.
		self.inner.render.lock().unwrap_or_else(|e| e.into_inner())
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

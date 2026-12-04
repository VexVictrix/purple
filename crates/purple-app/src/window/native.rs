//! Opening the OS window and its surface, on the event loop's thread.

use std::sync::Arc;

use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Window};

use super::size::WindowSize;
use crate::gpu::Gpu;
use crate::pacing::Redraw;
use crate::{Error, Result};
use crate::{WindowConfig, WindowId};

/// A new OS window and its configured surface: the part of opening a window
/// that happens on the event loop's thread. [`WindowState::new`] does the
/// rest, on the thread the window will live on.
pub(crate) struct NativeWindow {
	pub(crate) id: WindowId,
	pub(crate) window: Arc<Window>,
	pub(crate) surface: wgpu::Surface<'static>,
	pub(crate) surface_config: wgpu::SurfaceConfiguration,
	pub(crate) view_format: wgpu::TextureFormat,
	pub(crate) redraw: Redraw,
	/// Written by the event loop's thread only (see [`WindowSize`]).
	pub(crate) size: Arc<WindowSize>,
}

impl NativeWindow {
	pub(crate) fn open(event_loop: &ActiveEventLoop, gpu: &Gpu, id: WindowId, config: WindowConfig) -> Result<Self> {
		let (instance, adapter) = gpu.surface_source().ok_or_else(|| {
			Error::Window("this Gpu was made with Gpu::from_wgpu and has no instance to create surfaces with".into())
		})?;

		#[allow(unused_mut)]
		let mut attributes = Window::default_attributes()
			.with_title(config.title.as_str())
			.with_inner_size(PhysicalSize::new(config.size.width, config.size.height))
			.with_resizable(config.resizable)
			.with_decorations(config.decorations)
			.with_fullscreen(config.fullscreen.then_some(Fullscreen::Borderless(None)));
		if let Some(min) = config.min_size {
			attributes = attributes.with_min_inner_size(PhysicalSize::new(min.width, min.height));
		}
		if let Some(layer_shell) = &config.layer_shell {
			attributes = with_layer_shell(event_loop, attributes, layer_shell)?;
		}

		// WebGL2: the GPU was set up on its own canvas; the first window takes it over.
		#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
		let adopted_surface: Option<wgpu::Surface<'static>> = None;
		#[cfg(all(target_family = "wasm", target_os = "unknown"))]
		let adopted_surface = {
			let adopted = gpu.take_web_canvas();
			if adopted.is_none() && gpu.single_canvas() {
				return Err(Error::Window(format!(
					"can't open \"{}\": WebGL2 can only show one window (browsers with WebGPU can show more)",
					config.title
				)));
			}
			let (canvas, surface) = adopted.unzip();
			attributes = super::web::place_canvas(attributes, config.canvas_id.as_deref(), canvas)?;
			surface
		};

		let window = Arc::new(
			event_loop
				.create_window(attributes)
				.map_err(|e| Error::Window(e.to_string()))?,
		);
		#[cfg(free_unix)]
		{
			// Acknowledge each resize with the frame drawn for it (purple-winit's
			// patch; see `present_notify`).
			use winit::platform::wayland::WindowExtWayland;
			window.set_synchronized_resize(true);
		}
		let surface = match adopted_surface {
			Some(surface) => surface,
			None => instance
				.create_surface(window.clone())
				.map_err(|e| Error::Window(e.to_string()))?,
		};

		// Prefer a non-sRGB surface; else view an sRGB one as non-sRGB; else
		// (WebGL2, no views) present to it directly and decode in the shader.
		let caps = surface.get_capabilities(adapter);
		let format = caps
			.formats
			.iter()
			.copied()
			.find(|f| !f.is_srgb())
			.or_else(|| caps.formats.first().copied())
			.ok_or_else(|| Error::Window("the GPU adapter can't present to this window".into()))?;
		let views_supported = adapter
			.get_downlevel_capabilities()
			.flags
			.contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
		let view_format = if views_supported {
			format.remove_srgb_suffix()
		} else {
			format
		};

		let size = window.inner_size();
		let record = Arc::new(WindowSize::new(size));
		let (width, height) = (size.width.max(1), size.height.max(1));
		let surface_config = wgpu::SurfaceConfiguration {
			usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
			format,
			width,
			height,
			present_mode: present_mode(config.vsync),
			desired_maximum_frame_latency: 2,
			// Opaque where possible, so the compositor doesn't blend the window.
			alpha_mode: if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
				wgpu::CompositeAlphaMode::Opaque
			} else {
				caps.alpha_modes[0]
			},
			color_space: wgpu::SurfaceColorSpace::Auto,
			view_formats: if view_format == format {
				vec![]
			} else {
				vec![view_format]
			},
		};
		gpu.configure_surface(&surface, &surface_config);
		Ok(Self {
			id,
			window,
			surface,
			surface_config,
			view_format,
			redraw: config.redraw,
			size: record,
		})
	}

	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn id(&self) -> WindowId {
		self.id
	}

	/// The size the surface was configured for.
	pub(crate) fn size(&self) -> (u32, u32) {
		(self.surface_config.width, self.surface_config.height)
	}
}

/// Makes the window a layer surface (purple-winit's patch), on Wayland only.
#[cfg(free_unix)]
fn with_layer_shell(
	event_loop: &ActiveEventLoop,
	attributes: winit::window::WindowAttributes,
	layer_shell: &super::layer::LayerShell,
) -> Result<winit::window::WindowAttributes> {
	use winit::platform::wayland::{ActiveEventLoopExtWayland, WindowAttributesExtWayland};
	if !event_loop.is_wayland() {
		return Err(Error::Window(
			"layer surfaces need Wayland (this app is running on X11)".into(),
		));
	}
	Ok(attributes.with_layer_shell(super::layer::to_winit(layer_shell)))
}

#[cfg(not(free_unix))]
fn with_layer_shell(
	_: &ActiveEventLoop,
	_: winit::window::WindowAttributes,
	_: &super::layer::LayerShell,
) -> Result<winit::window::WindowAttributes> {
	Err(Error::Window("layer surfaces need Wayland".into()))
}

/// Tell winit a frame of `width`x`height` is about to be presented. On Wayland
/// this also acknowledges a pending resize to that size together with the
/// frame, so the compositor never stretches a frame or shows it late
/// (`set_synchronized_resize`, from purple-winit's patch).
pub(crate) fn present_notify(window: &Window, width: u32, height: u32) {
	#[cfg(free_unix)]
	{
		use winit::platform::wayland::WindowExtWayland;
		window.pre_present_notify_for_size(winit::dpi::PhysicalSize::new(width, height));
	}
	#[cfg(not(free_unix))]
	{
		let _ = (width, height);
		window.pre_present_notify();
	}
}

pub(crate) fn present_mode(vsync: bool) -> wgpu::PresentMode {
	if vsync {
		wgpu::PresentMode::AutoVsync
	} else {
		wgpu::PresentMode::AutoNoVsync
	}
}

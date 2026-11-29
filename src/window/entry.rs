//! One window's state and the logic both run modes share: opening it,
//! applying events, running a frame and presenting it.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crosslog::prelude::{error, warn};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton as WinitMouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Window};

use super::context::PendingWindow;
use super::input::KeyInput;
use super::present::Presenter;
use super::{AppContext, Input, WindowConfig, WindowContext, WindowHandler};
use crate::canvas::Canvas;
use crate::gpu::Gpu;
use crate::prim::Point;
use crate::{Error, Result};

pub(crate) struct WindowEntry {
	pub(crate) window: Arc<Window>,
	surface: wgpu::Surface<'static>,
	surface_config: wgpu::SurfaceConfiguration,
	/// Non-sRGB view of the surface format; the canvas is already sRGB-encoded.
	view_format: wgpu::TextureFormat,
	presenter: Arc<Presenter>,
	/// The canvas texture and size, bound for the present shader. Rebuilt
	/// only when the canvas reallocates its texture (`present_texture`
	/// changes); other resizes just update the size uniform.
	present_source: wgpu::BindGroup,
	present_size: wgpu::Buffer,
	present_texture: vello_gpu::TextureId,
	canvas: Canvas,
	input: Input,
	handler: Box<dyn WindowHandler>,
	pub(crate) continuous: bool,
	last_frame: Instant,
	/// The newest size winit reported. Written by the event loop, applied
	/// at the start of the next frame, so a burst of resizes costs one
	/// surface reconfigure. A frame drawn for any other size is dropped.
	pub(crate) size: SizeSlot,
	/// A swapchain image was dropped without presenting. wgpu's Vulkan
	/// backend can't hand it back (discarding is a no-op), so the surface
	/// must be reconfigured before acquiring again, or after two of these
	/// every acquire blocks until wgpu's one-second timeout.
	needs_configure: bool,
}

/// A window's newest size, shared between the event loop and the thread
/// that draws the window (the same thread in single-thread mode).
#[derive(Clone, Default)]
pub(crate) struct SizeSlot(Arc<AtomicU64>);

impl SizeSlot {
	pub(crate) fn set(&self, width: u32, height: u32) {
		self.0.store((width as u64) << 32 | height as u64, Ordering::Release);
	}

	fn get(&self) -> (u32, u32) {
		let packed = self.0.load(Ordering::Acquire);
		((packed >> 32) as u32, packed as u32)
	}
}

/// A window event reduced to plain data, so it can be sent to a window's thread.
/// Resizes go through [`SizeSlot`] instead.
#[derive(Clone, Debug)]
pub(crate) enum WinEvent {
	CloseRequested,
	Focused(bool),
	CursorMoved(Point),
	CursorLeft,
	Mouse(WinitMouseButton, ElementState),
	Wheel(MouseScrollDelta),
	Key(KeyInput),
}

impl WinEvent {
	/// `None` for events purple ignores (and for `Resized` and
	/// `RedrawRequested`, which each run mode handles itself).
	pub(crate) fn from_winit(event: &WindowEvent) -> Option<Self> {
		Some(match event {
			WindowEvent::CloseRequested => Self::CloseRequested,
			WindowEvent::Focused(focused) => Self::Focused(*focused),
			WindowEvent::CursorMoved { position, .. } => Self::CursorMoved(Point::new(position.x, position.y)),
			WindowEvent::CursorLeft { .. } => Self::CursorLeft,
			WindowEvent::MouseInput { state, button, .. } => Self::Mouse(*button, *state),
			WindowEvent::MouseWheel { delta, .. } => Self::Wheel(*delta),
			WindowEvent::KeyboardInput { event, .. } => Self::Key(event.into()),
			_ => return None,
		})
	}
}

/// What applying an event or running a frame asks of the caller.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Outcome {
	/// Close this window.
	pub(crate) close: bool,
	/// Draw a frame soon (only matters for non-continuous windows).
	pub(crate) redraw: bool,
	/// What became of the frame (frames only).
	pub(crate) presented: Presented,
}

impl WindowEntry {
	/// Open a window and its surface. Must run on the event loop thread.
	pub(crate) fn open(
		event_loop: &ActiveEventLoop,
		gpu: &Gpu,
		presenters: &mut HashMap<wgpu::TextureFormat, Arc<Presenter>>,
		PendingWindow { config, handler }: PendingWindow,
	) -> Result<Self> {
		let (instance, adapter) = gpu.inner.instance.as_ref().ok_or_else(|| {
			Error::Window("this Gpu was made with Gpu::from_wgpu and has no instance to create surfaces with".into())
		})?;
		#[allow(unused_mut)]
		let mut attributes = window_attributes(&config);
		#[cfg(not(target_arch = "wasm32"))]
		let adopted_surface: Option<wgpu::Surface<'static>> = None;
		// WebGL2: the GPU was set up on its own canvas; the first window
		// takes it over, and there can't be a second.
		#[cfg(target_arch = "wasm32")]
		let adopted_surface = {
			let adopted = gpu.take_web_canvas();
			if adopted.is_none() && gpu.single_canvas() {
				return Err(Error::Window(format!(
					"can't open \"{}\": WebGL2 can only show one window (browsers with WebGPU can show more)",
					config.title
				)));
			}
			let (canvas, surface) = adopted.unzip();
			attributes = web::place_canvas(attributes, config.canvas_id.as_deref(), canvas)?;
			surface
		};
		let window = Arc::new(
			event_loop
				.create_window(attributes)
				.map_err(|e| Error::Window(e.to_string()))?,
		);
		let surface = match adopted_surface {
			Some(surface) => surface,
			None => instance
				.create_surface(window.clone())
				.map_err(|e| Error::Window(e.to_string()))?,
		};

		let caps = surface.get_capabilities(adapter);
		// Canvases hold sRGB-encoded values, so a non-sRGB surface shows them
		// as-is. Prefer one; else view an sRGB surface as non-sRGB; else (WebGL2
		// can't do views) present to it directly and decode in the shader.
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
		let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
			wgpu::CompositeAlphaMode::Opaque
		} else {
			caps.alpha_modes[0]
		};
		let size = window.inner_size();
		let (width, height) = (size.width.max(1), size.height.max(1));
		let surface_config = wgpu::SurfaceConfiguration {
			usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
			format,
			width,
			height,
			present_mode: if config.vsync {
				wgpu::PresentMode::AutoVsync
			} else {
				wgpu::PresentMode::AutoNoVsync
			},
			// One frame in flight: a resized frame isn't queued behind an
			// old-size one, and input shows up a frame sooner.
			desired_maximum_frame_latency: 1,
			alpha_mode,
			color_space: wgpu::SurfaceColorSpace::Auto,
			view_formats: if view_format == format {
				vec![]
			} else {
				vec![view_format]
			},
		};
		gpu.configure_surface(&surface, &surface_config);

		let canvas = gpu.create_canvas(width, height)?;
		let presenter = presenters
			.entry(view_format)
			.or_insert_with(|| Arc::new(Presenter::new(gpu.device(), view_format)))
			.clone();
		let present_size = Presenter::size_buffer(gpu.device());
		Presenter::write_size(gpu.queue(), &present_size, width, height);
		let present_source = presenter.bind_group(gpu.device(), canvas.texture().view(), &present_size);
		let present_texture = canvas.texture().id();
		window.request_redraw();
		let size = SizeSlot::default();
		size.set(width, height);

		Ok(Self {
			window,
			surface,
			surface_config,
			view_format,
			presenter,
			present_source,
			present_size,
			present_texture,
			canvas,
			input: Input::default(),
			handler,
			continuous: config.continuous,
			last_frame: Instant::now(),
			size,
			needs_configure: false,
		})
	}

	/// Move rendering onto the current thread's renderer. The canvas is
	/// made on the event loop thread; a window thread calls this once it
	/// takes the window over, so windows don't share a renderer.
	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn use_thread_renderer(&mut self) {
		self.canvas.use_thread_core();
	}

	/// Continuous with vsync off: frames aren't paced by the display, so
	/// a window thread draws in a loop instead of waiting for
	/// `RedrawRequested`.
	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn free_running(&self) -> bool {
		self.continuous && self.surface_config.present_mode == wgpu::PresentMode::AutoNoVsync
	}

	/// Apply one event: update input, or ask the handler about closing.
	pub(crate) fn handle(&mut self, app: &mut AppContext, event: WinEvent) -> Outcome {
		let mut out = Outcome {
			redraw: true,
			..Default::default()
		};
		match event {
			WinEvent::CloseRequested => {
				let mut close = false;
				self.with_context(app, 0.0, &mut out.close, |handler, ctx| {
					close = handler.close_requested(ctx);
				});
				out.close |= close;
				out.redraw = false;
			}
			WinEvent::Focused(focused) => {
				self.input.focus(focused);
				out.redraw = false;
			}
			WinEvent::CursorMoved(position) => self.input.cursor_moved(position),
			WinEvent::CursorLeft => self.input.cursor_left(),
			WinEvent::Mouse(button, state) => self.input.mouse_input(button, state),
			WinEvent::Wheel(delta) => self.input.wheel(delta),
			WinEvent::Key(key) => self.input.keyboard(&key),
		}
		out
	}

	/// Apply the newest size, run the handler's frame, then flush and
	/// present the canvas.
	pub(crate) fn frame(&mut self, app: &mut AppContext) -> Outcome {
		let mut out = Outcome::default();
		self.apply_size(app, &mut out.close);
		if out.close {
			return out;
		}
		let now = Instant::now();
		let delta = now.duration_since(self.last_frame).as_secs_f64();
		self.last_frame = now;
		self.with_context(app, delta, &mut out.close, |handler, ctx| handler.frame(ctx));
		self.input.end_frame();
		out.presented = self.present(app.gpu());
		out
	}

	fn with_context(
		&mut self,
		app: &mut AppContext,
		delta: f64,
		close: &mut bool,
		f: impl FnOnce(&mut dyn WindowHandler, &mut WindowContext),
	) {
		let mut ctx = WindowContext {
			app,
			window: &self.window,
			canvas: &mut self.canvas,
			input: &self.input,
			delta,
			close,
		};
		f(&mut *self.handler, &mut ctx);
	}

	/// Whether the window has been resized since the surface was configured.
	fn resize_pending(&self) -> bool {
		self.size.get() != (self.surface_config.width, self.surface_config.height)
	}

	/// Resize the surface and canvas to the newest size, if it changed.
	/// Wayland sends same-size configures (focus changes etc.), and
	/// reconfiguring waits for the GPU to go idle, stalling every window.
	fn apply_size(&mut self, app: &mut AppContext, close: &mut bool) {
		if !self.resize_pending() {
			return;
		}
		let (width, height) = self.size.get();
		self.surface_config.width = width;
		self.surface_config.height = height;
		app.gpu().configure_surface(&self.surface, &self.surface_config);
		self.needs_configure = false;
		if let Err(e) = self.canvas.resize(width, height) {
			error!("purple: could not resize window canvas: {e}");
		}
		let gpu = app.gpu();
		let canvas_size = self.canvas.size();
		Presenter::write_size(gpu.queue(), &self.present_size, canvas_size.width, canvas_size.height);
		let texture = self.canvas.texture();
		if texture.id() != self.present_texture {
			self.present_texture = texture.id();
			self.present_source = self
				.presenter
				.bind_group(gpu.device(), texture.view(), &self.present_size);
		}
		self.with_context(app, 0.0, close, |handler, ctx| handler.resized(ctx));
	}

	/// Flush the canvas and copy it onto the surface.
	fn present(&mut self, gpu: &Gpu) -> Presented {
		if std::mem::take(&mut self.needs_configure) {
			gpu.configure_surface(&self.surface, &self.surface_config);
		}
		// Acquire first so the canvas render and the copy onto the surface
		// share one command buffer and one submit (each submit takes the
		// queue lock every window thread contends on).
		let frame = match self.surface.get_current_texture() {
			wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
			other => {
				// Nothing to show on, but keep the canvas up to date.
				if let Err(e) = self.canvas.flush() {
					error!("purple: rendering failed: {e}");
				}
				match other {
					wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
						gpu.configure_surface(&self.surface, &self.surface_config);
						self.window.request_redraw();
					}
					wgpu::CurrentSurfaceTexture::Validation => {
						warn!("purple: surface validation error; skipping frame");
					}
					_ => {}
				}
				return Presented::No;
			}
		};
		// Acquiring usually blocks until vsync, and the window may have been
		// resized meanwhile. Presenting this old-size frame would show it
		// stretched into the new window size for a frame (alternating with
		// correct frames throughout a live resize), so drop it, and
		// reconfigure before the next acquire to get the image back (even if
		// the resize turns out to be back to this size).
		if self.resize_pending() {
			drop(frame);
			self.needs_configure = true;
			return Presented::Stale;
		}
		let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
			format: Some(self.view_format),
			..Default::default()
		});
		let (presenter, source) = (&self.presenter, &self.present_source);
		if let Err(e) = self.canvas.flush_then(|encoder| presenter.draw(encoder, &view, source)) {
			error!("purple: rendering failed: {e}");
		}
		self.window.pre_present_notify();
		gpu.present(frame);
		Presented::Yes
	}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Presented {
	Yes,
	/// Occluded, timed out or reconfigured: nothing to show on right now.
	#[default]
	No,
	/// Dropped: drawn for a size the window no longer has.
	Stale,
}

fn window_attributes(config: &WindowConfig) -> winit::window::WindowAttributes {
	let mut attrs = Window::default_attributes()
		.with_title(config.title.as_str())
		.with_inner_size(PhysicalSize::new(config.size.width, config.size.height))
		.with_resizable(config.resizable)
		.with_decorations(config.decorations)
		.with_fullscreen(config.fullscreen.then_some(Fullscreen::Borderless(None)));
	if let Some(min) = config.min_size {
		attrs = attrs.with_min_inner_size(PhysicalSize::new(min.width, min.height));
	}
	attrs
}

#[cfg(target_arch = "wasm32")]
mod web {
	use web_sys::wasm_bindgen::JsCast;
	use winit::platform::web::WindowAttributesExtWebSys;
	use winit::window::WindowAttributes;

	use crate::{Error, Result};

	/// Decide which `<canvas>` a window uses and make sure it's in the page.
	pub(super) fn place_canvas(
		attrs: WindowAttributes,
		canvas_id: Option<&str>,
		adopted: Option<web_sys::HtmlCanvasElement>,
	) -> Result<WindowAttributes> {
		let document = web_sys::window()
			.and_then(|w| w.document())
			.ok_or_else(|| Error::Window("no document".into()))?;
		let named = match canvas_id {
			Some(id) => Some(
				document
					.get_element_by_id(id)
					.ok_or_else(|| Error::Window(format!("no element with id=\"{id}\" in the page")))?,
			),
			None => None,
		};
		let to_js = |e: web_sys::wasm_bindgen::JsValue| Error::Window(format!("{e:?}"));
		Ok(match (adopted, named) {
			// WebGL2 canvas in place of the user's element, keeping its id, class and style.
			(Some(canvas), Some(element)) => {
				for name in ["id", "class", "style", "width", "height"] {
					if let Some(value) = element.get_attribute(name) {
						canvas.set_attribute(name, &value).map_err(to_js)?;
					}
				}
				if let Some(parent) = element.parent_node() {
					parent.replace_child(&canvas, &element).map_err(to_js)?;
				}
				attrs.with_canvas(Some(canvas))
			}
			(Some(canvas), None) => {
				let body = document.body().ok_or_else(|| Error::Window("no <body>".into()))?;
				body.append_child(&canvas).map_err(to_js)?;
				attrs.with_canvas(Some(canvas))
			}
			(None, Some(element)) => {
				let canvas = element.dyn_into::<web_sys::HtmlCanvasElement>().map_err(|_| {
					Error::Window(format!("element id=\"{}\" is not a <canvas>", canvas_id.unwrap_or("")))
				})?;
				attrs.with_canvas(Some(canvas))
			}
			(None, None) => attrs.with_append(true),
		})
	}
}

//! One window's state and the logic both run modes share: opening it,
//! applying events, running a frame and presenting it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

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
	present_source: wgpu::BindGroup,
	canvas: Canvas,
	input: Input,
	handler: Box<dyn WindowHandler>,
	pub(crate) continuous: bool,
	last_frame: Instant,
	/// Threaded mode: the size the main thread has most recently told this
	/// window about (see [`pack_size`]), possibly still in the channel.
	/// Frames drawn for any other size are dropped instead of presented.
	pub(crate) latest_size: Option<Arc<AtomicU64>>,
	/// Threaded mode: frames wait here before presenting until the main
	/// thread has released resize number `gate_seq` (0: nothing to wait for).
	pub(crate) present_gate: Option<Arc<PresentGate>>,
	pub(crate) gate_seq: u64,
	/// A swapchain image was dropped without presenting. wgpu's Vulkan
	/// backend can't hand it back (discarding is a no-op), so the surface
	/// must be reconfigured before acquiring again, or after two of these
	/// every acquire blocks until wgpu's one-second timeout.
	needs_configure: bool,
}

/// Holds a window thread's first frame after a resize until the event loop
/// has finished handling that resize.
///
/// On Wayland (GNOME etc.) winit draws the window decorations itself, on
/// the event loop thread, after the `Resized` callback returns. They are
/// subsurfaces that update when our surface next commits, i.e. when we
/// present. Presenting the new-size frame before winit has redrawn them
/// shows it inside the old frame and shadow, offset when resizing from
/// the top or left. So the main thread releases the gate on its next
/// wakeup after `about_to_wait`, when winit has redrawn them.
///
/// The main thread then waits (briefly) for that frame to be presented
/// before handling more events. Otherwise, during a drag, resizes arrive
/// faster than the window can reconfigure and redraw, every frame is
/// already stale when it's ready, and the window never updates.
#[derive(Default)]
pub(crate) struct PresentGate {
	state: Mutex<GateState>,
	changed: Condvar,
}

#[derive(Default)]
struct GateState {
	/// Frames for resizes up to this number may be presented.
	released: u64,
	/// The window thread has presented (or given up on) a frame for
	/// resizes up to this number.
	finished: u64,
}

impl PresentGate {
	/// Never stall a window thread longer than this (e.g. a busy event loop).
	const RELEASE_TIMEOUT: Duration = Duration::from_millis(50);
	/// Never stall the event loop longer than this (e.g. a hidden window).
	#[cfg_attr(not(threaded), allow(dead_code))]
	const FINISH_TIMEOUT: Duration = Duration::from_millis(50);

	fn state(&self) -> std::sync::MutexGuard<'_, GateState> {
		self.state.lock().unwrap_or_else(|e| e.into_inner())
	}

	/// Main thread: let frames for resizes up to `seq` through, then wait
	/// until one has been presented.
	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn release_and_wait(&self, seq: u64) {
		let mut state = self.state();
		state.released = state.released.max(seq);
		self.changed.notify_all();
		let (state, _) = self
			.changed
			.wait_timeout_while(state, Self::FINISH_TIMEOUT, |s| s.finished < seq)
			.unwrap_or_else(|e| e.into_inner());
		drop(state);
	}

	fn wait_released(&self, seq: u64) {
		let state = self.state();
		let (state, _) = self
			.changed
			.wait_timeout_while(state, Self::RELEASE_TIMEOUT, |s| s.released < seq)
			.unwrap_or_else(|e| e.into_inner());
		drop(state);
	}

	fn finish(&self, seq: u64) {
		let mut state = self.state();
		state.finished = state.finished.max(seq);
		self.changed.notify_all();
	}
}

pub(crate) fn pack_size(width: u32, height: u32) -> u64 {
	(width as u64) << 32 | height as u64
}

/// A window event reduced to plain data, so it can be sent to a window's thread.
#[derive(Clone, Debug)]
pub(crate) enum WinEvent {
	Resized(u32, u32),
	CloseRequested,
	Focused(bool),
	CursorMoved(Point),
	CursorLeft,
	Mouse(WinitMouseButton, ElementState),
	Wheel(MouseScrollDelta),
	Key(KeyInput),
}

impl WinEvent {
	/// `None` for events purple ignores (and for `RedrawRequested`, which
	/// each run mode handles itself).
	pub(crate) fn from_winit(event: &WindowEvent) -> Option<Self> {
		Some(match event {
			WindowEvent::Resized(size) => Self::Resized(size.width.max(1), size.height.max(1)),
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
	/// A frame reached the screen (false when the surface was occluded,
	/// timed out or had to be reconfigured).
	pub(crate) presented: bool,
	/// The frame was dropped because a resize is on its way: draw again
	/// right away instead of backing off.
	pub(crate) stale: bool,
}

impl WindowEntry {
	/// Open a window and its surface. Must run on the event loop thread.
	pub(crate) fn open(
		event_loop: &ActiveEventLoop,
		gpu: &Gpu,
		presenter_for: &mut dyn FnMut(wgpu::TextureFormat) -> Arc<Presenter>,
		PendingWindow { config, handler }: PendingWindow,
	) -> Result<Self> {
		let (instance, adapter) = gpu.inner.instance.as_ref().ok_or_else(|| {
			Error::Window("this Gpu was made with Gpu::from_wgpu and has no instance to create surfaces with".into())
		})?;
		// WebGL2: the GPU was set up on its own canvas; the first window
		// takes it over, and there can't be a second.
		#[cfg(target_arch = "wasm32")]
		let adopted = gpu.take_web_canvas();
		#[cfg(target_arch = "wasm32")]
		if adopted.is_none() && gpu.single_canvas() {
			return Err(Error::Window(format!(
				"can't open \"{}\": WebGL2 can only show one window (browsers with WebGPU can show more)",
				config.title
			)));
		}
		#[cfg(target_arch = "wasm32")]
		let (adopted_canvas, adopted_surface) = match adopted {
			Some((canvas, surface)) => (Some(canvas), Some(surface)),
			None => (None, None),
		};
		#[cfg(not(target_arch = "wasm32"))]
		let adopted_surface: Option<wgpu::Surface<'static>> = None;

		#[cfg(target_arch = "wasm32")]
		let attributes = window_attributes(&config, adopted_canvas)?;
		#[cfg(not(target_arch = "wasm32"))]
		let attributes = window_attributes(&config)?;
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
		let presenter = presenter_for(view_format);
		let present_source = presenter.bind_group(gpu.device(), canvas.texture().view());
		window.request_redraw();

		Ok(Self {
			window,
			surface,
			surface_config,
			view_format,
			presenter,
			present_source,
			canvas,
			input: Input::default(),
			handler,
			continuous: config.continuous,
			last_frame: Instant::now(),
			latest_size: None,
			present_gate: None,
			gate_seq: 0,
			needs_configure: false,
		})
	}

	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn surface_size(&self) -> (u32, u32) {
		(self.surface_config.width, self.surface_config.height)
	}

	/// Move rendering onto the current thread's renderer. The canvas is
	/// made on the event loop thread; a window thread calls this once it
	/// takes the window over, so windows don't share a renderer.
	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn use_thread_renderer(&mut self) {
		self.canvas.use_thread_core();
	}

	/// Apply one event: update input, resize, or ask the handler about closing.
	pub(crate) fn handle(&mut self, app: &mut AppContext, event: WinEvent) -> Outcome {
		let mut out = Outcome {
			redraw: true,
			..Default::default()
		};
		match event {
			WinEvent::Resized(width, height) => {
				// Wayland sends same-size configures (focus changes etc.), and
				// reconfiguring waits for the GPU to go idle, stalling every window.
				if (width, height) == (self.surface_config.width, self.surface_config.height) {
					out.redraw = false;
					return out;
				}
				let device = app.gpu().device();
				self.surface_config.width = width;
				self.surface_config.height = height;
				app.gpu().configure_surface(&self.surface, &self.surface_config);
				self.needs_configure = false;
				if let Err(e) = self.canvas.resize(width, height) {
					error!("purple: could not resize window canvas: {e}");
				}
				self.present_source = self.presenter.bind_group(device, self.canvas.texture().view());
				self.with_context(app, 0.0, &mut out.close, |handler, ctx| handler.resized(ctx));
			}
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

	/// Run the handler's frame, then flush and present the canvas.
	pub(crate) fn frame(&mut self, app: &mut AppContext) -> Outcome {
		let now = Instant::now();
		let delta = now.duration_since(self.last_frame).as_secs_f64();
		self.last_frame = now;
		let mut out = Outcome::default();
		self.with_context(app, delta, &mut out.close, |handler, ctx| handler.frame(ctx));
		self.input.end_frame();
		match self.present(app.gpu()) {
			Presented::Yes => out.presented = true,
			Presented::Stale => out.stale = true,
			Presented::No => {}
		}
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

	/// Flush the canvas and copy it onto the surface.
	/// Tell the main thread the frame for the last resize is done with
	/// (presented, or not presentable right now).
	pub(crate) fn finish_gate(&mut self) {
		if let Some(gate) = &self.present_gate
			&& self.gate_seq != 0
		{
			gate.finish(std::mem::take(&mut self.gate_seq));
		}
	}

	/// Whether the main thread has told us about a size other than the
	/// surface's, i.e. a resize is still on its way through the channel.
	fn resize_pending(&self) -> bool {
		self.latest_size.as_ref().is_some_and(|latest| {
			latest.load(Ordering::Acquire) != pack_size(self.surface_config.width, self.surface_config.height)
		})
	}

	fn present(&mut self, gpu: &Gpu) -> Presented {
		// Don't wait for an image just to throw it away. The pending drawing
		// stays in the canvas (or is discarded by the resize).
		if self.resize_pending() {
			return Presented::Stale;
		}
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
				self.finish_gate();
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
		if let Some(gate) = &self.present_gate
			&& self.gate_seq != 0
		{
			gate.wait_released(self.gate_seq);
		}
		self.window.pre_present_notify();
		gpu.present(frame);
		self.finish_gate();
		Presented::Yes
	}
}

enum Presented {
	Yes,
	No,
	/// Dropped: drawn for a size the window no longer has.
	Stale,
}

fn window_attributes(
	config: &WindowConfig,
	#[cfg(target_arch = "wasm32")] adopted: Option<web_sys::HtmlCanvasElement>,
) -> Result<winit::window::WindowAttributes> {
	let mut attrs = Window::default_attributes()
		.with_title(config.title.as_str())
		.with_inner_size(PhysicalSize::new(config.size.width, config.size.height))
		.with_resizable(config.resizable)
		.with_decorations(config.decorations)
		.with_fullscreen(config.fullscreen.then_some(Fullscreen::Borderless(None)));
	if let Some(min) = config.min_size {
		attrs = attrs.with_min_inner_size(PhysicalSize::new(min.width, min.height));
	}
	#[cfg(target_arch = "wasm32")]
	{
		attrs = web::place_canvas(attrs, config.canvas_id.as_deref(), adopted)?;
	}
	Ok(attrs)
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

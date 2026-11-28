//! One window's state and the logic both run modes share: opening it,
//! applying events, running a frame and presenting it.

use std::sync::Arc;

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
		let window = Arc::new(
			event_loop
				.create_window(window_attributes(&config)?)
				.map_err(|e| Error::Window(e.to_string()))?,
		);
		let surface = instance
			.create_surface(window.clone())
			.map_err(|e| Error::Window(e.to_string()))?;

		let caps = surface.get_capabilities(adapter);
		let format = *caps
			.formats
			.first()
			.ok_or_else(|| Error::Window("the GPU adapter can't present to this window".into()))?;
		let view_format = format.remove_srgb_suffix();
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
			desired_maximum_frame_latency: 2,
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
		})
	}

	/// Apply one event: update input, resize, or ask the handler about closing.
	pub(crate) fn handle(&mut self, app: &mut AppContext, event: WinEvent) -> Outcome {
		let mut out = Outcome {
			redraw: true,
			..Default::default()
		};
		match event {
			WinEvent::Resized(width, height) => {
				let device = app.gpu().device();
				self.surface_config.width = width;
				self.surface_config.height = height;
				app.gpu().configure_surface(&self.surface, &self.surface_config);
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

	/// Flush the canvas and copy it onto the surface.
	fn present(&mut self, gpu: &Gpu) -> bool {
		if let Err(e) = self.canvas.flush() {
			error!("purple: rendering failed: {e}");
		}
		let frame = match self.surface.get_current_texture() {
			wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
			wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
				gpu.configure_surface(&self.surface, &self.surface_config);
				self.window.request_redraw();
				return false;
			}
			wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return false,
			wgpu::CurrentSurfaceTexture::Validation => {
				warn!("purple: surface validation error; skipping frame");
				return false;
			}
		};
		let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
			format: Some(self.view_format),
			..Default::default()
		});
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple present"),
		});
		self.presenter.draw(&mut encoder, &view, &self.present_source);
		gpu.submit([encoder.finish()]);
		self.window.pre_present_notify();
		gpu.present(frame);
		true
	}
}

fn window_attributes(config: &WindowConfig) -> Result<winit::window::WindowAttributes> {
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
		use web_sys::wasm_bindgen::JsCast;
		use winit::platform::web::WindowAttributesExtWebSys;
		attrs = match &config.canvas_id {
			Some(id) => {
				let canvas = web_sys::window()
					.and_then(|w| w.document())
					.and_then(|d| d.get_element_by_id(id))
					.and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
					.ok_or_else(|| Error::Window(format!("no <canvas id=\"{id}\"> in the page")))?;
				attrs.with_canvas(Some(canvas))
			}
			None => attrs.with_append(true),
		};
	}
	Ok(attrs)
}

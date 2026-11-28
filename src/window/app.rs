use std::collections::HashMap;
use std::sync::Arc;

use crosslog::prelude::{error, warn};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Fullscreen, Window, WindowId};

use super::context::PendingWindow;
use super::present::Presenter;
use super::{AppContext, Input, WindowConfig, WindowContext, WindowHandler};
use crate::canvas::Canvas;
use crate::gpu::Gpu;
use crate::prim::Point;
use crate::{Error, Result};

/// Entry point for windowed apps.
pub struct Purple;

impl Purple {
	/// Set up the GPU, call `init` to open windows, and run until the last
	/// window closes.
	///
	/// ```no_run
	/// use purple::prelude::*;
	///
	/// Purple::run(|app| {
	///     app.create_window(WindowConfig::new().with_title("Hello"), |ctx: &mut WindowContext| {
	///         ctx.canvas().clear(Color::BLACK);
	///     });
	/// })
	/// .unwrap();
	/// ```
	///
	/// On native this returns when the app exits. On the web it returns
	/// immediately and the browser drives the app.
	pub fn run(init: impl FnOnce(&mut AppContext) + 'static) -> Result<()> {
		let event_loop = EventLoop::<UserEvent>::with_user_event()
			.build()
			.map_err(|e| Error::EventLoop(e.to_string()))?;
		event_loop.set_control_flow(ControlFlow::Wait);
		let runner = Runner {
			init: Some(Box::new(init)),
			app: None,
			windows: HashMap::new(),
			presenters: HashMap::new(),
			proxy: event_loop.create_proxy(),
			started: false,
			error: None,
		};
		#[cfg(not(target_arch = "wasm32"))]
		{
			let mut runner = runner;
			event_loop
				.run_app(&mut runner)
				.map_err(|e| Error::EventLoop(e.to_string()))?;
			runner.error.map_or(Ok(()), Err)
		}
		#[cfg(target_arch = "wasm32")]
		{
			use winit::platform::web::EventLoopExtWebSys;
			event_loop.spawn_app(runner);
			Ok(())
		}
	}
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // only sent on the web
enum UserEvent {
	GpuReady(Result<Gpu>),
}

type InitFn = Box<dyn FnOnce(&mut AppContext)>;

struct Runner {
	init: Option<InitFn>,
	/// `None` until the GPU is ready.
	app: Option<AppContext>,
	windows: HashMap<WindowId, WindowEntry>,
	/// One present pipeline per surface view format.
	presenters: HashMap<wgpu::TextureFormat, Presenter>,
	#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
	proxy: EventLoopProxy<UserEvent>,
	started: bool,
	error: Option<Error>,
}

struct WindowEntry {
	window: Arc<Window>,
	surface: wgpu::Surface<'static>,
	surface_config: wgpu::SurfaceConfiguration,
	/// Non-sRGB view of the surface format; the canvas is already sRGB-encoded.
	view_format: wgpu::TextureFormat,
	canvas: Canvas,
	present_source: wgpu::BindGroup,
	input: Input,
	handler: Box<dyn WindowHandler>,
	continuous: bool,
	last_frame: Instant,
}

impl ApplicationHandler<UserEvent> for Runner {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if self.started {
			return;
		}
		self.started = true;
		#[cfg(not(target_arch = "wasm32"))]
		self.gpu_ready(event_loop, Gpu::new_blocking());
		#[cfg(target_arch = "wasm32")]
		{
			let _ = event_loop;
			let proxy = self.proxy.clone();
			wasm_bindgen_futures::spawn_local(async move {
				let _ = proxy.send_event(UserEvent::GpuReady(Gpu::new().await));
			});
		}
	}

	fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
		match event {
			UserEvent::GpuReady(gpu) => self.gpu_ready(event_loop, gpu),
		}
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
		let (Some(app), Some(entry)) = (self.app.as_mut(), self.windows.get_mut(&id)) else {
			return;
		};
		let mut close = false;
		match event {
			WindowEvent::RedrawRequested => {
				let now = Instant::now();
				let delta = now.duration_since(entry.last_frame).as_secs_f64();
				entry.last_frame = now;
				{
					let mut ctx = WindowContext {
						app,
						window: &entry.window,
						canvas: &mut entry.canvas,
						input: &entry.input,
						delta,
						close: &mut close,
					};
					entry.handler.frame(&mut ctx);
				}
				entry.input.end_frame();
				let presenter = self
					.presenters
					.entry(entry.view_format)
					.or_insert_with(|| Presenter::new(app.gpu().device(), entry.view_format));
				present(app.gpu(), entry, presenter);
				if entry.continuous {
					entry.window.request_redraw();
				}
			}
			WindowEvent::CloseRequested => {
				let mut ctx = WindowContext {
					app,
					window: &entry.window,
					canvas: &mut entry.canvas,
					input: &entry.input,
					delta: 0.0,
					close: &mut close,
				};
				close |= entry.handler.close_requested(&mut ctx);
			}
			WindowEvent::Resized(size) => {
				let (width, height) = (size.width.max(1), size.height.max(1));
				entry.surface_config.width = width;
				entry.surface_config.height = height;
				entry.surface.configure(app.gpu().device(), &entry.surface_config);
				if let Err(e) = entry.canvas.resize(width, height) {
					error!("purple: could not resize window canvas: {e}");
				}
				let presenter = self
					.presenters
					.entry(entry.view_format)
					.or_insert_with(|| Presenter::new(app.gpu().device(), entry.view_format));
				entry.present_source = presenter.bind_group(app.gpu().device(), entry.canvas.texture().view());
				let mut ctx = WindowContext {
					app,
					window: &entry.window,
					canvas: &mut entry.canvas,
					input: &entry.input,
					delta: 0.0,
					close: &mut close,
				};
				entry.handler.resized(&mut ctx);
				entry.window.request_redraw();
			}
			WindowEvent::CursorMoved { position, .. } => {
				entry.input.cursor_moved(Point::new(position.x, position.y));
				redraw_on_input(entry);
			}
			WindowEvent::CursorLeft { .. } => {
				entry.input.cursor_left();
				redraw_on_input(entry);
			}
			WindowEvent::MouseInput { state, button, .. } => {
				entry.input.mouse_input(button, state);
				redraw_on_input(entry);
			}
			WindowEvent::MouseWheel { delta, .. } => {
				entry.input.wheel(delta);
				redraw_on_input(entry);
			}
			WindowEvent::KeyboardInput { event, .. } => {
				entry.input.keyboard(&event);
				redraw_on_input(entry);
			}
			WindowEvent::Focused(focused) => entry.input.focus(focused),
			_ => {}
		}
		if close {
			self.windows.remove(&id);
		}
		self.after_callback(event_loop);
	}
}

impl Runner {
	fn gpu_ready(&mut self, event_loop: &ActiveEventLoop, gpu: Result<Gpu>) {
		let gpu = match gpu {
			Ok(gpu) => gpu,
			Err(e) => return self.fail(event_loop, e),
		};
		let mut app = AppContext::new(gpu);
		if let Some(init) = self.init.take() {
			init(&mut app);
		}
		self.app = Some(app);
		self.after_callback(event_loop);
	}

	/// Open windows requested during the callback, and exit when asked to
	/// or when no window is left.
	fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
		let Some(app) = self.app.as_mut() else { return };
		for pending in std::mem::take(&mut app.pending) {
			match open_window(event_loop, app.gpu(), &mut self.presenters, pending) {
				Ok(entry) => {
					self.windows.insert(entry.window.id(), entry);
				}
				Err(e) => return self.fail(event_loop, e),
			}
		}
		if app.exit {
			self.windows.clear();
		}
		if self.windows.is_empty() {
			event_loop.exit();
		}
	}

	fn fail(&mut self, event_loop: &ActiveEventLoop, e: Error) {
		error!("purple: {e}");
		self.error.get_or_insert(e);
		self.windows.clear();
		event_loop.exit();
	}
}

fn redraw_on_input(entry: &WindowEntry) {
	if !entry.continuous {
		entry.window.request_redraw();
	}
}

fn open_window(
	event_loop: &ActiveEventLoop,
	gpu: &Gpu,
	presenters: &mut HashMap<wgpu::TextureFormat, Presenter>,
	PendingWindow { config, handler }: PendingWindow,
) -> Result<WindowEntry> {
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
	surface.configure(gpu.device(), &surface_config);

	let canvas = gpu.create_canvas(width, height)?;
	let presenter = presenters
		.entry(view_format)
		.or_insert_with(|| Presenter::new(gpu.device(), view_format));
	let present_source = presenter.bind_group(gpu.device(), canvas.texture().view());
	window.request_redraw();

	Ok(WindowEntry {
		window,
		surface,
		surface_config,
		view_format,
		canvas,
		present_source,
		input: Input::default(),
		handler,
		continuous: config.continuous,
		last_frame: Instant::now(),
	})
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

/// Flush the window's canvas and copy it onto the surface.
fn present(gpu: &Gpu, entry: &mut WindowEntry, presenter: &Presenter) {
	if let Err(e) = entry.canvas.flush() {
		error!("purple: rendering failed: {e}");
	}
	let frame = match entry.surface.get_current_texture() {
		wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
		wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
			entry.surface.configure(gpu.device(), &entry.surface_config);
			entry.window.request_redraw();
			return;
		}
		wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
		wgpu::CurrentSurfaceTexture::Validation => {
			warn!("purple: surface validation error; skipping frame");
			return;
		}
	};
	let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
		format: Some(entry.view_format),
		..Default::default()
	});
	let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
		label: Some("purple present"),
	});
	presenter.draw(&mut encoder, &view, &entry.present_source);
	gpu.queue().submit([encoder.finish()]);
	entry.window.pre_present_notify();
	gpu.queue().present(frame);
}

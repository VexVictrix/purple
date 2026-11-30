//! One window: its surface, backbuffer canvas, input, vars and events.
//!
//! Resize rules (each one fixed a real bug, keep them):
//! - A `Resized` event reconfigures the surface and resizes the canvas right
//!   away, on this thread, so the canvas, surface and window always agree.
//! - Before every frame the window's `inner_size()` is checked too: when
//!   `request_inner_size` applies a size immediately (always on Wayland),
//!   winit sends no `Resized` at all.
//! - Same-size changes are skipped: Wayland sends them (e.g. on focus
//!   changes), and reconfiguring a surface waits for the GPU to go idle.

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use crosslog::prelude::{error, warn};
use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Window};

use super::context::{CallbackFlags, Payload, Setting};
use super::event::WindowInput;
use super::listeners::Listen;
use super::on::WindowEvents;
use super::pacing::{self, Instant, PacingState, Redraw, Wake};
use super::present::Presenter;
use super::{AppContext, Event, Input, Vars, WindowConfig, WindowContext, WindowId, WindowSetup};
use crate::canvas::Canvas;
use crate::gpu::Gpu;
use crate::{Error, Result};

pub(crate) struct WindowState {
	pub(crate) id: WindowId,
	pub(crate) window: Arc<Window>,
	surface: wgpu::Surface<'static>,
	surface_config: wgpu::SurfaceConfiguration,
	/// Non-sRGB view of the surface format; the canvas is already sRGB-encoded.
	view_format: wgpu::TextureFormat,
	presenter: Presenter,
	/// Size uniform and bind group for the present shader. The bind group
	/// points at the canvas texture, so it is rebuilt when that changes.
	present_size: wgpu::Buffer,
	present_source: wgpu::BindGroup,
	present_texture: vello_gpu::TextureId,
	canvas: Canvas,
	input: Input,
	vars: Vars,
	on: WindowEvents,
	redraw: Redraw,
	last_frame: Instant,
	/// The platform says the window can't be seen (`WindowEvent::Occluded`).
	occluded: bool,
	/// When to draw next, for [`Wake::At`]; the runner checks it in
	/// `about_to_wait`.
	next_frame_at: Option<Instant>,
}

impl WindowState {
	pub(crate) fn open(event_loop: &ActiveEventLoop, gpu: &Gpu, id: WindowId, config: WindowConfig) -> Result<Self> {
		let (instance, adapter) = gpu.inner.instance.as_ref().ok_or_else(|| {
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

		let canvas = gpu.create_canvas(width, height)?;
		let presenter = Presenter::new(gpu.device(), view_format);
		let present_size = Presenter::size_buffer(gpu.device());
		Presenter::write_size(gpu.queue(), &present_size, width, height);
		let present_source = presenter.bind_group(gpu.device(), canvas.texture().view(), &present_size);
		let present_texture = canvas.texture().id();
		window.request_redraw();

		Ok(Self {
			id,
			window,
			surface,
			surface_config,
			view_format,
			presenter,
			present_size,
			present_source,
			present_texture,
			canvas,
			input: Input::default(),
			vars: Vars::new(id.0),
			on: WindowEvents::default(),
			redraw: config.redraw,
			last_frame: Instant::now(),
			occluded: false,
			next_frame_at: None,
		})
	}

	/// Run the window's initializer: it creates vars and adds listeners.
	/// A panic in it is returned as an error (the window is then dropped).
	pub(crate) fn initialize(&mut self, app: &AppContext, init: impl FnOnce(&mut WindowSetup)) -> Result<()> {
		let mut setup = WindowSetup {
			on: &mut self.on,
			vars: &mut self.vars,
			app: *app,
			id: self.id,
			window: &self.window,
			size: self.canvas.size(),
		};
		panic::catch_unwind(AssertUnwindSafe(|| init(&mut setup))).map_err(|payload| {
			Error::Window(format!(
				"window {:?}: its initializer panicked: {}",
				self.id,
				panic_message(&*payload)
			))
		})
	}

	/// Handle one input. Returns `true` if the window should close.
	pub(crate) fn event(&mut self, app: &AppContext, input: WindowInput) -> bool {
		let mut flags = CallbackFlags::default();
		let flags = &mut flags;
		// User input (not frames, resizes or occlusion, which handle redraws
		// themselves): an on-demand window shows its effect.
		let user_input = matches!(
			input,
			WindowInput::Focused(_)
				| WindowInput::CursorMoved(_)
				| WindowInput::CursorLeft
				| WindowInput::Mouse { .. }
				| WindowInput::Scroll(_)
				| WindowInput::Key(_)
				| WindowInput::Modifiers(_)
		);
		match input {
			WindowInput::Resized(size) => self.resize(app, size.width, size.height, flags),
			WindowInput::Redraw => {
				// Not every size change sends `Resized`: when
				// `request_inner_size` applies the size immediately (always on
				// Wayland) winit sends no event. So check before every frame.
				let size = self.window.inner_size();
				self.resize(app, size.width, size.height, flags);
				if !flags.close {
					self.frame(app, flags);
				}
			}
			WindowInput::CloseRequested => {
				self.fire(app, 0.0, flags, |on| &mut on.close_requested, |l, ctx| l(ctx));
				flags.close |= !flags.keep_open;
			}
			WindowInput::Occluded(occluded) => {
				self.occluded = occluded;
				if occluded {
					self.next_frame_at = None;
				} else {
					self.window.request_redraw();
				}
			}
			WindowInput::Focused(focused) => {
				self.input.focus(focused);
				self.fire(app, 0.0, flags, |on| &mut on.focus, |l, ctx| l(ctx, focused));
			}
			WindowInput::CursorMoved(position) => {
				self.input.cursor_moved(position);
				self.fire(app, 0.0, flags, |on| &mut on.mouse_moved, |l, ctx| l(ctx, position));
			}
			WindowInput::CursorLeft => {
				self.input.cursor_left();
				self.fire(app, 0.0, flags, |on| &mut on.mouse_left, |l, ctx| l(ctx));
			}
			WindowInput::Mouse { button, pressed } => {
				self.input.mouse_input(button, pressed);
				if pressed {
					self.fire(app, 0.0, flags, |on| &mut on.mouse_down, |l, ctx| l(ctx, button));
				} else {
					self.fire(app, 0.0, flags, |on| &mut on.mouse_up, |l, ctx| l(ctx, button));
				}
			}
			WindowInput::Scroll(delta) => {
				self.input.scroll(delta);
				self.fire(app, 0.0, flags, |on| &mut on.scroll, |l, ctx| l(ctx, delta));
			}
			WindowInput::Key(key) => {
				self.input.keyboard(key.clone());
				if key.pressed {
					self.fire(app, 0.0, flags, |on| &mut on.key_down, |l, ctx| l(ctx, &key));
					if let Some(text) = &key.text {
						self.fire(app, 0.0, flags, |on| &mut on.text, |l, ctx| l(ctx, text));
					}
				} else {
					self.fire(app, 0.0, flags, |on| &mut on.key_up, |l, ctx| l(ctx, &key));
				}
			}
			WindowInput::Modifiers(modifiers) => self.input.set_modifiers(modifiers),
		}
		if user_input && self.redraw == Redraw::OnDemand && !flags.close {
			self.window.request_redraw();
		}
		flags.close
	}

	/// Reconfigure the surface and resize the canvas, right away.
	fn resize(&mut self, app: &AppContext, width: u32, height: u32, flags: &mut CallbackFlags) {
		let (width, height) = (width.max(1), height.max(1));
		if (width, height) == (self.surface_config.width, self.surface_config.height) {
			return;
		}
		let gpu = app.gpu().clone();
		self.surface_config.width = width;
		self.surface_config.height = height;
		gpu.configure_surface(&self.surface, &self.surface_config);

		if let Err(e) = self.canvas.resize(width, height) {
			error!("purple: could not resize window canvas: {e}");
		}
		let size = self.canvas.size();
		Presenter::write_size(gpu.queue(), &self.present_size, size.width, size.height);
		let texture = self.canvas.texture();
		if texture.id() != self.present_texture {
			self.present_texture = texture.id();
			self.present_source = self
				.presenter
				.bind_group(gpu.device(), texture.view(), &self.present_size);
		}

		let delta = self.last_frame.elapsed().as_secs_f64();
		self.fire(app, delta, flags, |on| &mut on.resized, |l, ctx| l(ctx));
		self.window.request_redraw();
	}

	/// Fire `frame`, then flush the canvas and show it.
	fn frame(&mut self, app: &AppContext, flags: &mut CallbackFlags) {
		let now = Instant::now();
		let delta = now.duration_since(self.last_frame).as_secs_f64();
		self.last_frame = now;
		self.fire(app, delta, flags, |on| &mut on.frame, |l, ctx| l(ctx));
		self.input.end_frame();
		if flags.close {
			return;
		}
		let unavailable = !self.present(app.gpu());
		self.schedule(unavailable, Instant::now());
	}

	/// Act on [`pacing::next_frame`] after a frame.
	fn schedule(&mut self, unavailable: bool, now: Instant) {
		let state = PacingState {
			redraw: self.redraw,
			occluded: self.occluded,
			unavailable,
			last_frame: self.last_frame,
		};
		self.next_frame_at = None;
		match pacing::next_frame(state, now) {
			Wake::Now => self.window.request_redraw(),
			Wake::At(at) => self.next_frame_at = Some(at),
			Wake::OnRequest => {}
		}
	}

	/// If a scheduled frame is due, request it. Returns when the next one
	/// is due otherwise, for the event loop's wait.
	pub(crate) fn poll_scheduled(&mut self, now: Instant) -> Option<Instant> {
		let at = self.next_frame_at?;
		if at <= now {
			self.next_frame_at = None;
			self.window.request_redraw();
			None
		} else {
			Some(at)
		}
	}

	/// Flush the canvas and show it. Returns `false` if there was no surface
	/// texture to show it on (the frame is retried later), `true` otherwise.
	fn present(&mut self, gpu: &Gpu) -> bool {
		let frame = match self.surface.get_current_texture() {
			wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
			other => {
				// Nothing to show on, but keep the canvas up to date.
				if let Err(e) = self.canvas.flush() {
					error!("purple: rendering failed: {e}");
				}
				match other {
					// Fixed by reconfiguring: draw again right away.
					wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
						gpu.configure_surface(&self.surface, &self.surface_config);
						self.window.request_redraw();
						return true;
					}
					wgpu::CurrentSurfaceTexture::Validation => {
						warn!("purple: surface validation error; skipping frame")
					}
					// Timed out or occluded.
					_ => {}
				}
				return false;
			}
		};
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
		true
	}

	/// Fire the `message::<T>()` event with a message sent to this window.
	/// Returns `true` if the window should close.
	pub(crate) fn deliver<T: 'static>(&mut self, app: &AppContext, payload: Payload) -> bool {
		let message = payload
			.downcast::<T>()
			.expect("an envelope's deliver function matches its payload's type");
		let mut flags = CallbackFlags::default();
		self.fire(
			app,
			0.0,
			&mut flags,
			|on| &mut on.message::<T>().0,
			|l, ctx| l(ctx, &message),
		);
		if self.redraw == Redraw::OnDemand && !flags.close {
			self.window.request_redraw();
		}
		flags.close
	}

	/// Fire one of the window's events: call its listeners with a context.
	/// The listeners are taken out of the event meanwhile, so they can add
	/// or remove listeners (see [`Event`]).
	///
	/// If a listener panics, the panic is logged and the window closes after
	/// this callback; other windows keep running. (Only where panics unwind:
	/// not on the web, where a panic aborts.)
	fn fire<F: ?Sized>(
		&mut self,
		app: &AppContext,
		delta: f64,
		flags: &mut CallbackFlags,
		event: fn(&mut WindowEvents) -> &mut Event<F>,
		mut call: impl FnMut(&mut F, &mut WindowContext) -> Listen,
	) {
		let mut firing = event(&mut self.on).take();
		let mut ctx = WindowContext {
			canvas: &mut self.canvas,
			input: &self.input,
			vars: &mut self.vars,
			on: &mut self.on,
			app: *app,
			id: self.id,
			window: &self.window,
			delta,
			flags: &mut *flags,
		};
		// The window is closed right after a panic, so nothing observes the
		// listeners, vars or canvas half-updated.
		let result = panic::catch_unwind(AssertUnwindSafe(|| firing.fire(|listener| call(listener, &mut ctx))));
		event(&mut self.on).restore(firing);
		if let Err(payload) = result {
			error!(
				"purple: window {:?} closed: a listener panicked: {}",
				self.id,
				panic_message(&*payload)
			);
			flags.close = true;
		}
	}

	/// Apply a change queued through [`WindowRef`](super::WindowRef).
	pub(crate) fn apply(&mut self, gpu: &Gpu, setting: Setting) {
		match setting {
			Setting::Title(title) => self.window.set_title(&title),
			Setting::Size(width, height) => {
				// The new size is picked up by `Resized`, or (when applied
				// immediately, with no event) by the check before the next frame.
				let _ = self.window.request_inner_size(PhysicalSize::new(width, height));
			}
			Setting::MinSize(size) => self
				.window
				.set_min_inner_size(size.map(|s| PhysicalSize::new(s.width, s.height))),
			Setting::Fullscreen(on) => self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None))),
			Setting::Decorations(on) => self.window.set_decorations(on),
			Setting::Resizable(on) => self.window.set_resizable(on),
			Setting::Vsync(on) => {
				let mode = present_mode(on);
				if self.surface_config.present_mode != mode {
					self.surface_config.present_mode = mode;
					gpu.configure_surface(&self.surface, &self.surface_config);
				}
			}
			Setting::Redraw(redraw) => {
				self.redraw = redraw;
				self.next_frame_at = None;
			}
		}
		self.window.request_redraw();
	}
}

fn present_mode(vsync: bool) -> wgpu::PresentMode {
	if vsync {
		wgpu::PresentMode::AutoVsync
	} else {
		wgpu::PresentMode::AutoNoVsync
	}
}

/// The message of a panic payload, if it has one.
fn panic_message(payload: &(dyn Any + Send)) -> &str {
	payload
		.downcast_ref::<&str>()
		.copied()
		.or_else(|| payload.downcast_ref::<String>().map(String::as_str))
		.unwrap_or("(no message)")
}

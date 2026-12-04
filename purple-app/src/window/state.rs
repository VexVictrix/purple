//! One window: its surface, scene, backbuffer canvas, input, vars and events.
//!
//! Resize rules (each one fixed a real bug, keep them):
//! - A `Resized` event reconfigures the surface and resizes the canvas right
//!   away, on this thread, so the canvas, surface and window always agree.
//! - The size comes from the window's size of record ([`WindowSize`]), which
//!   only the event loop's thread writes, never from the platform's live
//!   `inner_size()`: on a window thread that could change halfway through a
//!   frame. Before every frame the record is checked too, because a size set
//!   with `request_inner_size` takes effect with no `Resized` (on Wayland).
//! - Same-size changes are skipped: Wayland sends them (e.g. on focus
//!   changes), and reconfiguring a surface waits for the GPU to go idle.

use std::any::Any;
use std::mem::ManuallyDrop;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use crosslog::prelude::{error, warn};
use winit::window::Window;

use super::native::{NativeWindow, present_mode, present_notify};
use super::present::Presenter;
use super::size::WindowSize;
use crate::app::{Payload, Setting};
use crate::canvas::Canvas;
use crate::events::WindowEvents;
use crate::events::listeners::Listen;
use crate::gpu::Gpu;
use crate::input::types::WindowInput;
use crate::color::Color;
use crate::math::{Affine, Dimensions};
use crate::scene::Scene;
use crate::pacing::{self, Instant, PacingState, Redraw, Wake};
use crate::window::CallbackFlags;
use crate::{AppContext, Event, Input, Vars, WindowContext, WindowId, WindowSetup};
use crate::{Error, Result};

pub(crate) struct WindowState {
	pub(crate) id: WindowId,
	pub(crate) window: Arc<Window>,
	/// Written by the event loop's thread only.
	pub(crate) size: Arc<WindowSize>,
	/// Dropped by [`Gpu::drop_surface`] in `Drop`, never on its own.
	surface: ManuallyDrop<wgpu::Surface<'static>>,
	gpu: Gpu,
	surface_config: wgpu::SurfaceConfiguration,
	/// The size the window had when the canvas was last fitted to it: what
	/// callbacks see as `window_size()`. The surface follows the canvas at
	/// `present`, so it can be older.
	frame_size: Dimensions<u32>,
	/// Non-sRGB view of the surface format; the canvas is already sRGB-encoded.
	view_format: wgpu::TextureFormat,
	presenter: Presenter,
	/// Size uniform and bind group for the present shader. The bind group
	/// points at the canvas texture, so it is rebuilt when that changes.
	present_size: wgpu::Buffer,
	present_source: wgpu::BindGroup,
	present_texture: vello_gpu::TextureId,
	canvas: Canvas,
	/// What the window shows; rendered into `canvas` after `frame`.
	scene: Scene,
	/// What the canvas showed right after the scene was last rendered: if it
	/// still matches, the canvas shows the scene as it is now.
	rendered: Option<Rendered>,
	input: Input,
	vars: Vars,
	on: WindowEvents,
	redraw: Redraw,
	last_frame: Instant,
	/// The platform says the window can't be seen (`WindowEvent::Occluded`).
	occluded: bool,
	/// When to draw next, for [`Wake::At`]; checked by the event loop's
	/// `about_to_wait` (one thread), or the window's own thread.
	next_frame_at: Option<Instant>,
}

impl WindowState {
	/// Finish opening a window: `canvas` (the surface's size) becomes its
	/// backbuffer. Runs on the window's thread, so the canvas can use that
	/// thread's render core.
	pub(crate) fn new(native: NativeWindow, canvas: Canvas, gpu: &Gpu) -> Self {
		let NativeWindow {
			id,
			window,
			surface,
			surface_config,
			view_format,
			redraw,
			size,
		} = native;
		let (width, height) = (surface_config.width, surface_config.height);
		let presenter = Presenter::new(gpu.device(), view_format);
		let present_size = Presenter::size_buffer(gpu.device());
		Presenter::write_size(gpu.queue(), &present_size, width, height);
		let present_source = presenter.bind_group(gpu.device(), canvas.texture().view(), &present_size);
		let present_texture = canvas.texture().id();
		window.request_redraw();
		let mut scene = gpu.create_scene();
		scene.set_damage_tracking(tracks_damage(redraw));

		Self {
			id,
			window,
			size,
			surface: ManuallyDrop::new(surface),
			gpu: gpu.clone(),
			frame_size: Dimensions::new(surface_config.width, surface_config.height),
			surface_config,
			view_format,
			presenter,
			present_size,
			present_source,
			present_texture,
			canvas,
			scene,
			rendered: None,
			input: Input::default(),
			vars: Vars::new(id.0),
			on: WindowEvents::default(),
			redraw,
			last_frame: Instant::now(),
			occluded: false,
			next_frame_at: None,
		}
	}

	/// When the next scheduled frame is due, if one is (see [`Wake::At`]).
	#[cfg_attr(not(threaded), allow(dead_code))]
	pub(crate) fn next_scheduled(&self) -> Option<Instant> {
		self.next_frame_at
	}

	/// Run the window's initializer: it creates vars and adds listeners.
	/// A panic in it is returned as an error (the window is then dropped).
	pub(crate) fn initialize(&mut self, app: &AppContext, init: impl FnOnce(&mut WindowSetup)) -> Result<()> {
		let mut setup = WindowSetup {
			scene: &mut self.scene,
			canvas: &mut self.canvas,
			on: &mut self.on,
			vars: &mut self.vars,
			app: *app,
			id: self.id,
			window: &self.window,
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
			// The event's own size may be stale by now (a window thread runs
			// behind the event loop); the record is the latest.
			WindowInput::Resized(_) => {
				let size = self.size.get();
				self.resize(app, size.width, size.height, flags);
			}
			WindowInput::Redraw => {
				// Not every size change sends `Resized` (see the module docs),
				// so check before every frame.
				let size = self.size.get();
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
		let gpu = app.gpu().clone();
		self.frame_size = Dimensions::new(width, height);
		// `present` fits the surface to the canvas.
		if self.canvas.size() == Dimensions::new(width, height) {
			return;
		}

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

	/// Fire `frame`, then render the scene and show it.
	fn frame(&mut self, app: &AppContext, flags: &mut CallbackFlags) {
		let now = Instant::now();
		let delta = now.duration_since(self.last_frame).as_secs_f64();
		self.last_frame = now;
		let draws = self.canvas.draw_count();
		self.fire(app, delta, flags, |on| &mut on.frame, |l, ctx| l(ctx));
		self.input.end_frame();
		if flags.close {
			return;
		}
		// A listener that drew into the canvas itself (rendered, ran an
		// effect) is shown as it left it. Otherwise the scene is rendered,
		// unless the canvas already shows this version of it.
		let render = self.canvas.draw_count() == draws && self.rendered != Some(self.rendered_now());
		let unavailable = !self.present(app.gpu(), render);
		self.schedule(unavailable, Instant::now());
	}

	fn rendered_now(&self) -> Rendered {
		Rendered {
			scene_version: self.scene.version(),
			draws: self.canvas.draw_count(),
			background: self.canvas.background(),
			view: self.canvas.view(),
		}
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

	/// Configure the surface to `width`x`height` if it isn't already. Skipped
	/// when unchanged: Wayland sends same-size changes, and configuring
	/// waits for the GPU to go idle.
	fn fit_surface(&mut self, gpu: &Gpu, width: u32, height: u32) {
		if (width, height) == (self.surface_config.width, self.surface_config.height) {
			return;
		}
		self.surface_config.width = width;
		self.surface_config.height = height;
		gpu.configure_surface(&self.surface, &self.surface_config);
	}

	/// Render the scene into the canvas (if `render`), then show the canvas.
	/// Returns `false` if there was no surface texture to show it on (the
	/// frame is retried later), `true` otherwise.
	fn present(&mut self, gpu: &Gpu, render: bool) -> bool {
		// Show the frame at the size it was drawn for. On Wayland the window
		// takes that size together with this frame (synchronized resize), so
		// the content always fills the window exactly. If the window was resized
		// while the frame was drawn, the next frame catches up.
		let canvas = self.canvas.size();
		self.fit_surface(gpu, canvas.width, canvas.height);
		let latest = self.size.get();
		if canvas != Dimensions::new(latest.width.max(1), latest.height.max(1)) {
			self.window.request_redraw();
		}
		let scene = render.then_some(&self.scene);
		let frame = match self.surface.get_current_texture() {
			wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
			other => {
				// Nothing to show on, but keep the canvas up to date.
				if let Err(e) = self.canvas.render_then(scene, |_| {}) {
					error!("purple: rendering failed: {e}");
				} else if render {
					self.rendered = Some(self.rendered_now());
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
		if let Err(e) = self.canvas.render_then(scene, |encoder| presenter.draw(encoder, &view, source)) {
			error!("purple: rendering failed: {e}");
		} else if render {
			self.rendered = Some(self.rendered_now());
		}
		present_notify(&self.window, self.surface_config.width, self.surface_config.height);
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
			scene: &mut self.scene,
			canvas: &mut self.canvas,
			input: &self.input,
			vars: &mut self.vars,
			on: &mut self.on,
			app: *app,
			id: self.id,
			window: &self.window,
			window_size: self.frame_size,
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
			// Applied by the event loop's thread (`size::apply_platform`),
			// which then records the window's size.
			Setting::Title(_)
			| Setting::Size(..)
			| Setting::MinSize(_)
			| Setting::Fullscreen(_)
			| Setting::Decorations(_)
			| Setting::Resizable(_) => {}
			Setting::Vsync(on) => {
				let mode = present_mode(on);
				if self.surface_config.present_mode != mode {
					self.surface_config.present_mode = mode;
					gpu.configure_surface(&self.surface, &self.surface_config);
				}
			}
			Setting::Redraw(redraw) => {
				self.redraw = redraw;
				self.scene.set_damage_tracking(tracks_damage(redraw));
				self.next_frame_at = None;
			}
		}
		self.window.request_redraw();
	}
}

/// Windows that draw every frame redraw everything anyway, so their scenes
/// skip the bookkeeping; the others redraw only what changed.
fn tracks_damage(redraw: Redraw) -> bool {
	redraw != Redraw::Continuous
}

/// See [`WindowState::rendered`].
#[derive(Clone, Copy, PartialEq)]
struct Rendered {
	scene_version: u64,
	draws: u64,
	background: Option<Color>,
	view: Affine,
}

impl Drop for WindowState {
	fn drop(&mut self) {
		// SAFETY: `surface` is never used again: this is the last thing that
		// touches it, and the field itself is `ManuallyDrop`.
		let surface = unsafe { ManuallyDrop::take(&mut self.surface) };
		self.gpu.drop_surface(surface);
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

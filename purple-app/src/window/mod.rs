//! Windows through winit.
//!
//! Every window is equal (none is the "main" one) and is set up by an
//! **initializer**: a closure or function that runs once the window and its
//! canvas exist. It creates the window's data and adds **event listeners**.
//!
//! ```no_run
//! use purple_app::prelude::*;
//!
//! #[purple_app::main]
//! fn main(app: &AppContext) -> purple_app::Result<()> {
//!     app.create_window(WindowConfig::new().with_title("Explicit"), |w| {
//!         // Window variables: values the window owns, shared by its listeners.
//!         let clicks = w.var(0u32);
//!
//!         // What the window shows: nodes in its scene, changed by listeners.
//!         let style = TextStyle::new(24.0, Color::WHITE);
//!         let label = w.scene.add(w.scene.root(), Text::new(w.gpu().fonts(), "0 clicks", &style));
//!         w.canvas.set_background(Color::BLACK);
//!
//!         w.on.mouse_down += move |ctx, _button| {
//!             ctx[clicks] += 1;
//!             let text = format!("{} clicks", ctx[clicks]);
//!             ctx.scene[label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &style);
//!         };
//!         w.on.key_down += |ctx, key| {
//!             if key.key == Key::Escape {
//!                 ctx.close();
//!             }
//!         };
//!     })?;
//!     Ok(())
//! }
//! ```
//!
//! - **Events** ([`WindowEvents`], `w.on` / `ctx.on`): `+=` adds a listener for
//!   good; `.add(…)` returns a [`Subscription`](crate::Subscription) that removes it when dropped; a
//!   listener removes itself by returning [`Listen::Stop`](crate::Listen::Stop). Input can also be
//!   polled any time through `ctx.input` ([`Input`]): by position
//!   (`key(Key::KeyW)`) or by meaning in the user's layout (`char('z')`).
//! - **Window variables** ([`Var`]): `w.var(value)` returns a `Copy` handle; read
//!   and write it with `ctx[var]`. [`macro@crate::window`] turns plain `let mut`
//!   locals into these for you.
//! - **Drawing** ([`Scene`]): every window has a scene, `w.scene` / `ctx.scene`.
//!   After the `frame` listeners run, the window renders it into its canvas
//!   (`ctx.canvas`, the backbuffer) and shows it, redrawing only the parts that
//!   changed; when nothing changed, the last render is shown again. Under
//!   [`Redraw::Continuous`] the scene doesn't track damage and every frame is a
//!   full redraw. A `frame` listener can also render or run
//!   effects on `ctx.canvas` itself, and the window then shows the canvas as is.
//! - **The context** ([`WindowContext`]): `ctx.scene`, `ctx.canvas`, `ctx.input`,
//!   `ctx.vars` and `ctx.on` are fields, so they can be used together; `ctx.window()`
//!   changes the window ([`WindowRef`]), `ctx.app()` reaches the app ([`AppContext`]).
//! - **Between windows:** [`Shared`](crate::Shared) for data several windows read and write;
//!   typed messages (`app.window(id).send(value)`, received with
//!   `w.on.message::<T>()`) for notifications.
//! - **Pacing** ([`Redraw`]): continuous, on demand, or a target frame rate.
//!
//! One winit event loop on the main thread drives every window (windows on
//! their own threads come later). A resize reconfigures the surface and resizes
//! the canvas right away; frames are drawn on `RedrawRequested`.

pub mod config;
pub(crate) mod native;
mod present;
pub(crate) mod size;
pub(crate) mod state;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub(crate) mod web;

pub use config::WindowConfig;

use std::cell::RefCell;
use std::ops::{Index, IndexMut};

use winit::window::Window;

use crate::app::{Command, Envelope, Setting};
use crate::canvas::Canvas;
use crate::events::WindowEvents;
use crate::gpu::Gpu;
use crate::math::Dimensions;
use crate::scene::Scene;
use crate::window::state::WindowState;
use crate::{AppContext, Input, MaybeSend, Redraw, Result, Var, Vars};

/// Identifies a window for as long as the app runs. Ids are never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub(crate) u64);

/// Changes to one window, queued until the current callback returns.
/// Methods chain: `app.window(id).set_title("Paused").set_size(640, 480);`
pub struct WindowRef<'a> {
	pub(crate) commands: &'a RefCell<Vec<Command>>,
	pub(crate) id: WindowId,
}

impl WindowRef<'_> {
	pub fn id(&self) -> WindowId {
		self.id
	}

	fn set(&mut self, setting: Setting) -> &mut Self {
		self.commands.borrow_mut().push(Command::Set(self.id, setting));
		self
	}

	pub fn set_title(&mut self, title: impl Into<String>) -> &mut Self {
		self.set(Setting::Title(title.into()))
	}

	/// Ask for a new inner size in physical pixels. The window manager may
	/// pick a different one (or ignore it, e.g. when tiled); the canvas
	/// follows whatever size the window ends up with.
	pub fn set_size(&mut self, width: u32, height: u32) -> &mut Self {
		self.set(Setting::Size(width, height))
	}

	pub fn set_min_size(&mut self, size: Option<(u32, u32)>) -> &mut Self {
		self.set(Setting::MinSize(size.map(|(w, h)| Dimensions::new(w, h))))
	}

	pub fn set_fullscreen(&mut self, fullscreen: bool) -> &mut Self {
		self.set(Setting::Fullscreen(fullscreen))
	}

	pub fn set_decorations(&mut self, decorations: bool) -> &mut Self {
		self.set(Setting::Decorations(decorations))
	}

	pub fn set_resizable(&mut self, resizable: bool) -> &mut Self {
		self.set(Setting::Resizable(resizable))
	}

	pub fn set_vsync(&mut self, vsync: bool) -> &mut Self {
		self.set(Setting::Vsync(vsync))
	}

	/// How often the window draws (see [`Redraw`]).
	pub fn set_redraw(&mut self, redraw: Redraw) -> &mut Self {
		self.set(Setting::Redraw(redraw))
	}

	/// Shorthand: `true` for [`Redraw::Continuous`], `false` for [`Redraw::OnDemand`].
	pub fn set_continuous(&mut self, continuous: bool) -> &mut Self {
		self.set_redraw(if continuous {
			Redraw::Continuous
		} else {
			Redraw::OnDemand
		})
	}

	pub fn close(&mut self) {
		self.commands.borrow_mut().push(Command::Close(self.id));
	}

	/// Send `message` to the window: its [`message::<T>()`](super::WindowEvents::message)
	/// listeners get it after the current callback. Dropped if the window is
	/// closed or nobody listens to `T`. `MaybeSend`, since messages cross
	/// threads where windows have their own.
	pub fn send<T: MaybeSend + 'static>(&mut self, message: T) -> &mut Self {
		let envelope = Envelope {
			payload: Box::new(message),
			deliver: WindowState::deliver::<T>,
		};
		self.commands.borrow_mut().push(Command::Send(self.id, envelope));
		self
	}
}

/// What a window's initializer gets: create vars, add listeners, build the scene.
///
/// ```ignore
/// app.create_window(config, |w| {
///     let pos = w.var(Point::ZERO);
///     w.on.frame += move |ctx| { let p = ctx[pos]; /* … */ };
/// })?;
/// ```
pub struct WindowSetup<'a> {
	/// What the window shows (see [`WindowContext::scene`]).
	pub scene: &'a mut Scene,
	/// The window's backbuffer (see [`WindowContext::canvas`]), e.g. to set
	/// its background or view.
	pub canvas: &'a mut Canvas,
	/// The window's events.
	pub on: &'a mut WindowEvents,
	/// The window's variables (also created with [`var`](Self::var)).
	pub vars: &'a mut Vars,
	pub(crate) app: AppContext<'a>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
}

impl<'a> WindowSetup<'a> {
	/// Store `value` in the window; read and write it in listeners with
	/// `ctx[var]` (or `ctx.vars[var]`). See [`Var`].
	pub fn var<T: 'static>(&mut self, value: T) -> Var<T> {
		self.vars.insert(value)
	}

	pub fn id(&self) -> WindowId {
		self.id
	}

	/// Inner size in physical pixels (the canvas size).
	pub fn size(&self) -> Dimensions<u32> {
		self.canvas.size()
	}

	/// Physical pixels per logical pixel.
	pub fn scale_factor(&self) -> f64 {
		self.window.scale_factor()
	}

	pub fn gpu(&self) -> &Gpu {
		self.app.gpu()
	}

	/// App-wide access: open and change windows, or quit.
	pub fn app(&self) -> &AppContext<'a> {
		&self.app
	}

	/// Change this window (applied after the current callback).
	pub fn window(&self) -> WindowRef<'_> {
		self.app.window(self.id)
	}
}

/// Flags a listener sets for the window to act on after the callback.
#[derive(Debug, Default)]
pub(crate) struct CallbackFlags {
	pub(crate) close: bool,
	pub(crate) keep_open: bool,
}

/// Everything a window's listeners can reach during a callback.
///
/// The scene, canvas, input, vars and events are fields, so they can be
/// used together: `for p in &ctx.vars[points] { ctx.scene.add(…) }`.
pub struct WindowContext<'a> {
	/// What the window shows. After the `frame` listeners, the window renders
	/// it into [`canvas`](Self::canvas) (if it changed) and shows that.
	pub scene: &'a mut Scene,
	/// This window's backbuffer, the same size as the window in physical
	/// pixels. A `frame` listener that renders into it or runs effects on
	/// it replaces the scene's render for that frame.
	pub canvas: &'a mut Canvas,
	/// This window's input, collected since the last frame.
	pub input: &'a Input,
	/// This window's variables; `ctx[var]` is short for `ctx.vars[var]`.
	pub vars: &'a mut Vars,
	/// This window's events, to add or remove listeners.
	pub on: &'a mut WindowEvents,
	pub(crate) app: AppContext<'a>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
	/// The size this callback's window was set up for (see [`window_size`](Self::window_size)).
	pub(crate) window_size: Dimensions<u32>,
	pub(crate) delta: f64,
	pub(crate) flags: &'a mut CallbackFlags,
}

impl<'a> WindowContext<'a> {
	/// This window's id.
	pub fn id(&self) -> WindowId {
		self.id
	}

	/// Change this window (applied after the current callback).
	pub fn window(&self) -> WindowRef<'_> {
		self.app.window(self.id)
	}

	/// Inner size in physical pixels (the canvas size).
	pub fn size(&self) -> Dimensions<u32> {
		self.canvas.size()
	}

	/// Physical pixels per logical pixel (e.g. 2.0 on many HiDPI displays).
	pub fn scale_factor(&self) -> f64 {
		self.window.scale_factor()
	}

	/// Seconds since this window's previous frame (in `frame` and `resized`
	/// listeners; 0 in others).
	pub fn delta(&self) -> f64 {
		self.delta
	}

	pub fn fps(&self) -> f64 {
		if self.delta > 0.0 { 1.0 / self.delta } else { 0.0 }
	}

	pub fn gpu(&self) -> &Gpu {
		self.app.gpu()
	}

	/// App-wide access: open and change windows, or quit.
	pub fn app(&self) -> &AppContext<'a> {
		&self.app
	}

	/// Shorthand for `ctx.app().create_window(..)`.
	pub fn create_window(
		&self,
		config: WindowConfig,
		init: impl FnOnce(&mut WindowSetup) + MaybeSend + 'static,
	) -> Result<WindowId> {
		self.app.create_window(config, init)
	}

	/// Close this window after the current callback.
	pub fn close(&mut self) {
		self.flags.close = true;
	}

	/// In a `close_requested` listener: don't close after all.
	pub fn keep_open(&mut self) {
		self.flags.keep_open = true;
	}

	/// Draw another frame soon. Needed with [`Redraw::OnDemand`] when
	/// something other than input changed what to show.
	pub fn request_redraw(&self) {
		self.window.request_redraw();
	}

	/// Set this window's title right away.
	pub fn set_title(&self, title: &str) {
		self.window.set_title(title);
	}

	/// The window's inner size in physical pixels, as of this callback: the
	/// size the canvas was set to before it ran. It doesn't change during a
	/// callback, even if the window is being resized right then; the next
	/// callback sees the new size. Equal to
	/// [`size`](Self::size) unless resizing the canvas failed.
	pub fn window_size(&self) -> Dimensions<u32> {
		self.window_size
	}
}

impl<T: 'static> Index<Var<T>> for WindowContext<'_> {
	type Output = T;

	/// Short for `ctx.vars[var]`.
	fn index(&self, var: Var<T>) -> &T {
		&self.vars[var]
	}
}

impl<T: 'static> IndexMut<Var<T>> for WindowContext<'_> {
	/// Short for `ctx.vars[var]`.
	fn index_mut(&mut self, var: Var<T>) -> &mut T {
		&mut self.vars[var]
	}
}

/// The native window, for libraries that take a raw window handle.
impl wgpu::rwh::HasWindowHandle for WindowContext<'_> {
	fn window_handle(&self) -> Result<wgpu::rwh::WindowHandle<'_>, wgpu::rwh::HandleError> {
		self.window.window_handle()
	}
}

/// The display connection, for libraries that take a raw display handle.
impl wgpu::rwh::HasDisplayHandle for WindowContext<'_> {
	fn display_handle(&self) -> Result<wgpu::rwh::DisplayHandle<'_>, wgpu::rwh::HandleError> {
		self.window.display_handle()
	}
}

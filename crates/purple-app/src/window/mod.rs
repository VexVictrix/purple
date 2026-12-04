//! Windows through winit.
//!
//! Every window is equal (none is the "main" one) and is set up by an
//! **initializer**: a closure or function that runs once the window and its
//! canvas exist. It adds **event listeners** and returns the window's
//! **state**, which every listener gets first, as `&mut S`.
//!
//! ```no_run
//! # #[cfg(feature = "macros")]
//! # mod example {
//! use purple_app::prelude::*;
//!
//! /// The window's state: whatever its listeners share.
//! struct Clicks {
//!     count: u32,
//!     label: NodeId<Text>,
//!     style: TextStyle,
//! }
//!
//! fn clicks(w: &mut WindowSetup<Clicks>) -> Clicks {
//!     // What the window shows: nodes in its scene, changed by listeners.
//!     let style = TextStyle::new(24.0, Color::WHITE);
//!     let label = w.scene.add(w.scene.root(), Text::new(w.gpu().fonts(), "0 clicks", &style));
//!     w.canvas.set_background(Color::BLACK);
//!
//!     w.on.mouse_down += |s, ctx, _button| {
//!         s.count += 1;
//!         let text = format!("{} clicks", s.count);
//!         ctx.scene[s.label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.style);
//!     };
//!     w.on.key_down += |_, ctx, key| {
//!         if key.key == Key::Escape {
//!             ctx.close();
//!         }
//!     };
//!     Clicks { count: 0, label, style }
//! }
//!
//! #[purple_app::main]
//! fn main(app: &AppContext) -> purple_app::Result<()> {
//!     app.create_window(WindowConfig::new().with_title("Clicks"), clicks)?;
//!     Ok(())
//! }
//! # }
//! ```
//!
//! The state's type has to be known before the listeners are checked: name
//! it in the initializer's signature (a function, as above, or a closure
//! `|w: &mut WindowSetup<Clicks>| …`). A window without state is a
//! `WindowSetup` (state `()`) and needs no annotation. With the `macros`
//! feature, you can put `#[purple_app::window]` on a function and mark the
//! bindings its listeners share with `#[state]`. Open that function through
//! [`AppContext::create_window_inferred`]; its listeners take the context first.
//!
//! - **Events** ([`WindowEvents`], `w.on` / `ctx.on`): `+=` adds a listener for
//!   good; `.add(…)` returns a [`Subscription`](crate::Subscription) that removes it when dropped; a
//!   listener removes itself by returning [`Listen::Stop`](crate::Listen::Stop). Input can also be
//!   polled any time through `ctx.input` ([`Input`]): by position
//!   (`key(Key::KeyW)`) or by meaning in the user's layout (`char('z')`).
//! - **State**: what the initializer returns; listeners get it as `s: &mut S`,
//!   separate from `ctx`, so both can be used at once. Nothing is shared
//!   through `Rc`/`RefCell`, and there's no lookup: it's a plain struct.
//! - **Drawing** ([`Scene`]): every window has a scene, `w.scene` / `ctx.scene`.
//!   After the `frame` listeners run, the window renders it into its canvas
//!   (`ctx.canvas`, the backbuffer) and shows it, redrawing only the parts that
//!   changed; when nothing changed, the last render is shown again. Under
//!   [`Redraw::Continuous`] the scene doesn't track damage and every frame is a
//!   full redraw. A `frame` listener can also render or run
//!   effects on `ctx.canvas` itself, and the window then shows the canvas as is.
//! - **The context** ([`WindowContext`]): `ctx.scene`, `ctx.canvas`, `ctx.input`
//!   and `ctx.on` are fields, so they can be used together; `ctx.window()`
//!   changes the window ([`WindowRef`]), `ctx.app()` reaches the app ([`AppContext`]).
//! - **Between windows:** [`crate::Purple::run_with_state`] gives all windows
//!   access to one app value through `ctx.app().state()`. Use
//!   [`Shared`](crate::Shared) for synchronized fields and typed messages
//!   (`app.window(id).send(value)`) for notifications.
//! - **Pacing** ([`Redraw`]): continuous, on demand, or a target frame rate.
//!
//! With the native `threads` feature, each window runs on its own thread.
//! Inline and web builds run windows on the event-loop thread. A resize
//! reconfigures the surface and resizes the canvas right away; frames are
//! drawn on `RedrawRequested`.

pub mod config;
pub mod layer;
pub(crate) mod native;
mod present;
pub(crate) mod size;
pub(crate) mod state;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub(crate) mod web;

pub use config::WindowConfig;
pub use layer::{Anchor, ExclusiveZone, KeyboardMode, LayerShell, ShellLayer};

use std::cell::RefCell;

use winit::window::Window;

use crate::app::{Command, Setting};
use crate::canvas::Canvas;
use crate::events::WindowEvents;
use crate::gpu::Gpu;
use crate::math::Dimensions;
use crate::scene::Scene;
use crate::{AppContext, AppData, Input, MaybeSend, Redraw, Result};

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

	/// Change a layer surface's settings (see [`layer`]). They apply with the
	/// next frame. Does nothing on a normal window.
	pub fn set_layer_shell(&mut self, layer_shell: LayerShell) -> &mut Self {
		self.set(Setting::LayerShell(layer_shell))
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
		self.commands
			.borrow_mut()
			.push(Command::Send(self.id, Box::new(message)));
		self
	}
}

/// What a window's initializer gets: add listeners, build the scene. It
/// returns the window's state, an `S` (see the [module docs](self)).
///
/// ```ignore
/// app.create_window(config, |w: &mut WindowSetup<Game>| {
///     w.on.frame += |s, ctx| s.pos.x += 60.0 * ctx.delta();
///     Game { pos: Point::ZERO }
/// })?;
/// ```
pub struct WindowSetup<'a, S = (), A = ()> {
	/// What the window shows (see [`WindowContext::scene`]).
	pub scene: &'a mut Scene,
	/// The window's backbuffer (see [`WindowContext::canvas`]), e.g. to set
	/// its background or view.
	pub canvas: &'a mut Canvas,
	/// The window's events.
	pub on: &'a mut WindowEvents<S, A>,
	pub(crate) app: AppContext<'a, A>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
}

impl<'a, S, A> WindowSetup<'a, S, A> {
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
	pub fn app(&self) -> &AppContext<'a, A> {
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

/// Everything a window's listeners can reach during a callback, besides
/// the window's state (which they get separately, as `&mut S`).
///
/// The scene, canvas, input and events are fields, so they can be used
/// together: `for p in &ctx.input.… { ctx.scene.add(…) }`.
pub struct WindowContext<'a, S = (), A = ()> {
	/// What the window shows. After the `frame` listeners, the window renders
	/// it into [`canvas`](Self::canvas) (if it changed) and shows that.
	pub scene: &'a mut Scene,
	/// This window's backbuffer, the same size as the window in physical
	/// pixels. A `frame` listener that renders into it or runs effects on
	/// it replaces the scene's render for that frame.
	pub canvas: &'a mut Canvas,
	/// This window's input, collected since the last frame.
	pub input: &'a Input,
	/// This window's events, to add or remove listeners.
	pub on: &'a mut WindowEvents<S, A>,
	pub(crate) app: AppContext<'a, A>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
	/// The size this callback's window was set up for (see [`window_size`](Self::window_size)).
	pub(crate) window_size: Dimensions<u32>,
	pub(crate) delta: f64,
	pub(crate) flags: &'a mut CallbackFlags,
}

impl<'a, S, A> WindowContext<'a, S, A> {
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
	pub fn app(&self) -> &AppContext<'a, A> {
		&self.app
	}

	/// Shorthand for `ctx.app().create_window(..)`.
	pub fn create_window<T: 'static>(
		&self,
		config: WindowConfig,
		init: impl FnOnce(&mut WindowSetup<'_, T, A>) -> T + MaybeSend + 'static,
	) -> Result<WindowId>
	where
		A: AppData,
	{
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

/// The native window, for libraries that take a raw window handle.
impl<S, A> wgpu::rwh::HasWindowHandle for WindowContext<'_, S, A> {
	fn window_handle(&self) -> Result<wgpu::rwh::WindowHandle<'_>, wgpu::rwh::HandleError> {
		self.window.window_handle()
	}
}

/// The display connection, for libraries that take a raw display handle.
impl<S, A> wgpu::rwh::HasDisplayHandle for WindowContext<'_, S, A> {
	fn display_handle(&self) -> Result<wgpu::rwh::DisplayHandle<'_>, wgpu::rwh::HandleError> {
		self.window.display_handle()
	}
}

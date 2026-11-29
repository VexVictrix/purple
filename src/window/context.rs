use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use std::ops::{Index, IndexMut};

use super::on::WindowEvents;
use super::state::WindowState;
use super::{Input, Redraw, Var, Vars, WindowConfig};
use crate::Result;
use crate::canvas::Canvas;
use crate::gpu::Gpu;
use crate::prim::Dimensions;

/// Identifies a window for as long as the app runs. Ids are never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub(crate) u64);

/// App-wide state that outlives callbacks. [`AppContext`] is a shared view
/// of it handed to each callback; the queues use interior mutability, so
/// callbacks only need `&AppContext`. That keeps `ctx.app()` and
/// `ctx.window()` from borrowing the whole context: their arguments can read
/// `ctx.vars` (e.g. `ctx.window().send(Score(ctx[hits]))`). No `RefCell`
/// borrow is held while user code runs.
pub(crate) struct AppState {
	pub(crate) gpu: Gpu,
	next_id: Cell<u64>,
	/// Windows that are open (including ones opened during this callback).
	pub(crate) live: RefCell<HashSet<WindowId>>,
	/// Opened during the current callback; the runner takes them over after it.
	pub(crate) opened: RefCell<Vec<WindowState>>,
	/// Applied by the runner after the current callback, in order.
	pub(crate) commands: RefCell<Vec<Command>>,
}

impl AppState {
	pub(crate) fn new(gpu: Gpu) -> Self {
		Self {
			gpu,
			next_id: Cell::new(0),
			live: RefCell::default(),
			opened: RefCell::default(),
			commands: RefCell::default(),
		}
	}
}

pub(crate) enum Command {
	Close(WindowId),
	Exit,
	Set(WindowId, Setting),
	Send(WindowId, Envelope),
}

/// A message on its way to a window. `deliver` knows the message's type,
/// so the window can fire the matching event.
pub(crate) struct Envelope {
	pub(crate) payload: Payload,
	pub(crate) deliver: fn(&mut WindowState, &AppContext, Payload) -> bool,
}

/// A message's value, type-erased. `Send` where windows have their own
/// threads, since messages cross them there.
#[cfg(threaded)]
pub(crate) type Payload = Box<dyn std::any::Any + Send>;
#[cfg(not(threaded))]
pub(crate) type Payload = Box<dyn std::any::Any>;

/// A change to an open window, made after the current callback.
pub(crate) enum Setting {
	Title(String),
	Size(u32, u32),
	MinSize(Option<Dimensions<u32>>),
	Fullscreen(bool),
	Decorations(bool),
	Resizable(bool),
	Vsync(bool),
	Redraw(Redraw),
}

/// App-wide access during a callback: the GPU, opening and changing
/// windows, quitting. No window is special; each one is opened through this.
#[derive(Clone, Copy)]
pub struct AppContext<'a> {
	pub(crate) event_loop: &'a ActiveEventLoop,
	pub(crate) state: &'a AppState,
}

impl AppContext<'_> {
	pub fn gpu(&self) -> &Gpu {
		&self.state.gpu
	}

	/// Open a window now and run `init` to set it up. The window, its
	/// surface and canvas exist when `init` runs; its first frame comes after
	/// the current callback.
	///
	/// ```ignore
	/// app.create_window(config, |w| {
	///     let hits = w.var(0u32);
	///     w.on.mouse_down += move |ctx, _| ctx[hits] += 1;
	///     w.on.frame += move |ctx| { /* draw into ctx.canvas */ };
	/// })?;
	/// ```
	///
	/// Returns an error if the window can't be opened, or if `init` panics.
	/// `init` must be `Send` where windows run on their own threads (see
	/// [`MaybeSend`]); what it creates, like vars and listeners, needn't be.
	pub fn create_window(
		&self,
		config: WindowConfig,
		init: impl FnOnce(&mut WindowSetup) + MaybeSend + 'static,
	) -> Result<WindowId> {
		// Taken before `init` runs, which may open windows itself. An id of a
		// window that failed to open is simply never used.
		let id = WindowId(self.state.next_id.get());
		self.state.next_id.set(id.0 + 1);
		let mut window = WindowState::open(self.event_loop, &self.state.gpu, id, config)?;
		window.initialize(self, init)?;
		self.state.live.borrow_mut().insert(id);
		self.state.opened.borrow_mut().push(window);
		Ok(id)
	}

	/// Change or close a window. Changes apply after the current callback.
	/// Does nothing for a window that isn't open.
	pub fn window(&self, id: WindowId) -> WindowRef<'_> {
		WindowRef {
			commands: &self.state.commands,
			id,
		}
	}

	/// Whether window `id` is open. A window closed during this callback
	/// still counts as open until the callback returns.
	pub fn is_open(&self, id: WindowId) -> bool {
		self.state.live.borrow().contains(&id)
	}

	/// Close every window and stop the app (after the current callback).
	pub fn exit(&self) {
		self.state.commands.borrow_mut().push(Command::Exit);
	}
}

/// Changes to one window, queued until the current callback returns.
/// Methods chain: `app.window(id).set_title("Paused").set_size(640, 480);`
pub struct WindowRef<'a> {
	commands: &'a RefCell<Vec<Command>>,
	id: WindowId,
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

/// `Send` where windows run on their own threads (native, with the
/// `threads` feature), nothing otherwise (the web, or `threads` off).
/// Bounds a window's initializer: only what the closure captures must be
/// `Send`; anything it creates lives on the window's thread.
#[cfg(threaded)]
pub trait MaybeSend: Send {}
#[cfg(threaded)]
impl<T: Send + ?Sized> MaybeSend for T {}

/// `Send` where windows run on their own threads (native, with the
/// `threads` feature), nothing otherwise (the web, or `threads` off).
/// Bounds a window's initializer: only what the closure captures must be
/// `Send`; anything it creates lives on the window's thread.
#[cfg(not(threaded))]
pub trait MaybeSend {}
#[cfg(not(threaded))]
impl<T: ?Sized> MaybeSend for T {}

/// What a window's initializer gets: create vars, add listeners.
///
/// ```ignore
/// app.create_window(config, |w| {
///     let pos = w.var(Point::ZERO);
///     w.on.frame += move |ctx| { let p = ctx[pos]; /* … */ };
/// })?;
/// ```
pub struct WindowSetup<'a> {
	/// The window's events.
	pub on: &'a mut WindowEvents,
	/// The window's variables (also created with [`var`](Self::var)).
	pub vars: &'a mut Vars,
	pub(crate) app: AppContext<'a>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
	pub(crate) size: Dimensions<u32>,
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
		self.size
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
/// The canvas, input, vars and events are fields, so they can be used
/// together: `for p in &ctx.vars[points] { ctx.canvas.fill(…) }`.
pub struct WindowContext<'a> {
	/// This window's backbuffer, the same size as the window in physical pixels.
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

	/// The window's inner size as the platform reports it right now, in
	/// physical pixels. Usually equal to [`size`](Self::size); after a
	/// resize the canvas catches up before the next frame.
	pub fn window_size(&self) -> Dimensions<u32> {
		let size = self.window.inner_size();
		Dimensions::new(size.width, size.height)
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

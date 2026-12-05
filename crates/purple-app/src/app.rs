//! The app: [`Purple`] runs it, [`AppContext`] is what every callback can reach.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};

use crate::gpu::{Gpu, GpuOptions};
use crate::math::Dimensions;
use crate::runner::Runner;
#[cfg(not(threaded))]
use crate::window::native::NativeWindow;
#[cfg(not(threaded))]
use crate::window::state::WindowState;
use crate::{Error, Redraw, Result, WindowConfig, WindowId, WindowRef, WindowSetup};

/// Entry point for windowed apps.
pub struct Purple;

impl Purple {
	/// Set up the GPU, call `init` to open windows, and run until the last
	/// window closes. The event loop runs on the main thread; with the
	/// `threads` feature (native) each window runs on its own thread.
	///
	/// On native this returns when the app exits. On the web it returns
	/// immediately and the browser drives the app.
	pub fn run(init: impl FnOnce(&AppContext) + 'static) -> Result<()> {
		Self::run_with(GpuOptions::default(), init)
	}

	/// [`Purple::run`] with GPU options, e.g. `GpuOptions::default().force_webgl()`.
	pub fn run_with(options: GpuOptions, init: impl FnOnce(&AppContext) + 'static) -> Result<()> {
		Self::run_with_state_and_options((), options, init)
	}

	/// Run with one app-wide value, available through [`AppContext::state`].
	/// On threaded builds the value is shared across window threads.
	pub fn run_with_state<A: AppData>(state: A, init: impl FnOnce(&AppContext<'_, A>) + 'static) -> Result<()> {
		Self::run_with_state_and_options(state, GpuOptions::default(), init)
	}

	/// [`Purple::run_with_state`] with custom GPU options.
	pub fn run_with_state_and_options<A: AppData>(
		state: A,
		options: GpuOptions,
		init: impl FnOnce(&AppContext<'_, A>) + 'static,
	) -> Result<()> {
		let event_loop = EventLoop::<UserEvent>::with_user_event()
			.build()
			.map_err(|e| Error::EventLoop(e.to_string()))?;
		event_loop.set_control_flow(ControlFlow::Wait);
		#[allow(unused_mut)]
		let mut runner = Runner::new(
			options,
			Arc::new(AppShared::new(state, crate::Messenger::new(event_loop.create_proxy()))),
			Box::new(init),
			event_loop.create_proxy(),
		);
		#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
		{
			event_loop
				.run_app(&mut runner)
				.map_err(|e| Error::EventLoop(e.to_string()))?;
			runner.error.map_or(Ok(()), Err)
		}
		#[cfg(all(target_family = "wasm", target_os = "unknown"))]
		{
			use winit::platform::web::EventLoopExtWebSys;
			event_loop.spawn_app(runner);
			Ok(())
		}
	}
}

/// Wake-ups for the event loop.
pub(crate) enum UserEvent {
	/// The GPU finished initializing (sent on the web; native blocks instead).
	#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), allow(dead_code))]
	GpuReady(Result<Gpu>),
	/// A window thread sent the main thread a message.
	#[cfg_attr(not(threaded), allow(dead_code))]
	Wake,
	/// A [`Messenger`](crate::Messenger) queued messages.
	Outside,
}

/// The app's initializer (`Purple::run`'s argument).
pub(crate) type InitFn<A> = Box<dyn FnOnce(&AppContext<'_, A>)>;

/// App-wide state for one thread: the main thread has one, and (with
/// windows on their own threads) so does each window thread. [`AppContext`]
/// is a shared view of it handed to each callback; the queues use interior
/// mutability, so callbacks only need `&AppContext`. That keeps
/// `ctx.app()` and `ctx.window()` from borrowing the whole context: their
/// arguments can read the context (e.g. `ctx.window().send(Size(ctx.size()))`).
/// No `RefCell` borrow is held while user code runs.
pub(crate) struct AppState<A> {
	pub(crate) gpu: Gpu,
	/// What every thread of the app shares.
	pub(crate) shared: Arc<AppShared<A>>,
	/// Queued during a callback; whoever runs the callback applies (or, on a
	/// window thread, forwards) them afterwards, in order.
	pub(crate) commands: RefCell<Vec<Command>>,
	/// One thread: windows opened during the current callback; the runner
	/// takes them over after it.
	#[cfg(not(threaded))]
	pub(crate) opened: RefCell<Vec<WindowState<A>>>,
	/// Windows on their own threads: how this thread reaches the others.
	#[cfg(threaded)]
	pub(crate) link: crate::runner::threaded::Link<A>,
}

/// App state every thread shares.
pub(crate) struct AppShared<A> {
	value: A,
	next_id: AtomicU64,
	/// Windows that are open (including ones opened during this callback).
	pub(crate) live: Mutex<HashSet<WindowId>>,
	/// Messages from outside the callbacks.
	pub(crate) messenger: crate::Messenger,
}

impl<A> AppShared<A> {
	fn new(value: A, messenger: crate::Messenger) -> Self {
		Self {
			value,
			next_id: AtomicU64::default(),
			live: Mutex::default(),
			messenger,
		}
	}

	/// A new window's id. An id of a window that failed to open is simply
	/// never used.
	pub(crate) fn next_id(&self) -> WindowId {
		WindowId(self.next_id.fetch_add(1, Ordering::Relaxed))
	}

	pub(crate) fn live(&self) -> MutexGuard<'_, HashSet<WindowId>> {
		self.live.lock().unwrap_or_else(|e| e.into_inner())
	}
}

impl<A> AppState<A> {
	#[cfg(not(threaded))]
	pub(crate) fn new(gpu: Gpu, shared: Arc<AppShared<A>>) -> Self {
		Self {
			gpu,
			shared,
			commands: RefCell::default(),
			opened: RefCell::default(),
		}
	}

	#[cfg(threaded)]
	pub(crate) fn new(gpu: Gpu, shared: Arc<AppShared<A>>, link: crate::runner::threaded::Link<A>) -> Self {
		Self {
			gpu,
			shared,
			commands: RefCell::default(),
			link,
		}
	}
}

pub(crate) enum Command {
	Close(WindowId),
	Exit,
	Set(WindowId, Setting),
	Send(WindowId, Payload),
}

/// A message's value, type-erased (the window fires the event for its
/// type). `Send` where windows have their own threads, since messages
/// cross them there.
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
	LayerShell(crate::window::LayerShell),
}

/// App-wide access during a callback: the GPU, opening and changing
/// windows, quitting. No window is special; each one is opened through this.
pub struct AppContext<'a, A = ()> {
	/// `None` on window threads: they ask the event loop's thread instead.
	pub(crate) event_loop: Option<&'a ActiveEventLoop>,
	pub(crate) state: &'a AppState<A>,
}

impl<A> Copy for AppContext<'_, A> {}
impl<A> Clone for AppContext<'_, A> {
	fn clone(&self) -> Self {
		*self
	}
}

impl<A> AppContext<'_, A> {
	/// The value owned by this app. Use interior mutability for fields that
	/// callbacks need to change, such as an atomic or [`Shared`](crate::Shared).
	pub fn state(&self) -> &A {
		&self.state.shared.value
	}

	pub fn gpu(&self) -> &Gpu {
		&self.state.gpu
	}

	/// A handle for sending windows messages from other threads, or from
	/// code that isn't a purple callback (see [`Messenger`](crate::Messenger)).
	pub fn messenger(&self) -> crate::Messenger {
		self.state.shared.messenger.clone()
	}

	/// Open a window now and run `init` to set it up. The window, its
	/// surface and canvas exist when `init` runs; its first frame comes after
	/// the current callback. `init` adds listeners and returns the window's
	/// state, which every listener gets as `&mut S` (see [`WindowSetup`]).
	///
	/// ```ignore
	/// app.create_window(config, |w: &mut WindowSetup<Hits>| {
	///     w.on.mouse_down += |s, ctx, _| s.count += 1;
	///     w.on.frame += |s, ctx| { /* change ctx.scene */ };
	///     Hits { count: 0 }
	/// })?;
	/// ```
	///
	/// Returns an error if the window can't be opened, or if `init` panics.
	/// `init` must be `Send` where windows run on their own threads (see
	/// [`MaybeSend`]); what it creates, like the state and listeners, needn't be.
	pub fn create_window<S: 'static>(
		&self,
		config: WindowConfig,
		init: impl FnOnce(&mut WindowSetup<'_, S, A>) -> S + MaybeSend + 'static,
	) -> Result<WindowId>
	where
		A: AppData,
	{
		self.create_window_inferred(config, crate::state::erase(init))
	}

	/// Open a window defined by the `#[purple_app::window]` macro.
	pub fn create_window_inferred(
		&self,
		config: WindowConfig,
		init: impl FnOnce(crate::state::InferredWindowSetup<'_, A>) -> crate::state::InitializedWindow<A>
		+ MaybeSend
		+ 'static,
	) -> Result<WindowId>
	where
		A: AppData,
	{
		#[cfg(threaded)]
		return crate::runner::threaded::create_window(self, config, Box::new(init));
		#[cfg(not(threaded))]
		{
			let event_loop = self
				.event_loop
				.expect("with one thread, callbacks run on the event loop");
			// Taken before `init` runs, which may open windows itself.
			let id = self.state.shared.next_id();
			let native = NativeWindow::open(event_loop, &self.state.gpu, id, config)?;
			let (width, height) = native.size();
			let canvas = self.state.gpu.create_canvas(width, height)?;
			let mut window = WindowState::new(native, canvas, &self.state.gpu);
			window.initialize(self, init)?;
			self.state.shared.live().insert(id);
			self.state.opened.borrow_mut().push(window);
			Ok(id)
		}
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
		self.state.shared.live().contains(&id)
	}

	/// Close every window and stop the app (after the current callback).
	pub fn exit(&self) {
		self.state.commands.borrow_mut().push(Command::Exit);
	}
}

/// A value that can be owned by an app. On threaded native builds it must
/// be `Send + Sync`; inline and web builds can own thread-local values.
#[cfg(threaded)]
pub trait AppData: Send + Sync + 'static {}
#[cfg(threaded)]
impl<T: Send + Sync + 'static> AppData for T {}

/// A value that can be owned by an app. On threaded native builds it must
/// be `Send + Sync`; inline and web builds can own thread-local values.
#[cfg(not(threaded))]
pub trait AppData: 'static {}
#[cfg(not(threaded))]
impl<T: 'static> AppData for T {}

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

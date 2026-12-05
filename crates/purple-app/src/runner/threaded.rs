//! Windows on their own threads (native, with the `threads` feature).
//!
//! The winit event loop stays on the main thread: it creates each OS window
//! and its surface, forwards the window's input to the window's thread, and
//! routes commands and messages between threads. Each window thread owns its
//! window (canvas with its own render core, input, state, listeners) and
//! runs a loop: receive input, settings and messages, fire listeners, pace
//! frames. Window events stay on the window's thread, so the state and
//! listeners need no locks and no `Send`.
//!
//! Resizing: this thread is the authority on each window's size. It records
//! it on `Resized` and after applying window settings (which it does itself,
//! see [`size::apply_platform`]); the window thread reads only that record,
//! right away on `Resized` and before every frame, so its canvas and surface
//! never follow a size that changed mid-frame. At most one `Resized` and one
//! `Redraw` are queued per window ([`Pending`]). Frames still come from
//! `RedrawRequested` (paced by the compositor), which the main thread forwards.
//!
//! `create_window` stays synchronous. From a window thread it asks the main
//! thread and waits for the answer. On the main thread it waits for the new
//! window's initializer (so a panic in it is an `Err`), and meanwhile keeps
//! serving other windows' requests, e.g. an initializer opening a window
//! itself, so waiting can't deadlock.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crosslog::prelude::error;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::Window;

use crate::app::{AppShared, AppState, Command, Payload, Setting};
use crate::app::{InitFn, UserEvent};
use crate::gpu::{Gpu, GpuOptions};
use crate::input::convert;
use crate::input::types::WindowInput;
use crate::pacing::Instant;
use crate::state::{InferredWindowSetup, InitializedWindow};
use crate::window::native::NativeWindow;
use crate::window::size::{self, WindowSize};
use crate::window::state::WindowState;
use crate::{AppContext, AppData, WindowConfig, WindowId};
use crate::{Error, Result};

/// A window's initializer (made with [`state::erase`](crate::state::erase)),
/// on its way to the window's thread.
pub(crate) type Init<A> = Box<dyn FnOnce(InferredWindowSetup<'_, A>) -> InitializedWindow<A> + Send>;

/// From the main thread to a window thread.
enum ToWindow {
	Input(WindowInput),
	Set(Setting),
	Message(Payload),
	Close,
}

/// From a window thread to the main thread.
enum ToMain<A> {
	/// Open a window (from `create_window` on a window thread).
	Open {
		config: WindowConfig,
		init: Init<A>,
		reply: Sender<Result<WindowId>>,
	},
	/// A new window's initializer finished.
	InitDone { id: WindowId, result: Result<()> },
	/// Commands queued during a window thread's callback.
	Commands(Vec<Command>),
	/// A window thread ended (closed, or panicked).
	Closed(WindowId),
}

/// How any thread reaches the main thread: a channel, plus a wake-up for
/// the event loop.
pub(crate) struct MainLink<A> {
	sender: Sender<ToMain<A>>,
	proxy: EventLoopProxy<UserEvent>,
}

impl<A> Clone for MainLink<A> {
	fn clone(&self) -> Self {
		Self {
			sender: self.sender.clone(),
			proxy: self.proxy.clone(),
		}
	}
}

impl<A> MainLink<A> {
	fn send(&self, message: ToMain<A>) {
		// Both fail only once the app is shutting down.
		let _ = self.sender.send(message);
		let _ = self.proxy.send_event(UserEvent::Wake);
	}
}

/// What an [`AppState`] knows about the other threads.
pub(crate) enum Link<A> {
	Main(MainSide<A>),
	Window(MainLink<A>),
}

/// The main thread's end: where window threads' messages arrive.
pub(crate) struct MainSide<A> {
	/// Cloned into each new window thread.
	link: MainLink<A>,
	inbox: Receiver<ToMain<A>>,
	/// Messages that arrived while waiting for an initializer; handled after
	/// the current callback.
	stash: RefCell<Vec<ToMain<A>>>,
	/// Windows opened during the current callback; the runner takes them over.
	opened: RefCell<Vec<WindowThread>>,
}

/// The main thread's handle on a window running on its own thread. Holds
/// the winit window, so it is destroyed on the main thread, after the
/// window thread has dropped its surface.
struct WindowThread {
	id: WindowId,
	window: Arc<Window>,
	sender: Sender<ToWindow>,
	pending: Arc<Pending>,
	/// Written here, on the event loop's thread; read by the window thread.
	size: Arc<WindowSize>,
	thread: Option<JoinHandle<()>>,
}

/// Whether a `Resized` or `Redraw` is already queued for a window thread.
///
/// The compositor can send size changes much faster than a window thread
/// handles them (each one reconfigures the surface, which waits for the
/// GPU to go idle). Queuing every one let the window fall a second behind
/// the mouse, with `Close` stuck behind the backlog. So the main thread
/// queues at most one of each, and the window thread, when it takes it,
/// clears the flag and reads the window's live size. The resize still
/// happens right away; it just never applies a size that is already stale.
#[derive(Default)]
struct Pending {
	resize: AtomicBool,
	redraw: AtomicBool,
}

impl Pending {
	/// Main thread: should this input be queued? (`false` if the same kind
	/// is already waiting.)
	fn admit(&self, input: &WindowInput) -> bool {
		let flag = match input {
			WindowInput::Resized(_) => &self.resize,
			WindowInput::Redraw => &self.redraw,
			_ => return true,
		};
		!flag.swap(true, Ordering::AcqRel)
	}

	/// Window thread: taking a queued input clears its flag first, so a
	/// change after this point queues a new message.
	fn take(&self, input: &WindowInput) {
		match input {
			WindowInput::Resized(_) => self.resize.store(false, Ordering::Release),
			WindowInput::Redraw => self.redraw.store(false, Ordering::Release),
			_ => {}
		}
	}
}

impl WindowThread {
	fn send(&self, message: ToWindow) {
		// Fails only if the thread already ended; it reports that itself.
		let _ = self.sender.send(message);
	}

	fn join(&mut self) {
		if let Some(thread) = self.thread.take() {
			let _ = thread.join();
		}
	}
}

/// `create_window`, with windows on their own threads.
pub(crate) fn create_window<A: AppData>(
	app: &AppContext<'_, A>,
	config: WindowConfig,
	init: Init<A>,
) -> Result<WindowId> {
	match &app.state.link {
		Link::Window(main) => {
			let (reply, answer) = mpsc::channel();
			main.send(ToMain::Open { config, init, reply });
			answer
				.recv()
				.unwrap_or_else(|_| Err(Error::Window("the app is shutting down".into())))
		}
		Link::Main(main) => {
			let event_loop = app.event_loop.expect("the main thread runs the event loop");
			let state = app.state;
			let id = state.shared.next_id();
			let native = NativeWindow::open(event_loop, &state.gpu, id, config)?;
			let window = native.window.clone();
			let size = native.size.clone();
			let (sender, inbox) = mpsc::channel();
			let (gpu, shared, link) = (state.gpu.clone(), state.shared.clone(), main.link.clone());
			let pending = Arc::new(Pending::default());
			let thread_pending = pending.clone();
			let thread = thread::Builder::new()
				.name(format!("purple window {}", id.0))
				.spawn(move || run_window(native, init, gpu, shared, link, inbox, thread_pending))
				.map_err(|e| Error::Window(format!("could not start a window thread: {e}")))?;
			let mut handle = WindowThread {
				id,
				window,
				sender,
				pending,
				size,
				thread: Some(thread),
			};
			match wait_for_init(app, main, id) {
				Ok(()) => {
					state.shared.live().insert(id);
					main.opened.borrow_mut().push(handle);
					Ok(id)
				}
				Err(e) => {
					handle.join();
					Err(e)
				}
			}
		}
	}
}

/// Wait for window `id`'s initializer, serving other windows' requests
/// meanwhile (e.g. that initializer opening a window).
fn wait_for_init<A: AppData>(app: &AppContext<'_, A>, main: &MainSide<A>, id: WindowId) -> Result<()> {
	loop {
		// A nested wait may have stashed ours.
		let stashed = {
			let mut stash = main.stash.borrow_mut();
			let found = stash
				.iter()
				.position(|m| matches!(m, ToMain::InitDone { id: done, .. } if *done == id));
			found.map(|at| stash.remove(at))
		};
		if let Some(ToMain::InitDone { result, .. }) = stashed {
			return result;
		}
		// The main side holds a sender itself, so this never disconnects.
		let message = main.inbox.recv().expect("the main thread keeps its inbox open");
		match message {
			ToMain::InitDone { id: done, result } if done == id => return result,
			ToMain::Open { config, init, reply } => {
				let _ = reply.send(create_window(app, config, init));
			}
			other => main.stash.borrow_mut().push(other),
		}
	}
}

/// Tells the main thread a window thread ended, even if it panicked.
struct ClosedGuard<A> {
	main: MainLink<A>,
	id: WindowId,
}

impl<A> Drop for ClosedGuard<A> {
	fn drop(&mut self) {
		self.main.send(ToMain::Closed(self.id));
	}
}

/// A window thread: finish opening the window, run its initializer, then
/// handle its input and messages until it closes.
fn run_window<A: AppData>(
	native: NativeWindow,
	init: Init<A>,
	gpu: Gpu,
	shared: Arc<AppShared<A>>,
	main: MainLink<A>,
	inbox: Receiver<ToWindow>,
	pending: Arc<Pending>,
) {
	let id = native.id();
	let _closed = ClosedGuard { main: main.clone(), id };
	let state = AppState::new(gpu.clone(), shared, Link::Window(main.clone()));
	let app = AppContext {
		event_loop: None,
		state: &state,
	};

	// This window's own renderer, so window threads don't take turns on one.
	let core = gpu.create_render_core();
	let (width, height) = native.size();
	let canvas = match core.create_canvas(width, height) {
		Ok(canvas) => canvas,
		Err(result) => {
			main.send(ToMain::InitDone {
				id,
				result: Err(result),
			});
			return;
		}
	};
	let mut window = WindowState::new(native, canvas, &gpu);
	let result = window.initialize(&app, init);
	let ok = result.is_ok();
	main.send(ToMain::InitDone { id, result });
	if !ok {
		return;
	}
	flush(&state, &main);

	loop {
		let message = match window.next_scheduled() {
			Some(at) => match inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
				Ok(message) => message,
				Err(RecvTimeoutError::Timeout) => {
					window.poll_scheduled(Instant::now());
					continue;
				}
				Err(RecvTimeoutError::Disconnected) => break,
			},
			None => match inbox.recv() {
				Ok(message) => message,
				Err(_) => break,
			},
		};
		let close = match message {
			ToWindow::Input(input) => {
				pending.take(&input);
				window.event(&app, input)
			}
			ToWindow::Set(setting) => {
				window.apply(&gpu, setting);
				false
			}
			ToWindow::Message(payload) => window.deliver(&app, payload),
			ToWindow::Close => true,
		};
		flush(&state, &main);
		if close {
			break;
		}
	}
	// The surface goes before the main thread hears the window closed (and
	// drops the winit window).
	drop(window);
}

/// Forward commands queued during a window thread's callback.
fn flush<A>(state: &AppState<A>, main: &MainLink<A>) {
	let commands = state.commands.take();
	if !commands.is_empty() {
		main.send(ToMain::Commands(commands));
	}
}

/// The event loop's handler, with windows on their own threads.
pub(crate) struct Runner<A> {
	shared: Arc<AppShared<A>>,
	gpu_options: Option<GpuOptions>,
	init: Option<InitFn<A>>,
	proxy: EventLoopProxy<UserEvent>,
	/// `None` until the GPU is ready.
	state: Option<AppState<A>>,
	windows: HashMap<WindowId, WindowThread>,
	by_winit: HashMap<winit::window::WindowId, WindowId>,
	/// A fatal startup error, returned by `run`.
	pub(crate) error: Option<Error>,
}

impl<A: AppData> Runner<A> {
	pub(crate) fn new(
		options: GpuOptions,
		shared: Arc<AppShared<A>>,
		init: InitFn<A>,
		proxy: EventLoopProxy<UserEvent>,
	) -> Self {
		Self {
			shared,
			gpu_options: Some(options),
			init: Some(init),
			proxy,
			state: None,
			windows: HashMap::new(),
			by_winit: HashMap::new(),
			error: None,
		}
	}

	fn main_side(&self) -> Option<&MainSide<A>> {
		match &self.state.as_ref()?.link {
			Link::Main(main) => Some(main),
			Link::Window(_) => None,
		}
	}

	fn gpu_ready(&mut self, event_loop: &ActiveEventLoop, gpu: Result<Gpu>) {
		let gpu = match gpu {
			Ok(gpu) => gpu,
			Err(e) => {
				error!("purple: {e}");
				self.error = Some(e);
				event_loop.exit();
				return;
			}
		};
		let (sender, inbox) = mpsc::channel();
		let main = MainSide {
			link: MainLink {
				sender,
				proxy: self.proxy.clone(),
			},
			inbox,
			stash: RefCell::default(),
			opened: RefCell::default(),
		};
		let state = self
			.state
			.insert(AppState::new(gpu, self.shared.clone(), Link::Main(main)));
		if let Some(init) = self.init.take() {
			init(&AppContext {
				event_loop: Some(event_loop),
				state,
			});
		}
		self.after_callback(event_loop);
	}

	/// Take over windows opened during the callback, apply queued commands and
	/// stashed messages, and exit when no window is left.
	fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
		loop {
			let (Some(state), Some(main)) = (self.state.as_ref(), self.main_side()) else {
				return;
			};
			let opened = main.opened.take();
			let commands = state.commands.take();
			let stashed = main.stash.take();
			if opened.is_empty() && commands.is_empty() && stashed.is_empty() {
				break;
			}
			for window in opened {
				self.by_winit.insert(window.window.id(), window.id);
				self.windows.insert(window.id, window);
			}
			self.apply(commands);
			for message in stashed {
				self.handle(event_loop, message);
			}
		}
		if self.windows.is_empty() {
			event_loop.exit();
		}
	}

	/// Handle messages window threads sent.
	fn drain(&mut self, event_loop: &ActiveEventLoop) {
		while let Some(message) = self.main_side().and_then(|main| main.inbox.try_recv().ok()) {
			self.handle(event_loop, message);
		}
	}

	fn handle(&mut self, event_loop: &ActiveEventLoop, message: ToMain<A>) {
		match message {
			ToMain::Open { config, init, reply } => {
				let Some(state) = self.state.as_ref() else { return };
				let app = AppContext {
					event_loop: Some(event_loop),
					state,
				};
				let _ = reply.send(create_window(&app, config, init));
			}
			// Only expected while waiting for that initializer.
			ToMain::InitDone { .. } => {}
			ToMain::Commands(commands) => self.apply(commands),
			ToMain::Closed(id) => self.remove(id),
		}
	}

	fn apply(&mut self, commands: Vec<Command>) {
		for command in commands {
			match command {
				Command::Close(id) => self.send(id, ToWindow::Close),
				Command::Exit => {
					for window in self.windows.values() {
						window.send(ToWindow::Close);
					}
				}
				Command::Set(id, setting) => {
					if let Some(window) = self.windows.get(&id)
						&& let Some(setting) = size::apply_platform(&window.window, &window.size, setting)
					{
						window.send(ToWindow::Set(setting));
					}
				}
				Command::Send(id, payload) => self.send(id, ToWindow::Message(payload)),
			}
		}
	}

	fn send(&self, id: WindowId, message: ToWindow) {
		if let Some(window) = self.windows.get(&id) {
			window.send(message);
		}
	}

	/// Forget a window whose thread ended, and destroy its winit window.
	fn remove(&mut self, id: WindowId) {
		if let Some(mut window) = self.windows.remove(&id) {
			self.by_winit.remove(&window.window.id());
			// It has already dropped its state; this only waits for it to return.
			window.join();
		}
		if let Some(state) = self.state.as_ref() {
			state.shared.live().remove(&id);
		}
	}

	/// Stop every window thread and wait for them, answering requests they
	/// might be waiting on so none is stuck.
	fn shutdown(&mut self) {
		for window in self.windows.values() {
			window.send(ToWindow::Close);
		}
		let windows: Vec<_> = self.windows.drain().map(|(_, window)| window).collect();
		for mut window in windows {
			while window.thread.as_ref().is_some_and(|t| !t.is_finished()) {
				match self.main_side().map(|main| main.inbox.try_recv()) {
					Some(Ok(ToMain::Open { reply, .. })) => {
						let _ = reply.send(Err(Error::Window("the app is shutting down".into())));
					}
					Some(Ok(_)) => {}
					Some(Err(TryRecvError::Empty)) | Some(Err(TryRecvError::Disconnected)) | None => {
						thread::sleep(Duration::from_millis(1));
					}
				}
			}
			window.join();
		}
		self.by_winit.clear();
	}
}

impl<A: AppData> ApplicationHandler<UserEvent> for Runner<A> {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if let Some(options) = self.gpu_options.take() {
			self.gpu_ready(event_loop, pollster::block_on(Gpu::new_with(options)));
		}
	}

	fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
		match event {
			UserEvent::GpuReady(gpu) => self.gpu_ready(event_loop, gpu),
			UserEvent::Wake => {
				self.drain(event_loop);
				self.after_callback(event_loop);
			}
			UserEvent::Outside => {
				for (id, payload) in self.shared.messenger.take() {
					self.send(id, ToWindow::Message(payload));
				}
			}
		}
	}

	fn window_event(&mut self, _event_loop: &ActiveEventLoop, id: winit::window::WindowId, event: WindowEvent) {
		let Some(id) = self.by_winit.get(&id) else { return };
		let Some(input) = convert::window_input(event) else {
			return;
		};
		let Some(window) = self.windows.get(id) else { return };
		if let WindowInput::Resized(size) = &input {
			window.size.record(PhysicalSize::new(size.width, size.height));
		}
		if window.pending.admit(&input) {
			window.send(ToWindow::Input(input));
		}
	}

	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		self.shutdown();
	}
}

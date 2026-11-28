use std::collections::HashMap;
use std::sync::Arc;

use crosslog::prelude::error;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use super::AppContext;
#[cfg(threaded)]
use super::context::PendingWindow;
use super::entry::{WinEvent, WindowEntry};
use super::present::Presenter;
#[cfg(threaded)]
use super::worker::{WorkerHandle, WorkerMsg};
use crate::gpu::{Gpu, GpuOptions};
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
	/// With the `threads` feature (default, native only) every window runs
	/// its handler on its own thread, so handlers must be `Send`. Without
	/// it, and always on the web, everything runs on the main thread.
	///
	/// On native this returns when the app exits. On the web it returns
	/// immediately and the browser drives the app.
	pub fn run(init: impl FnOnce(&mut AppContext) + 'static) -> Result<()> {
		Self::run_with(GpuOptions::default(), init)
	}

	/// [`Purple::run`] with GPU options, e.g. `GpuOptions::default().force_webgl()`.
	pub fn run_with(options: GpuOptions, init: impl FnOnce(&mut AppContext) + 'static) -> Result<()> {
		let event_loop = EventLoop::<UserEvent>::with_user_event()
			.build()
			.map_err(|e| Error::EventLoop(e.to_string()))?;
		event_loop.set_control_flow(ControlFlow::Wait);
		let runner = Runner {
			gpu_options: Some(options),
			init: Some(Box::new(init)),
			app: None,
			windows: HashMap::new(),
			presenters: HashMap::new(),
			proxy: event_loop.create_proxy(),
			started: false,
			error: None,
			main_core: None,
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

	/// Whether windows run on their own threads in this build.
	pub const fn threaded() -> bool {
		cfg!(threaded)
	}
}

pub(crate) enum UserEvent {
	/// The GPU finished initializing (web only; native blocks instead).
	#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
	GpuReady(Result<Gpu>),
	/// A window thread asked for new windows.
	#[cfg(threaded)]
	CreateWindows(Vec<PendingWindow>),
	/// A window thread asked the app to exit.
	#[cfg(threaded)]
	Exit,
	/// A window thread ended (closed, or its handler panicked).
	#[cfg(threaded)]
	WindowClosed(WindowId),
	/// Sent to ourselves from `about_to_wait`: arrives once winit has
	/// redrawn window decorations for this round's resizes.
	#[cfg(threaded)]
	ReleaseResizes,
}

/// What the main thread keeps per window.
#[cfg(threaded)]
type Slot = WorkerHandle;
#[cfg(not(threaded))]
type Slot = WindowEntry;

type InitFn = Box<dyn FnOnce(&mut AppContext)>;

struct Runner {
	gpu_options: Option<GpuOptions>,
	init: Option<InitFn>,
	/// `None` until the GPU is ready.
	app: Option<AppContext>,
	windows: HashMap<WindowId, Slot>,
	/// One present pipeline per surface view format.
	presenters: HashMap<wgpu::TextureFormat, Arc<Presenter>>,
	#[cfg_attr(not(any(threaded, target_arch = "wasm32")), allow(dead_code))]
	proxy: EventLoopProxy<UserEvent>,
	started: bool,
	error: Option<Error>,
	/// Keeps the event loop thread's renderer alive. Window canvases are
	/// made here before moving to their own thread's renderer; without
	/// this, each window would build (~10 ms) and drop a renderer here.
	#[cfg_attr(not(threaded), allow(dead_code))]
	main_core: Option<crate::gpu::SharedCore>,
}

impl ApplicationHandler<UserEvent> for Runner {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		if self.started {
			return;
		}
		self.started = true;
		let options = self.gpu_options.take().unwrap_or_default();
		#[cfg(not(target_arch = "wasm32"))]
		self.gpu_ready(event_loop, pollster::block_on(Gpu::new_with(options)));
		#[cfg(target_arch = "wasm32")]
		{
			let _ = event_loop;
			let proxy = self.proxy.clone();
			wasm_bindgen_futures::spawn_local(async move {
				let _ = proxy.send_event(UserEvent::GpuReady(Gpu::new_with(options).await));
			});
		}
	}

	fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
		match event {
			UserEvent::GpuReady(gpu) => self.gpu_ready(event_loop, gpu),
			#[cfg(threaded)]
			UserEvent::CreateWindows(windows) => {
				if let Some(app) = self.app.as_mut() {
					app.pending.extend(windows);
				}
			}
			#[cfg(threaded)]
			UserEvent::Exit => {
				if let Some(app) = self.app.as_mut() {
					app.exit = true;
				}
			}
			#[cfg(threaded)]
			UserEvent::WindowClosed(id) => {
				if let Some(mut worker) = self.windows.remove(&id) {
					worker.join();
				}
			}
			#[cfg(threaded)]
			UserEvent::ReleaseResizes => {
				for worker in self.windows.values_mut() {
					worker.release_resize();
				}
			}
		}
		self.after_callback(event_loop);
	}

	fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
		#[cfg(threaded)]
		{
			let _ = event_loop;
			let Some(worker) = self.windows.get_mut(&id) else {
				return;
			};
			if matches!(event, WindowEvent::RedrawRequested) {
				worker.send(WorkerMsg::Redraw);
			} else if let WindowEvent::Resized(size) = event {
				worker.resize(size.width.max(1), size.height.max(1));
			} else if let Some(event) = WinEvent::from_winit(&event) {
				worker.send(WorkerMsg::Event(event));
			}
		}
		#[cfg(not(threaded))]
		{
			let (Some(app), Some(entry)) = (self.app.as_mut(), self.windows.get_mut(&id)) else {
				return;
			};
			let out = if matches!(event, WindowEvent::RedrawRequested) {
				let out = entry.frame(app);
				if entry.continuous {
					entry.window.request_redraw();
				}
				out
			} else if let Some(event) = WinEvent::from_winit(&event) {
				// After a resize winit sends RedrawRequested itself, once it
				// has redrawn the window decorations to match.
				let out = entry.handle(app, event);
				if out.redraw && !entry.continuous {
					entry.window.request_redraw();
				}
				out
			} else {
				return;
			};
			if out.close {
				self.windows.remove(&id);
			}
			self.after_callback(event_loop);
		}
	}

	/// winit redraws window decorations right after this; the event sent
	/// here arrives on the next wakeup, so it lets resized frames through.
	#[cfg(threaded)]
	fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
		if self.windows.values().any(|w| w.resize_pending()) {
			let _ = self.proxy.send_event(UserEvent::ReleaseResizes);
		}
	}

	fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
		self.close_all();
	}
}

impl Runner {
	fn gpu_ready(&mut self, event_loop: &ActiveEventLoop, gpu: Result<Gpu>) {
		let gpu = match gpu {
			Ok(gpu) => gpu,
			Err(e) => return self.fail(event_loop, e),
		};
		self.main_core = Some(gpu.thread_core());
		let mut app = AppContext::new(gpu);
		if let Some(init) = self.init.take() {
			init(&mut app);
		}
		self.app = Some(app);
		self.after_callback(event_loop);
	}

	/// Open requested windows, and exit when asked to or when none is left.
	fn after_callback(&mut self, event_loop: &ActiveEventLoop) {
		let Some(app) = self.app.as_mut() else { return };
		let gpu = app.gpu().clone();
		let pending = std::mem::take(&mut app.pending);
		let exit = std::mem::take(&mut app.exit);
		for request in pending {
			let presenters = &mut self.presenters;
			let mut presenter_for = |format| {
				presenters
					.entry(format)
					.or_insert_with(|| Arc::new(Presenter::new(gpu.device(), format)))
					.clone()
			};
			// A window that can't open is reported, not fatal; the app still
			// exits below if it leaves no window open.
			let entry = match WindowEntry::open(event_loop, &gpu, &mut presenter_for, request) {
				Ok(entry) => entry,
				Err(e) => {
					error!("purple: {e}");
					self.error.get_or_insert(e);
					continue;
				}
			};
			let id = entry.window.id();
			#[cfg(threaded)]
			let entry = match WorkerHandle::spawn(entry, gpu.clone(), self.proxy.clone()) {
				Ok(worker) => worker,
				Err(e) => return self.fail(event_loop, e),
			};
			self.windows.insert(id, entry);
		}
		if exit {
			self.close_all();
		}
		if self.windows.is_empty() {
			event_loop.exit();
		}
	}

	/// Close every window (stopping and joining window threads).
	fn close_all(&mut self) {
		#[cfg(threaded)]
		for (_, worker) in self.windows.drain() {
			worker.shutdown();
		}
		self.windows.clear();
	}

	fn fail(&mut self, event_loop: &ActiveEventLoop, e: Error) {
		error!("purple: {e}");
		self.error.get_or_insert(e);
		self.close_all();
		event_loop.exit();
	}
}

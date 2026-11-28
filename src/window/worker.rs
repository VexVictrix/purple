//! Thread-per-window mode (native, `threads` feature).
//!
//! The winit event loop stays on the main thread: it opens windows and
//! forwards their events. Each window then runs on its own thread: apply
//! events, call the handler, flush, present. Waiting for vsync blocks only
//! that window's thread, so windows on displays with different refresh
//! rates each run at their own pace.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use winit::event_loop::EventLoopProxy;
use winit::window::{Window, WindowId};

use super::AppContext;
use super::app::UserEvent;
use super::entry::{WinEvent, WindowEntry};
use crate::gpu::Gpu;
use crate::{Error, Result};

pub(crate) enum WorkerMsg {
	Event(WinEvent),
	Redraw,
	Shutdown,
}

/// The main thread's handle on a window running on its own thread.
pub(crate) struct WorkerHandle {
	sender: Sender<WorkerMsg>,
	thread: Option<JoinHandle<()>>,
	/// Keeps the winit window alive until the main thread drops it (some
	/// platforms need windows destroyed on the event loop thread).
	_window: Arc<Window>,
}

impl WorkerHandle {
	pub(crate) fn spawn(entry: WindowEntry, gpu: Gpu, proxy: EventLoopProxy<UserEvent>) -> Result<Self> {
		let window = entry.window.clone();
		let (sender, receiver) = mpsc::channel();
		let name = format!("purple window {:?}", window.id());
		let thread = thread::Builder::new()
			.name(name)
			.spawn(move || run(entry, gpu, receiver, proxy))
			.map_err(|e| Error::Window(format!("could not start window thread: {e}")))?;
		Ok(Self {
			sender,
			thread: Some(thread),
			_window: window,
		})
	}

	pub(crate) fn send(&self, msg: WorkerMsg) {
		// Fails only if the thread already ended; it reports that itself.
		let _ = self.sender.send(msg);
	}

	/// Ask the thread to stop and wait for it (at most about one frame).
	pub(crate) fn shutdown(mut self) {
		self.send(WorkerMsg::Shutdown);
		self.join();
	}

	pub(crate) fn join(&mut self) {
		if let Some(thread) = self.thread.take() {
			let _ = thread.join();
		}
	}
}

/// Tells the main thread the window is gone, even if the handler panicked.
struct ClosedGuard {
	proxy: EventLoopProxy<UserEvent>,
	id: WindowId,
}

impl Drop for ClosedGuard {
	fn drop(&mut self) {
		let _ = self.proxy.send_event(UserEvent::WindowClosed(self.id));
	}
}

fn run(entry: WindowEntry, gpu: Gpu, receiver: Receiver<WorkerMsg>, proxy: EventLoopProxy<UserEvent>) {
	let _guard = ClosedGuard {
		proxy: proxy.clone(),
		id: entry.window.id(),
	};
	// Declared after the guard so the window state (surface included) is
	// dropped before the main thread hears the window closed.
	let mut entry = entry;
	let mut app = AppContext::new(gpu);
	let mut redraw = true;

	'run: loop {
		// Continuous windows (or a pending redraw) just collect what has
		// arrived; otherwise sleep until something happens.
		let mut messages = Vec::new();
		if !(entry.continuous || redraw) {
			match receiver.recv() {
				Ok(msg) => messages.push(msg),
				Err(_) => break,
			}
		}
		loop {
			match receiver.try_recv() {
				Ok(msg) => messages.push(msg),
				Err(TryRecvError::Empty) => break,
				Err(TryRecvError::Disconnected) => break 'run,
			}
		}

		for msg in messages {
			match msg {
				WorkerMsg::Event(event) => {
					let out = entry.handle(&mut app, event);
					redraw |= out.redraw;
					if out.close {
						forward(&mut app, &proxy);
						break 'run;
					}
				}
				WorkerMsg::Redraw => redraw = true,
				WorkerMsg::Shutdown => break 'run,
			}
		}

		if entry.continuous || redraw {
			redraw = false;
			let out = entry.frame(&mut app);
			forward(&mut app, &proxy);
			if out.close {
				break;
			}
			if !out.presented {
				// Occluded or minimized: don't spin.
				thread::sleep(Duration::from_millis(8));
			}
		} else {
			forward(&mut app, &proxy);
		}
	}
}

/// Hand window requests and exit made during callbacks to the main thread.
fn forward(app: &mut AppContext, proxy: &EventLoopProxy<UserEvent>) {
	if !app.pending.is_empty() {
		let _ = proxy.send_event(UserEvent::CreateWindows(std::mem::take(&mut app.pending)));
	}
	if std::mem::take(&mut app.exit) {
		let _ = proxy.send_event(UserEvent::Exit);
	}
}

//! Thread-per-window mode (native, `threads` feature).
//!
//! The winit event loop stays on the main thread: it opens windows and
//! forwards their events. Each window then runs on its own thread: apply
//! events, call the handler, flush, present. Waiting for vsync blocks only
//! that window's thread, so windows on displays with different refresh
//! rates each run at their own pace.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use winit::event_loop::EventLoopProxy;
use winit::window::{Window, WindowId};

use super::AppContext;
use super::app::UserEvent;
use super::entry::{PresentGate, WinEvent, WindowEntry, pack_size};
use crate::gpu::Gpu;
use crate::{Error, Result};

pub(crate) enum WorkerMsg {
	Event(WinEvent),
	/// A resize, numbered so its first frame can wait for the main thread's
	/// go-ahead (see [`PresentGate`]).
	Resize(u32, u32, u64),
	Redraw,
	Shutdown,
}

/// The main thread's handle on a window running on its own thread.
pub(crate) struct WorkerHandle {
	sender: Sender<WorkerMsg>,
	thread: Option<JoinHandle<()>>,
	gate: Arc<PresentGate>,
	resize_seq: u64,
	/// A resize was forwarded whose frame still waits for the go-ahead.
	gate_pending: bool,
	latest_size: Arc<AtomicU64>,
	/// Keeps the winit window alive until the main thread drops it (some
	/// platforms need windows destroyed on the event loop thread).
	_window: Arc<Window>,
}

impl WorkerHandle {
	pub(crate) fn spawn(mut entry: WindowEntry, gpu: Gpu, proxy: EventLoopProxy<UserEvent>) -> Result<Self> {
		let window = entry.window.clone();
		let size = entry.surface_size();
		let latest_size = Arc::new(AtomicU64::new(pack_size(size.0, size.1)));
		entry.latest_size = Some(latest_size.clone());
		let gate = Arc::new(PresentGate::default());
		entry.present_gate = Some(gate.clone());
		let (sender, receiver) = mpsc::channel();
		let name = format!("purple window {:?}", window.id());
		let thread = thread::Builder::new()
			.name(name)
			.spawn(move || run(entry, gpu, receiver, proxy))
			.map_err(|e| Error::Window(format!("could not start window thread: {e}")))?;
		Ok(Self {
			sender,
			thread: Some(thread),
			gate,
			resize_seq: 0,
			gate_pending: false,
			latest_size,
			_window: window,
		})
	}

	pub(crate) fn send(&self, msg: WorkerMsg) {
		// Fails only if the thread already ended; it reports that itself.
		let _ = self.sender.send(msg);
	}

	/// Forward a resize without waiting: the window thread reconfigures and
	/// draws right away, but holds the frame back until [`Self::release_resize`]
	/// (see [`PresentGate`]).
	pub(crate) fn resize(&mut self, width: u32, height: u32) {
		self.resize_seq += 1;
		let seq = self.resize_seq;
		// Published before sending, so a frame already in flight on the
		// window thread sees it is stale.
		self.latest_size.store(pack_size(width, height), Ordering::Release);
		self.send(WorkerMsg::Resize(width, height, seq));
		self.gate_pending = true;
	}

	pub(crate) fn resize_pending(&self) -> bool {
		self.gate_pending
	}

	/// Let frames for every resize forwarded so far reach the screen, and
	/// wait (briefly) for one to be presented (see [`PresentGate`]).
	pub(crate) fn release_resize(&mut self) {
		if std::mem::take(&mut self.gate_pending) {
			self.gate.release_and_wait(self.resize_seq);
		}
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
	entry.use_thread_renderer();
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

		// Only the newest resize matters: each one reconfigures the surface,
		// which waits for the whole GPU to go idle.
		let last_resize = messages.iter().rposition(|m| matches!(m, WorkerMsg::Resize(..)));
		for (i, msg) in messages.into_iter().enumerate() {
			match msg {
				WorkerMsg::Resize(width, height, seq) => {
					if Some(i) != last_resize {
						continue;
					}
					entry.gate_seq = seq;
					let out = entry.handle(&mut app, WinEvent::Resized(width, height));
					redraw |= out.redraw;
					if out.close {
						forward(&mut app, &proxy);
						break 'run;
					}
				}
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
			if !out.presented && !out.stale {
				// Occluded or minimized: don't spin.
				thread::sleep(Duration::from_millis(8));
			}
		} else {
			// e.g. a resize to the same size: no frame, but don't keep the
			// main thread waiting for one.
			entry.finish_gate();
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

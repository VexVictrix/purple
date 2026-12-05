//! [`Messenger`]: send windows messages from any thread.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, Mutex};

use winit::event_loop::EventLoopProxy;

use crate::WindowId;
use crate::app::UserEvent;

/// A message from outside the app's callbacks, waiting for the event loop.
pub(crate) type Outside = (WindowId, Box<dyn Any + Send>);

/// Sends messages to windows from any thread, or from code that isn't a
/// purple callback (a network task, a file watcher, a D-Bus client...).
///
/// Get one with [`AppContext::messenger`](crate::AppContext::messenger) and
/// move it wherever it's needed: it's cheap to clone, and `Send + Sync`. A
/// message arrives like one sent with `app.window(id).send(..)`: the window's
/// [`message::<T>()`](crate::WindowEvents::message) listeners get it, on the
/// window's own thread, and it wakes the window up, so a window that draws
/// on demand still reacts right away.
///
/// ```ignore
/// let messenger = app.messenger();
/// std::thread::spawn(move || loop {
///     let line = read_sensor();
///     if !messenger.send(window, Reading(line)) {
///         break; // the app has exited
///     }
/// });
/// ```
#[derive(Clone)]
pub struct Messenger {
	inner: Arc<Inner>,
}

struct Inner {
	queue: Mutex<Vec<Outside>>,
	proxy: Mutex<EventLoopProxy<UserEvent>>,
}

impl Messenger {
	pub(crate) fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
		Self {
			inner: Arc::new(Inner {
				queue: Mutex::default(),
				proxy: Mutex::new(proxy),
			}),
		}
	}

	/// Send `message` to `window`. Dropped if the window has closed or
	/// nothing listens for `T`. Returns `false` once the app has exited, so
	/// a background thread knows it can stop.
	pub fn send<T: Send + 'static>(&self, window: WindowId, message: T) -> bool {
		self.inner
			.queue
			.lock()
			.unwrap_or_else(|e| e.into_inner())
			.push((window, Box::new(message)));
		let proxy = self.inner.proxy.lock().unwrap_or_else(|e| e.into_inner());
		proxy.send_event(UserEvent::Outside).is_ok()
	}

	/// The messages sent since the last call, oldest first.
	pub(crate) fn take(&self) -> Vec<Outside> {
		std::mem::take(&mut *self.inner.queue.lock().unwrap_or_else(|e| e.into_inner()))
	}
}

impl fmt::Debug for Messenger {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Messenger").finish_non_exhaustive()
	}
}

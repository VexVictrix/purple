//! Event listener lists: `event += closure`.
//!
//! An [`Event`] holds boxed closures of one signature. `+=` adds a listener
//! for good, [`add`](Event) returns a [`Subscription`] that removes it when
//! dropped, and a listener can remove itself by returning [`Listen::Stop`].
//!
//! Each signature gets its `+=` and `add` from `listener_signature!`, so
//! closure parameter types are inferred: `on.key_down += |s, ctx, key| …`.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a listener wants after it ran. Listeners usually return nothing
/// (`()`), which means [`Listen::Keep`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listen {
	/// Keep listening.
	Keep,
	/// Remove this listener after this call.
	Stop,
}

/// A listener's return value: `()` (keep listening) or a [`Listen`].
pub trait IntoListen {
	fn into_listen(self) -> Listen;
}

impl IntoListen for () {
	fn into_listen(self) -> Listen {
		Listen::Keep
	}
}

impl IntoListen for Listen {
	fn into_listen(self) -> Listen {
		self
	}
}

/// Keeps a listener added with `add` registered. Dropping it, or calling
/// [`cancel`](Self::cancel), removes the listener; it isn't called again.
#[must_use = "dropping a Subscription removes its listener right away; use `+=` to keep a listener for good"]
pub struct Subscription {
	cancelled: Arc<AtomicBool>,
}

impl Subscription {
	/// Remove the listener now.
	pub fn cancel(self) {}

	/// Whether the listener is still registered: not cancelled, and it
	/// hasn't removed itself by returning [`Listen::Stop`].
	pub fn is_active(&self) -> bool {
		!self.cancelled.load(Ordering::Relaxed)
	}
}

impl Drop for Subscription {
	fn drop(&mut self) {
		self.cancelled.store(true, Ordering::Relaxed);
	}
}

impl fmt::Debug for Subscription {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Subscription")
			.field("active", &self.is_active())
			.finish()
	}
}

struct Entry<F: ?Sized> {
	call: Box<F>,
	/// Set when the listener's `Subscription` is dropped (or when it
	/// stops itself, so `Subscription::is_active` reports it). `None` for
	/// listeners added with `+=`.
	cancelled: Option<Arc<AtomicBool>>,
}

impl<F: ?Sized> Entry<F> {
	fn is_cancelled(&self) -> bool {
		self.cancelled.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
	}
}

/// A list of listeners of one signature `F` (a `dyn FnMut(..) -> Listen`).
///
/// Add with `+=` or [`add`](Event); listeners run in the order they were
/// added. Listeners added while the event is firing run from the next time
/// it fires.
pub struct Event<F: ?Sized> {
	listeners: Vec<Entry<F>>,
}

impl<F: ?Sized> Default for Event<F> {
	fn default() -> Self {
		Self { listeners: Vec::new() }
	}
}

impl<F: ?Sized> fmt::Debug for Event<F> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Event").field("listeners", &self.len()).finish()
	}
}

impl<F: ?Sized> Event<F> {
	/// Listeners registered (not counting cancelled ones). While the event
	/// is firing, its listeners are taken out, so from inside one of them
	/// this only counts listeners added during this round.
	pub fn len(&self) -> usize {
		self.listeners.iter().filter(|e| !e.is_cancelled()).count()
	}

	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	/// Remove every listener. Their `Subscription`s become inactive.
	pub fn clear(&mut self) {
		for entry in self.listeners.drain(..) {
			if let Some(cancelled) = entry.cancelled {
				cancelled.store(true, Ordering::Relaxed);
			}
		}
	}

	pub(crate) fn push(&mut self, call: Box<F>) {
		self.listeners.push(Entry { call, cancelled: None });
	}

	pub(crate) fn push_subscribed(&mut self, call: Box<F>) -> Subscription {
		let cancelled = Arc::new(AtomicBool::new(false));
		self.listeners.push(Entry {
			call,
			cancelled: Some(cancelled.clone()),
		});
		Subscription { cancelled }
	}

	/// Take the listeners out to fire them. The event is left empty, so
	/// listeners can add to it meanwhile; [`restore`](Self::restore) puts
	/// them back, followed by any added.
	pub(crate) fn take(&mut self) -> Firing<F> {
		Firing {
			listeners: std::mem::take(&mut self.listeners),
		}
	}

	/// Add `other`'s listeners after these.
	pub(crate) fn append(&mut self, mut other: Event<F>) {
		self.listeners.append(&mut other.listeners);
	}

	/// Put fired listeners back, before any added while firing.
	pub(crate) fn restore(&mut self, firing: Firing<F>) {
		let added = std::mem::replace(&mut self.listeners, firing.listeners);
		self.listeners.extend(added);
	}
}

/// Listeners taken out of an [`Event`] while it fires.
pub(crate) struct Firing<F: ?Sized> {
	listeners: Vec<Entry<F>>,
}

impl<F: ?Sized> Firing<F> {
	/// Call each listener with `call`, in order, dropping those that
	/// return [`Listen::Stop`] or whose `Subscription` is gone (also when
	/// it was dropped by an earlier listener in this round).
	pub(crate) fn fire(&mut self, mut call: impl FnMut(&mut F) -> Listen) {
		self.listeners.retain_mut(|entry| {
			if entry.is_cancelled() {
				return false;
			}
			let keep = call(&mut entry.call) == Listen::Keep;
			if !keep && let Some(cancelled) = &entry.cancelled {
				cancelled.store(true, Ordering::Relaxed);
			}
			keep && !entry.is_cancelled()
		});
	}
}

/// Define a listener signature, generic over one type (the window's
/// state): a `dyn FnMut` type alias, plus `+=` and `add` for `Event`s of
/// it, wrapping closures that return `()` or `Listen`.
///
/// ```ignore
/// listener_signature!(pub type KeyFn<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, key: &KeyEvent));
/// ```
macro_rules! listener_signature {
	($(#[$meta:meta])* $vis:vis type $alias:ident<$($g:ident $(= $default:ty)?),+> = fn($($arg:ident: $ty:ty),* $(,)?);) => {
		$(#[$meta])*
		$vis type $alias<$($g $(= $default)?),+> = dyn FnMut($($ty),*) -> $crate::Listen;

		impl<$($g),+, G, R> ::std::ops::AddAssign<G> for $crate::Event<$alias<$($g),+>>
		where
			G: FnMut($($ty),*) -> R + 'static,
			R: $crate::IntoListen,
		{
			/// Add a listener for good.
			fn add_assign(&mut self, mut listener: G) {
				self.push(Box::new(move |$($arg),*| listener($($arg),*).into_listen()));
			}
		}

		impl<$($g),+> $crate::Event<$alias<$($g),+>> {
			/// Add a listener that stays registered while the returned
			/// [`Subscription`]($crate::Subscription) is kept.
			pub fn add<G, R>(&mut self, mut listener: G) -> $crate::Subscription
			where
				G: FnMut($($ty),*) -> R + 'static,
				R: $crate::IntoListen,
			{
				self.push_subscribed(Box::new(move |$($arg),*| listener($($arg),*).into_listen()))
			}
		}
	};
}
pub(crate) use listener_signature;

#[cfg(test)]
mod tests {
	use std::cell::RefCell;
	use std::rc::Rc;

	use super::*;
	use crate::{Event, Listen};

	/// A stand-in for a window context: a log, and the event itself so
	/// listeners can add listeners while it fires.
	struct Ctx<'a> {
		log: &'a mut Vec<String>,
		event: &'a mut Event<TestFn<u32>>,
	}

	// The number first: a context first would overlap the window's own
	// `ContextListener<S>` signature.
	listener_signature!(
		type TestFn<N> = fn(n: N, ctx: &mut Ctx<'_>);
	);

	/// Fire the way the window does: take the listeners out, call them
	/// with a context that can reach the event, put them back.
	fn fire(event: &mut Event<TestFn<u32>>, log: &mut Vec<String>, n: u32) {
		let mut firing = event.take();
		firing.fire(|listener| listener(n, &mut Ctx { log, event }));
		event.restore(firing);
	}

	#[test]
	fn listeners_run_in_order_with_inferred_arguments() {
		let mut event = Event::<TestFn<u32>>::default();
		event += |n, ctx| ctx.log.push(format!("a{n}"));
		event += |n, ctx| ctx.log.push(format!("b{n}"));
		let mut log = Vec::new();
		fire(&mut event, &mut log, 1);
		fire(&mut event, &mut log, 2);
		assert_eq!(log, ["a1", "b1", "a2", "b2"]);
	}

	#[test]
	fn stop_removes_the_listener_after_its_call() {
		let mut event = Event::<TestFn<u32>>::default();
		event += |_, ctx| {
			ctx.log.push("once".into());
			Listen::Stop
		};
		event += |_, ctx| ctx.log.push("always".into());
		let mut log = Vec::new();
		fire(&mut event, &mut log, 0);
		fire(&mut event, &mut log, 0);
		assert_eq!(log, ["once", "always", "always"]);
		assert_eq!(event.len(), 1);
	}

	#[test]
	fn subscriptions_remove_on_drop_or_cancel() {
		let mut event = Event::<TestFn<u32>>::default();
		let kept = event.add(|_, ctx| ctx.log.push("kept".into()));
		let dropped = event.add(|_, ctx| ctx.log.push("dropped".into()));
		let cancelled = event.add(|_, ctx| ctx.log.push("cancelled".into()));
		drop(dropped);
		cancelled.cancel();
		let mut log = Vec::new();
		fire(&mut event, &mut log, 0);
		assert_eq!(log, ["kept"]);
		assert!(kept.is_active());
		assert_eq!(event.len(), 1);
	}

	#[test]
	fn a_subscription_reports_when_its_listener_stopped_itself() {
		let mut event = Event::<TestFn<u32>>::default();
		let sub = event.add(|_, _| Listen::Stop);
		fire(&mut event, &mut Vec::new(), 0);
		assert!(!sub.is_active());
		assert!(event.is_empty());
	}

	#[test]
	fn listeners_added_while_firing_run_from_the_next_time() {
		let mut event = Event::<TestFn<u32>>::default();
		event += |n, ctx| {
			ctx.log.push(format!("outer{n}"));
			if n == 1 {
				*ctx.event += |n, ctx| ctx.log.push(format!("inner{n}"));
			}
		};
		let mut log = Vec::new();
		fire(&mut event, &mut log, 1);
		fire(&mut event, &mut log, 2);
		assert_eq!(log, ["outer1", "outer2", "inner2"]);
	}

	#[test]
	fn a_listener_cancelled_by_an_earlier_one_is_skipped() {
		let mut event = Event::<TestFn<u32>>::default();
		let later: Rc<RefCell<Option<Subscription>>> = Rc::default();
		let handle = later.clone();
		event += move |_, ctx| {
			ctx.log.push("first".into());
			handle.borrow_mut().take(); // drops the second listener's Subscription
		};
		*later.borrow_mut() = Some(event.add(|_, ctx| ctx.log.push("second".into())));
		let mut log = Vec::new();
		fire(&mut event, &mut log, 0);
		assert_eq!(log, ["first"]);
		assert_eq!(event.len(), 1);
	}

	#[test]
	fn clear_removes_everything_and_deactivates_subscriptions() {
		let mut event = Event::<TestFn<u32>>::default();
		event += |_, _| {};
		let sub = event.add(|_, _| {});
		event.clear();
		assert!(event.is_empty());
		assert!(!sub.is_active());
	}
}

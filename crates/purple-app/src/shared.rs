//! `Shared<T>`: data several windows read and write.

use std::fmt;
use std::sync::{Arc, Mutex};

/// A value several windows (and threads) share: a cheap-to-clone handle to
/// one `T` behind a lock. Put it in the value owned by
/// [`crate::Purple::run_with_state`] or clone it into individual listeners.
///
/// ```ignore
/// Purple::run_with_state(Shared::new(0u32), |app| {
///     app.create_window(config, |w| {
///         w.on.mouse_down += |_, ctx, _| ctx.app().state().with(|score| *score += 1);
///     }).unwrap();
/// })?;
/// ```
///
/// Access is scoped ([`with`](Self::with)), so the lock is never held across
/// frames or forgotten. Don't call `with` on the same `Shared` from inside its
/// own `with` (that deadlocks or panics), and lock several `Shared`s in the
/// same order everywhere when windows run on their own threads.
///
/// For notifications rather than shared data, send a message instead
/// (`app.window(id).send(..)`).
pub struct Shared<T> {
	inner: Arc<Mutex<T>>,
}

impl<T> Shared<T> {
	pub fn new(value: T) -> Self {
		Self {
			inner: Arc::new(Mutex::new(value)),
		}
	}

	/// Run `f` with the value, locked for just that long.
	pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
		// A panic inside `with` leaves the value as `f` left it; there is
		// no half-written state for purple to protect, so poisoning is ignored.
		let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
		f(&mut guard)
	}

	/// A copy of the value.
	pub fn get(&self) -> T
	where
		T: Clone,
	{
		self.with(|v| v.clone())
	}

	/// Replace the value.
	pub fn set(&self, value: T) {
		self.with(|v| *v = value);
	}

	/// Replace the value, returning the old one.
	pub fn replace(&self, value: T) -> T {
		self.with(|v| std::mem::replace(v, value))
	}

	/// Whether `self` and `other` are handles to the same value.
	pub fn ptr_eq(&self, other: &Self) -> bool {
		Arc::ptr_eq(&self.inner, &other.inner)
	}
}

// By hand: cloning the handle doesn't need `T: Clone`.
impl<T> Clone for Shared<T> {
	fn clone(&self) -> Self {
		Self {
			inner: self.inner.clone(),
		}
	}
}

impl<T: Default> Default for Shared<T> {
	fn default() -> Self {
		Self::new(T::default())
	}
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		self.with(|v| f.debug_tuple("Shared").field(v).finish())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn clones_share_one_value() {
		let a = Shared::new(1);
		let b = a.clone();
		b.with(|v| *v += 1);
		assert_eq!(a.get(), 2);
		assert!(a.ptr_eq(&b));
		assert_eq!(a.replace(5), 2);
		a.set(7);
		assert_eq!(b.get(), 7);
	}

	#[test]
	fn the_handle_clones_without_t_clone() {
		struct NotClone(u8);
		let a = Shared::new(NotClone(3));
		let b = a.clone();
		assert_eq!(b.with(|v| v.0), 3);
	}

	#[test]
	fn works_across_threads() {
		let counter = Shared::new(0u32);
		let handles: Vec<_> = (0..4)
			.map(|_| {
				let counter = counter.clone();
				std::thread::spawn(move || {
					for _ in 0..1000 {
						counter.with(|c| *c += 1);
					}
				})
			})
			.collect();
		for h in handles {
			h.join().unwrap();
		}
		assert_eq!(counter.get(), 4000);
	}
}

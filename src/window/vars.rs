//! Window variables: values a window owns, shared by its listeners through
//! small `Copy` handles instead of a struct, `Rc` or `RefCell`.
//!
//! ```ignore
//! let hits = w.var(0u32);
//! w.on.mouse_down += move |ctx, _| ctx[hits] += 1;
//! ```

// TEMPORARY: windows (plan step 5d) are the first user. Remove then.
#![cfg_attr(not(test), allow(dead_code))]

use std::any::{Any, type_name};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};

/// A handle to a value stored in a window's [`Vars`]. Always `Copy`, for
/// any `T`, so any number of closures can capture it.
pub struct Var<T> {
	owner: u64,
	index: usize,
	// `fn() -> T`: a handle owns no `T`, so it is `Send`, `Sync` and
	// `Copy` whatever `T` is.
	_type: PhantomData<fn() -> T>,
}

// Implemented by hand: deriving would require `T: Clone` / `T: Copy`.
impl<T> Clone for Var<T> {
	fn clone(&self) -> Self {
		*self
	}
}

impl<T> Copy for Var<T> {}

impl<T> PartialEq for Var<T> {
	fn eq(&self, other: &Self) -> bool {
		self.owner == other.owner && self.index == other.index
	}
}

impl<T> Eq for Var<T> {}

impl<T> Hash for Var<T> {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.owner.hash(state);
		self.index.hash(state);
	}
}

impl<T> fmt::Debug for Var<T> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "Var<{}>#{}", type_name::<T>(), self.index)
	}
}

/// The values a window owns (see [`Var`]). They live as long as the window
/// and are dropped with it, in the order they were created.
///
/// Read and write them with `vars[var]`, or [`get`](Self::get) /
/// [`get_mut`](Self::get_mut), which return `None` instead of panicking for
/// another window's `Var`. Values only need to be `'static` (own their
/// data): not `Copy`, `Clone` or `Send`.
pub struct Vars {
	owner: u64,
	values: Vec<Box<dyn Any>>,
}

impl fmt::Debug for Vars {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Vars").field("len", &self.values.len()).finish()
	}
}

impl Vars {
	/// Storage for the window with id `owner`; `Var`s from other storages
	/// are rejected.
	pub(crate) fn new(owner: u64) -> Self {
		Self {
			owner,
			values: Vec::new(),
		}
	}

	/// Store `value` for the rest of the window's life.
	///
	/// Vars aren't removed one by one, so create them up front (or keep a
	/// collection in one var) rather than a new var every frame.
	pub fn insert<T: 'static>(&mut self, value: T) -> Var<T> {
		self.values.push(Box::new(value));
		Var {
			owner: self.owner,
			index: self.values.len() - 1,
			_type: PhantomData,
		}
	}

	/// Number of vars.
	pub fn len(&self) -> usize {
		self.values.len()
	}

	pub fn is_empty(&self) -> bool {
		self.values.is_empty()
	}

	/// The value, or `None` if `var` belongs to another window.
	pub fn get<T: 'static>(&self, var: Var<T>) -> Option<&T> {
		if var.owner != self.owner {
			return None;
		}
		self.values.get(var.index)?.downcast_ref()
	}

	/// The value, or `None` if `var` belongs to another window.
	pub fn get_mut<T: 'static>(&mut self, var: Var<T>) -> Option<&mut T> {
		if var.owner != self.owner {
			return None;
		}
		self.values.get_mut(var.index)?.downcast_mut()
	}

	/// Two different vars mutably at once.
	///
	/// # Panics
	/// If `a` and `b` are the same var, or either belongs to another window.
	pub fn get2_mut<A: 'static, B: 'static>(&mut self, a: Var<A>, b: Var<B>) -> (&mut A, &mut B) {
		self.check(a);
		self.check(b);
		assert!(
			a.index != b.index,
			"Vars::get2_mut: both arguments are the same var ({a:?})"
		);
		let (first, second, swapped) = if a.index < b.index {
			(a.index, b.index, false)
		} else {
			(b.index, a.index, true)
		};
		let (low, high) = self.values.split_at_mut(second);
		let (low, high) = (&mut *low[first], &mut *high[0]);
		let (a_value, b_value) = if swapped { (high, low) } else { (low, high) };
		(
			a_value.downcast_mut().expect("a Var's type matches its value"),
			b_value.downcast_mut().expect("a Var's type matches its value"),
		)
	}

	fn check<T>(&self, var: Var<T>) {
		assert!(
			var.owner == self.owner,
			"{var:?} belongs to another window: each window's vars can only be used with that window's context"
		);
	}
}

impl<T: 'static> Index<Var<T>> for Vars {
	type Output = T;

	/// # Panics
	/// If `var` belongs to another window.
	fn index(&self, var: Var<T>) -> &T {
		self.check(var);
		self.values[var.index]
			.downcast_ref()
			.expect("a Var's type matches its value")
	}
}

impl<T: 'static> IndexMut<Var<T>> for Vars {
	/// # Panics
	/// If `var` belongs to another window.
	fn index_mut(&mut self, var: Var<T>) -> &mut T {
		self.check(var);
		self.values[var.index]
			.downcast_mut()
			.expect("a Var's type matches its value")
	}
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;
	use std::rc::Rc;

	use super::*;

	#[test]
	fn read_and_write_through_index() {
		let mut vars = Vars::new(1);
		let hits = vars.insert(0u32);
		vars[hits] += 2;
		assert_eq!(vars[hits], 2);
		assert_eq!(vars.get(hits), Some(&2));
	}

	#[test]
	fn values_need_not_be_copy_or_clone_but_handles_are_copy() {
		struct NotClone(Vec<String>);
		let mut vars = Vars::new(1);
		let names = vars.insert(NotClone(Vec::new()));
		let copy = names; // `Var` is Copy even though `NotClone` isn't
		vars[names].0.push("a".into());
		vars[copy].0.push("b".into());
		assert_eq!(vars[names].0, ["a", "b"]);
		let taken = std::mem::take(&mut vars[names].0);
		assert_eq!(taken.len(), 2);
	}

	#[test]
	fn two_vars_mutably_at_once() {
		let mut vars = Vars::new(1);
		let a = vars.insert(1);
		let b = vars.insert(String::from("x"));
		let (x, s) = vars.get2_mut(a, b);
		*x += 1;
		s.push('y');
		// Arguments in either order.
		let (s, x) = vars.get2_mut(b, a);
		s.push('z');
		*x += 1;
		assert_eq!((vars[a], vars[b].as_str()), (3, "xyz"));
	}

	#[test]
	#[should_panic(expected = "same var")]
	fn the_same_var_twice_panics() {
		let mut vars = Vars::new(1);
		let a = vars.insert(1);
		let _ = vars.get2_mut(a, a);
	}

	#[test]
	fn another_windows_var_is_none_from_get() {
		let mut first = Vars::new(1);
		let mut second = Vars::new(2);
		let var = first.insert(5);
		second.insert(9);
		assert_eq!(second.get(var), None);
		assert_eq!(second.get_mut(var), None);
	}

	#[test]
	#[should_panic(expected = "belongs to another window")]
	fn another_windows_var_panics_when_indexed() {
		let mut first = Vars::new(1);
		let mut second = Vars::new(2);
		let var = first.insert(5);
		second.insert(9);
		let _ = second[var];
	}

	#[test]
	fn values_drop_with_the_storage_in_creation_order() {
		struct Noisy(&'static str, Rc<RefCell<Vec<&'static str>>>);
		impl Drop for Noisy {
			fn drop(&mut self) {
				self.1.borrow_mut().push(self.0);
			}
		}
		let log = Rc::new(RefCell::new(Vec::new()));
		let mut vars = Vars::new(1);
		vars.insert(Noisy("first", log.clone()));
		vars.insert(Noisy("second", log.clone()));
		assert!(log.borrow().is_empty());
		drop(vars);
		assert_eq!(*log.borrow(), ["first", "second"]);
	}

	#[test]
	fn handles_are_send_and_sync_whatever_the_value() {
		fn send_sync<T: Send + Sync>() {}
		send_sync::<Var<Rc<()>>>();
	}
}

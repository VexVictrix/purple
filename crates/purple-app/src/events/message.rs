//! Messages between windows: `w.on.message::<T>() += |s, ctx, msg| …`.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::ops::{AddAssign, Deref, DerefMut};

use crate::{Event, IntoListen, Listen, Subscription, WindowContext};

/// `|s, ctx, message| …`, for messages of type `T` to a window whose state is an `S`.
pub type MessageListener<S, T, A = ()> = dyn FnMut(&mut S, &mut WindowContext<'_, S, A>, &T) -> Listen;

/// The event for messages of type `T` (see [`WindowEvents::message`](crate::WindowEvents::message)). Works
/// like any [`Event`]: `+=`, [`add`](Self::add), and the `Event` methods
/// through `Deref`. (A separate type, so `T` can be any type, including ones
/// another event already passes, like `KeyEvent`.)
pub struct MessageEvent<S, T, A = ()>(pub(crate) Event<MessageListener<S, T, A>>);

impl<S, T, A> fmt::Debug for MessageEvent<S, T, A> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_tuple("MessageEvent").field(&self.0).finish()
	}
}

impl<S, T, A> Deref for MessageEvent<S, T, A> {
	type Target = Event<MessageListener<S, T, A>>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl<S, T, A> DerefMut for MessageEvent<S, T, A> {
	fn deref_mut(&mut self) -> &mut Self::Target {
		&mut self.0
	}
}

impl<S, T, A, G, R> AddAssign<G> for MessageEvent<S, T, A>
where
	G: FnMut(&mut S, &mut WindowContext<'_, S, A>, &T) -> R + 'static,
	R: IntoListen,
{
	/// Add a listener for good.
	fn add_assign(&mut self, mut listener: G) {
		self.0
			.push(Box::new(move |s, ctx, message| listener(s, ctx, message).into_listen()));
	}
}

impl<S, T, A> MessageEvent<S, T, A> {
	/// Add a listener that stays registered while the returned
	/// [`Subscription`] is kept.
	pub fn add<G, R>(&mut self, mut listener: G) -> Subscription
	where
		G: FnMut(&mut S, &mut WindowContext<'_, S, A>, &T) -> R + 'static,
		R: IntoListen,
	{
		self.0
			.push_subscribed(Box::new(move |s, ctx, message| listener(s, ctx, message).into_listen()))
	}
}

/// A [`MessageEvent`] of some message type, for a window whose state is an `S`.
pub(crate) trait ErasedMessage<S, A> {
	fn as_any_mut(&mut self) -> &mut dyn Any;
	fn into_any(self: Box<Self>) -> Box<dyn Any>;
	/// Call every listener with `message` (of this event's type).
	fn fire(&mut self, state: &mut S, ctx: &mut WindowContext<'_, S, A>, message: &dyn Any);
	/// Add the listeners of `other` (the same type) after these.
	fn append(&mut self, other: Box<dyn ErasedMessage<S, A>>);
	fn listeners(&self) -> usize;
}

impl<S: 'static, T: 'static, A: 'static> ErasedMessage<S, A> for MessageEvent<S, T, A> {
	fn as_any_mut(&mut self) -> &mut dyn Any {
		self
	}

	fn into_any(self: Box<Self>) -> Box<dyn Any> {
		self
	}

	fn fire(&mut self, state: &mut S, ctx: &mut WindowContext<'_, S, A>, message: &dyn Any) {
		let message = message.downcast_ref::<T>().expect("delivered by its type's id");
		let mut firing = self.0.take();
		firing.fire(|listener| listener(state, ctx, message));
		self.0.restore(firing);
	}

	fn append(&mut self, other: Box<dyn ErasedMessage<S, A>>) {
		let other = other.into_any().downcast::<Self>().expect("the same message type");
		self.0.append(other.0);
	}

	fn listeners(&self) -> usize {
		self.0.len()
	}
}

/// `MessageEvent<S, T, A>`s, keyed by `T`.
pub(crate) struct MessageEvents<S, A>(pub(crate) HashMap<TypeId, Box<dyn ErasedMessage<S, A>>>);

impl<S, A> Default for MessageEvents<S, A> {
	fn default() -> Self {
		Self(HashMap::new())
	}
}

impl<S, A> fmt::Debug for MessageEvents<S, A> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("MessageEvents").field("types", &self.0.len()).finish()
	}
}

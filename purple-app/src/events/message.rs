//! Messages between windows: `w.on.message::<T>() += |ctx, msg| …`.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::ops::{AddAssign, Deref, DerefMut};

use crate::{Event, IntoListen, Listen, Subscription, WindowContext};

/// `|ctx, message| …`, for messages of type `T`.
pub type MessageListener<T> = dyn FnMut(&mut WindowContext<'_>, &T) -> Listen;

/// The event for messages of type `T` (see [`WindowEvents::message`](crate::WindowEvents::message)). Works
/// like any [`Event`]: `+=`, [`add`](Self::add), and the `Event` methods
/// through `Deref`. (A separate type, so `T` can be any type, including ones
/// another event already passes, like `KeyEvent`.)
#[derive(Debug)]
pub struct MessageEvent<T: 'static>(pub(crate) Event<MessageListener<T>>);

impl<T: 'static> Deref for MessageEvent<T> {
	type Target = Event<MessageListener<T>>;

	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

impl<T: 'static> DerefMut for MessageEvent<T> {
	fn deref_mut(&mut self) -> &mut Self::Target {
		&mut self.0
	}
}

impl<T: 'static, G, R> AddAssign<G> for MessageEvent<T>
where
	G: FnMut(&mut WindowContext<'_>, &T) -> R + 'static,
	R: IntoListen,
{
	/// Add a listener for good.
	fn add_assign(&mut self, mut listener: G) {
		self.0
			.push(Box::new(move |ctx, message| listener(ctx, message).into_listen()));
	}
}

impl<T: 'static> MessageEvent<T> {
	/// Add a listener that stays registered while the returned
	/// [`Subscription`] is kept.
	pub fn add<G, R>(&mut self, mut listener: G) -> Subscription
	where
		G: FnMut(&mut WindowContext<'_>, &T) -> R + 'static,
		R: IntoListen,
	{
		self.0
			.push_subscribed(Box::new(move |ctx, message| listener(ctx, message).into_listen()))
	}
}

/// `Event<MessageListener<T>>`s, keyed by `T`.
#[derive(Default)]
pub(crate) struct MessageEvents(pub(crate) HashMap<TypeId, Box<dyn Any>>);

impl fmt::Debug for MessageEvents {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("MessageEvents").field("types", &self.0.len()).finish()
	}
}

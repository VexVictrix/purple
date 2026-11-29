//! A window's events: `w.on.frame += |ctx| …`, `ctx.on.key_down += |ctx, key| …`.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::ops::{AddAssign, Deref, DerefMut};

use super::event::{KeyEvent, MouseButton, ScrollDelta};
use super::listeners::listener_signature;
use super::{Event, IntoListen, Listen, Subscription, WindowContext};
use crate::prim::Point;

listener_signature!(
	/// A listener that only gets the context: `|ctx| …`.
	pub type ContextListener = fn(ctx: &mut WindowContext<'_>);
);
listener_signature!(
	/// `|ctx, key| …`
	pub type KeyListener = fn(ctx: &mut WindowContext<'_>, key: &KeyEvent);
);
listener_signature!(
	/// `|ctx, text| …`
	pub type TextListener = fn(ctx: &mut WindowContext<'_>, text: &str);
);
listener_signature!(
	/// `|ctx, button| …`
	pub type ButtonListener = fn(ctx: &mut WindowContext<'_>, button: MouseButton);
);
listener_signature!(
	/// `|ctx, position| …`
	pub type PointListener = fn(ctx: &mut WindowContext<'_>, position: Point);
);
listener_signature!(
	/// `|ctx, delta| …`
	pub type ScrollListener = fn(ctx: &mut WindowContext<'_>, delta: ScrollDelta);
);
listener_signature!(
	/// `|ctx, on| …`
	pub type FlagListener = fn(ctx: &mut WindowContext<'_>, on: bool);
);

/// A window's events. Add listeners with `+=` (for good) or `add` (while
/// the returned [`Subscription`](super::Subscription) is kept); see
/// [`Event`]. Input state can also be polled any time through `ctx.input`.
///
/// Listeners run on the window's own thread, after `ctx.input` has been
/// updated for the event.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct WindowEvents {
	/// Draw a frame into `ctx.canvas`. Purple shows it afterwards. How often
	/// depends on the window's [`Redraw`](super::Redraw) mode.
	pub frame: Event<ContextListener>,
	/// The window (and its canvas, now cleared) changed size.
	pub resized: Event<ContextListener>,
	/// The user asked to close the window. It closes after the listeners
	/// unless one calls [`ctx.keep_open()`](WindowContext::keep_open).
	pub close_requested: Event<ContextListener>,
	/// A key went down (`key.repeat` for auto-repeat).
	pub key_down: Event<KeyListener>,
	pub key_up: Event<KeyListener>,
	/// Text typed, after keyboard layout and IME.
	pub text: Event<TextListener>,
	pub mouse_down: Event<ButtonListener>,
	pub mouse_up: Event<ButtonListener>,
	/// The cursor moved over the window (physical pixels).
	pub mouse_moved: Event<PointListener>,
	/// The cursor left the window.
	pub mouse_left: Event<ContextListener>,
	pub scroll: Event<ScrollListener>,
	/// The window gained (`true`) or lost (`false`) keyboard focus.
	pub focus: Event<FlagListener>,
	/// Message events, one per message type (see [`message`](Self::message)).
	messages: MessageEvents,
}

impl WindowEvents {
	/// The event for messages of type `T`, sent to this window with
	/// `app.window(id).send(value)` (or `ctx.window().send(..)` for itself).
	///
	/// ```ignore
	/// struct Score(u32);
	/// *w.on.message::<Score>() += |ctx, score| { /* score: &Score */ };
	/// let sub = w.on.message::<Score>().add(|ctx, score| { … });
	/// ```
	///
	/// (`+=` needs the leading `*` because `message` is a method; `add` doesn't.)
	/// Messages of a type nobody listens to are dropped.
	pub fn message<T: 'static>(&mut self) -> &mut MessageEvent<T> {
		self.messages
			.0
			.entry(TypeId::of::<T>())
			.or_insert_with(|| Box::new(MessageEvent::<T>(Event::default())))
			.downcast_mut()
			.expect("message events are stored under their message type's id")
	}
}

/// `|ctx, message| …`, for messages of type `T`.
pub type MessageListener<T> = dyn FnMut(&mut WindowContext<'_>, &T) -> Listen;

/// The event for messages of type `T` (see [`WindowEvents::message`]). Works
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
struct MessageEvents(HashMap<TypeId, Box<dyn Any>>);

impl fmt::Debug for MessageEvents {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("MessageEvents").field("types", &self.0.len()).finish()
	}
}

//! A window's events: `w.on.frame += |ctx| …`, `ctx.on.key_down += |ctx, key| …`.

use std::any::TypeId;

use crate::WindowContext;
use crate::events::listeners::listener_signature;
use crate::input::types::{KeyEvent, MouseButton, ScrollDelta};
use crate::math::Point;

pub mod listeners;
mod message;

pub use listeners::{Event, IntoListen, Listen, Subscription};
use message::MessageEvents;
pub use message::{MessageEvent, MessageListener};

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
/// the returned [`Subscription`] is kept); see
/// [`Event`]. Input state can also be polled any time through `ctx.input`.
///
/// Listeners run on the window's own thread, after `ctx.input` has been
/// updated for the event.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct WindowEvents {
	/// A frame is due: update `ctx.scene` (or draw into `ctx.canvas`). Purple
	/// renders and shows it afterwards. How often depends on the window's
	/// [`Redraw`](super::Redraw) mode.
	pub frame: Event<ContextListener>,
	/// The window (and its canvas) changed size.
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
	/// let sub = w.on.message::<Score>().add(|ctx, score| { /* … */ });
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

//! A window's events: `w.on.frame += |s, ctx| …`, `ctx.on.key_down += |s, ctx, key| …`.
//!
//! Every listener gets the window's state first (`s: &mut S`, what its
//! initializer returned), then the context.

use std::any::TypeId;
use std::fmt;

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
	/// A listener that gets the state and context: `|s, ctx| …`.
	pub type ContextListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>);
);
listener_signature!(
	/// `|s, ctx, key| …`
	pub type KeyListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, key: &KeyEvent);
);
listener_signature!(
	/// `|s, ctx, text| …`
	pub type TextListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, text: &str);
);
listener_signature!(
	/// `|s, ctx, button| …`
	pub type ButtonListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, button: MouseButton);
);
listener_signature!(
	/// `|s, ctx, position| …`
	pub type PointListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, position: Point);
);
listener_signature!(
	/// `|s, ctx, delta| …`
	pub type ScrollListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, delta: ScrollDelta);
);
listener_signature!(
	/// `|s, ctx, on| …`
	pub type FlagListener<S> = fn(state: &mut S, ctx: &mut WindowContext<'_, S>, on: bool);
);

/// A window's events, for a window whose state is an `S`. Add listeners
/// with `+=` (for good) or `add` (while the returned [`Subscription`] is
/// kept); see [`Event`]. Input state can also be polled any time through
/// `ctx.input`.
///
/// Listeners run on the window's own thread, after `ctx.input` has been
/// updated for the event.
#[non_exhaustive]
pub struct WindowEvents<S = ()> {
	/// A frame is due: update `ctx.scene` (or draw into `ctx.canvas`). Purple
	/// renders and shows it afterwards. How often depends on the window's
	/// [`Redraw`](super::Redraw) mode.
	pub frame: Event<ContextListener<S>>,
	/// The window (and its canvas) changed size.
	pub resized: Event<ContextListener<S>>,
	/// The user asked to close the window. It closes after the listeners
	/// unless one calls [`ctx.keep_open()`](WindowContext::keep_open).
	pub close_requested: Event<ContextListener<S>>,
	/// A key went down (`key.repeat` for auto-repeat).
	pub key_down: Event<KeyListener<S>>,
	pub key_up: Event<KeyListener<S>>,
	/// Text typed, after keyboard layout and IME.
	pub text: Event<TextListener<S>>,
	pub mouse_down: Event<ButtonListener<S>>,
	pub mouse_up: Event<ButtonListener<S>>,
	/// The cursor moved over the window (physical pixels).
	pub mouse_moved: Event<PointListener<S>>,
	/// The cursor left the window.
	pub mouse_left: Event<ContextListener<S>>,
	pub scroll: Event<ScrollListener<S>>,
	/// The window gained (`true`) or lost (`false`) keyboard focus.
	pub focus: Event<FlagListener<S>>,
	/// Message events, one per message type (see [`message`](Self::message)).
	pub(crate) messages: MessageEvents<S>,
}

impl<S> Default for WindowEvents<S> {
	fn default() -> Self {
		Self {
			frame: Event::default(),
			resized: Event::default(),
			close_requested: Event::default(),
			key_down: Event::default(),
			key_up: Event::default(),
			text: Event::default(),
			mouse_down: Event::default(),
			mouse_up: Event::default(),
			mouse_moved: Event::default(),
			mouse_left: Event::default(),
			scroll: Event::default(),
			focus: Event::default(),
			messages: MessageEvents::default(),
		}
	}
}

impl<S> fmt::Debug for WindowEvents<S> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("WindowEvents")
			.field("frame", &self.frame)
			.field("resized", &self.resized)
			.field("close_requested", &self.close_requested)
			.field("key_down", &self.key_down)
			.field("key_up", &self.key_up)
			.field("text", &self.text)
			.field("mouse_down", &self.mouse_down)
			.field("mouse_up", &self.mouse_up)
			.field("mouse_moved", &self.mouse_moved)
			.field("mouse_left", &self.mouse_left)
			.field("scroll", &self.scroll)
			.field("focus", &self.focus)
			.field("messages", &self.messages)
			.finish()
	}
}

impl<S: 'static> WindowEvents<S> {
	/// The event for messages of type `T`, sent to this window with
	/// `app.window(id).send(value)` (or `ctx.window().send(..)` for itself).
	///
	/// ```ignore
	/// struct Score(u32);
	/// *w.on.message::<Score>() += |s, ctx, score| { /* score: &Score */ };
	/// let sub = w.on.message::<Score>().add(|s, ctx, score| { /* … */ });
	/// ```
	///
	/// (`+=` needs the leading `*` because `message` is a method; `add` doesn't.)
	/// Messages of a type nobody listens to are dropped.
	pub fn message<T: 'static>(&mut self) -> &mut MessageEvent<S, T> {
		self.messages
			.0
			.entry(TypeId::of::<T>())
			.or_insert_with(|| Box::new(MessageEvent::<S, T>(Event::default())))
			.as_any_mut()
			.downcast_mut()
			.expect("message events are stored under their message type's id")
	}
}

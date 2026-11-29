//! A window's events: `w.on.frame += |ctx| …`, `ctx.on.key_down += |ctx, key| …`.

use super::event::{KeyEvent, MouseButton, ScrollDelta};
use super::listeners::listener_signature;
use super::{Event, WindowContext};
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
}

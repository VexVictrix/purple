//! purple's own input types. None of them come from winit, so a winit
//! upgrade doesn't change purple's public API. The conversions live in
//! `convert.rs` (and `keys.rs` for the key enums).

pub use crate::input::keys::{Key, NamedKey};
use crate::math::{Dimensions, Point, Vec2};

/// What a key means in the current keyboard layout.
///
/// [`Input`](super::Input) tracks keys by this as well as by their
/// position ([`Key`]): `Character("z")` is the key that types `z`, which
/// is where `Z` is printed on any layout (good for shortcuts like Ctrl+Z),
/// while `Key::KeyZ` is the key in the QWERTY `Z` position (good for game
/// controls). Characters are as typed without modifiers, so Shift+Z is
/// still `Character("z")`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LogicalKey {
	/// A key that types text, e.g. `"z"`, `"é"` or `"1"`, in lowercase.
	Character(String),
	/// A key that doesn't type text: Enter, arrows, Shift, F1, ...
	Named(NamedKey),
	/// A dead key (combines with the next key, like `´` then `e` for `é`),
	/// with the character it would add on its own if known.
	Dead(Option<char>),
	/// The platform couldn't tell what the key means.
	Unidentified,
}

impl LogicalKey {
	/// The key that types `c` (case-insensitive).
	pub fn char(c: char) -> Self {
		Self::Character(c.to_lowercase().collect())
	}

	/// Lowercase characters, so a key reads the same with or without Shift
	/// (or Caps Lock), also on platforms that can't report the key without
	/// modifiers.
	pub(crate) fn normalized(self) -> Self {
		match self {
			Self::Character(s) => Self::Character(s.to_lowercase()),
			other => other,
		}
	}
}

impl From<NamedKey> for LogicalKey {
	fn from(key: NamedKey) -> Self {
		Self::Named(key)
	}
}

/// Modifier keys held down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
	pub shift: bool,
	pub ctrl: bool,
	pub alt: bool,
	/// The Windows key, Command on macOS, Super on Linux.
	pub logo: bool,
}

impl Modifiers {
	/// No modifier held.
	pub fn none(&self) -> bool {
		*self == Self::default()
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
	Left,
	Right,
	Middle,
	Back,
	Forward,
}

/// One key press or release.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct KeyEvent {
	/// The key by position (same on every layout).
	pub key: Key,
	/// What the key means in the current layout, without modifiers where
	/// the platform can say (lowercase characters otherwise).
	pub logical: LogicalKey,
	pub pressed: bool,
	/// An auto-repeat while the key is held.
	pub repeat: bool,
	/// Text the press typed, after layout and IME.
	pub text: Option<String>,
}

/// One scroll, as the device reported it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollDelta {
	/// Mouse wheels: lines (or rows) to scroll.
	Lines(Vec2),
	/// Touchpads and smooth scrolling: physical pixels to scroll.
	Pixels(Vec2),
}

/// Everything a window reacts to, as plain data: converted from winit on
/// the event loop thread, so it can later be sent to a window's own thread.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WindowInput {
	/// New inner size, physical pixels.
	Resized(Dimensions<u32>),
	/// Time to draw a frame.
	Redraw,
	CloseRequested,
	Occluded(bool),
	Focused(bool),
	CursorMoved(Point),
	CursorLeft,
	Mouse {
		button: MouseButton,
		pressed: bool,
	},
	Scroll(ScrollDelta),
	Key(KeyEvent),
	Modifiers(Modifiers),
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Window input is forwarded to window threads later (plan Phase 7).
	#[test]
	fn window_input_is_plain_sendable_data() {
		fn send<T: Send + 'static>() {}
		send::<WindowInput>();
	}
}

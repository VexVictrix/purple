pub(crate) mod convert;
mod keys;
pub mod types;

pub use types::{Key, KeyEvent, LogicalKey, Modifiers, MouseButton, NamedKey, ScrollDelta};

use std::collections::HashMap;

use crate::math::{Point, Vec2};

/// The state of a key or button this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonState {
	/// Held down right now.
	pub down: bool,
	/// Went down since the last frame.
	pub pressed: bool,
	/// Went up since the last frame.
	pub released: bool,
	/// Keys only: pressed or auto-repeated since the last frame (for
	/// text-editing keys like Backspace or arrows). Always `false` for
	/// mouse buttons.
	pub typed: bool,
}

impl ButtonState {
	fn press(&mut self, repeat: bool) {
		// `|=` so a press and release in the same frame both register.
		self.pressed |= !repeat;
		self.down = true;
	}

	fn release(&mut self) {
		self.released = true;
		self.down = false;
	}
}

/// One window's input, collected between frames. Positions are physical pixels.
///
/// Keys can be asked about two ways:
/// - by position, [`key`](Self::key): `Key::KeyW` is the same physical key on
///   every layout (WASD stays WASD on AZERTY), for game controls;
/// - by meaning, [`char`](Self::char) / [`named`](Self::named): `char('z')`
///   is whichever key types `z` in the user's layout, for shortcuts.
#[derive(Debug, Default)]
pub struct Input {
	keys: HashMap<Key, ButtonState>,
	logical: HashMap<LogicalKey, ButtonState>,
	/// The logical key each held physical key pressed, so its release
	/// releases the same one even if the layout or modifiers changed.
	held_logical: HashMap<Key, LogicalKey>,
	buttons: HashMap<MouseButton, ButtonState>,
	modifiers: Modifiers,
	mouse: Option<Point>,
	scroll_lines: Vec2,
	scroll_pixels: Vec2,
	text: String,
	focused: bool,
}

impl Input {
	/// A key by its position on the keyboard, whatever the layout.
	pub fn key(&self, key: Key) -> ButtonState {
		self.keys.get(&key).copied().unwrap_or_default()
	}

	/// The key that types `c` in the current layout (case-insensitive,
	/// unaffected by Shift).
	pub fn char(&self, c: char) -> ButtonState {
		self.logical(&LogicalKey::char(c))
	}

	/// A key that doesn't type text, by meaning: Enter, arrows, Shift, F1, ...
	pub fn named(&self, key: NamedKey) -> ButtonState {
		self.logical(&LogicalKey::Named(key))
	}

	/// A key by its meaning in the current layout.
	pub fn logical(&self, key: &LogicalKey) -> ButtonState {
		let key = key.clone().normalized();
		self.logical.get(&key).copied().unwrap_or_default()
	}

	/// Modifier keys held right now.
	pub fn modifiers(&self) -> Modifiers {
		self.modifiers
	}

	pub fn mouse_button(&self, button: MouseButton) -> ButtonState {
		self.buttons.get(&button).copied().unwrap_or_default()
	}

	/// Cursor position, or `None` while the cursor is outside the window.
	pub fn mouse(&self) -> Option<Point> {
		self.mouse
	}

	/// Scroll since the last frame from mouse wheels, in lines
	/// (y positive = away from the user).
	pub fn scroll_lines(&self) -> Vec2 {
		self.scroll_lines
	}

	/// Scroll since the last frame from touchpads and other smooth-scrolling
	/// devices, in physical pixels (y positive = content moves down).
	pub fn scroll_pixels(&self) -> Vec2 {
		self.scroll_pixels
	}

	/// Text typed since the last frame, after keyboard layout and IME.
	pub fn text(&self) -> &str {
		&self.text
	}

	pub fn focused(&self) -> bool {
		self.focused
	}

	/// Clear the per-frame flags. Called after each frame.
	pub(crate) fn end_frame(&mut self) {
		for state in self.all_states() {
			state.pressed = false;
			state.released = false;
			state.typed = false;
		}
		self.scroll_lines = Vec2::ZERO;
		self.scroll_pixels = Vec2::ZERO;
		self.text.clear();
	}

	fn all_states(&mut self) -> impl Iterator<Item = &mut ButtonState> {
		self.keys
			.values_mut()
			.chain(self.logical.values_mut())
			.chain(self.buttons.values_mut())
	}

	pub(crate) fn keyboard(&mut self, event: KeyEvent) {
		let identified = event.key != Key::Unidentified;
		let logical = if event.pressed {
			let logical = event.logical.normalized();
			if identified {
				self.held_logical.insert(event.key, logical.clone());
			}
			logical
		} else {
			match identified.then(|| self.held_logical.remove(&event.key)).flatten() {
				Some(logical) => logical,
				None => event.logical.normalized(),
			}
		};
		let mut states = vec![self.logical.entry(logical).or_default()];
		if identified {
			states.push(self.keys.entry(event.key).or_default());
		}
		for state in states {
			if event.pressed {
				state.press(event.repeat);
				state.typed = true;
			} else {
				state.release();
			}
		}
		if event.pressed
			&& let Some(text) = event.text
		{
			self.text.push_str(&text);
		}
	}

	pub(crate) fn set_modifiers(&mut self, modifiers: Modifiers) {
		self.modifiers = modifiers;
	}

	pub(crate) fn mouse_input(&mut self, button: MouseButton, pressed: bool) {
		let state = self.buttons.entry(button).or_default();
		if pressed {
			state.press(false);
		} else {
			state.release();
		}
	}

	pub(crate) fn cursor_moved(&mut self, position: Point) {
		self.mouse = Some(position);
	}

	pub(crate) fn cursor_left(&mut self) {
		self.mouse = None;
	}

	pub(crate) fn scroll(&mut self, delta: ScrollDelta) {
		match delta {
			ScrollDelta::Lines(d) => self.scroll_lines += d,
			ScrollDelta::Pixels(d) => self.scroll_pixels += d,
		}
	}

	pub(crate) fn focus(&mut self, focused: bool) {
		self.focused = focused;
		if !focused {
			// Keys released while unfocused never reach us; don't leave them stuck.
			for state in self.all_states() {
				if state.down {
					state.release();
				}
			}
			self.held_logical.clear();
			self.modifiers = Modifiers::default();
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn key(key: Key, logical: LogicalKey, pressed: bool) -> KeyEvent {
		KeyEvent {
			key,
			logical,
			pressed,
			repeat: false,
			text: None,
		}
	}

	fn ch(c: &str) -> LogicalKey {
		LogicalKey::Character(c.into())
	}

	#[test]
	fn press_and_release_in_one_frame_both_register() {
		let mut input = Input::default();
		input.keyboard(key(Key::KeyA, ch("a"), true));
		input.keyboard(key(Key::KeyA, ch("a"), false));
		let state = input.key(Key::KeyA);
		assert!(state.pressed && state.released && !state.down);
		assert_eq!(input.char('a'), state);
		input.end_frame();
		assert_eq!(input.key(Key::KeyA), ButtonState::default());
	}

	#[test]
	fn repeat_is_typed_but_not_pressed() {
		let mut input = Input::default();
		input.keyboard(key(Key::Backspace, NamedKey::Backspace.into(), true));
		input.end_frame();
		input.keyboard(KeyEvent {
			repeat: true,
			..key(Key::Backspace, NamedKey::Backspace.into(), true)
		});
		let state = input.named(NamedKey::Backspace);
		assert!(state.down && state.typed && !state.pressed);
	}

	#[test]
	fn physical_and_logical_keys_differ_on_azerty() {
		// On AZERTY the key in the QWERTY `Q` position types `a`.
		let mut input = Input::default();
		input.keyboard(key(Key::KeyQ, ch("a"), true));
		assert!(input.key(Key::KeyQ).down);
		assert!(input.char('a').down);
		assert!(!input.key(Key::KeyA).down);
		assert!(!input.char('q').down);
	}

	#[test]
	fn characters_ignore_case() {
		// Where the platform can't report keys without modifiers, Shift
		// gives an uppercase character.
		let mut input = Input::default();
		input.keyboard(key(Key::KeyZ, ch("Z"), true));
		assert!(input.char('z').down);
		assert!(input.char('Z').down);
		assert!(input.logical(&ch("z")).down);
	}

	#[test]
	fn release_matches_the_press_even_if_the_meaning_changed() {
		// Pressed as `z`, released after the layout (or Shift state) changed.
		let mut input = Input::default();
		input.keyboard(key(Key::KeyZ, ch("z"), true));
		input.end_frame();
		input.keyboard(key(Key::KeyZ, ch("w"), false));
		assert!(!input.char('z').down);
		assert!(input.char('z').released);
		assert!(!input.char('w').released);
	}

	#[test]
	fn focus_loss_releases_everything() {
		let mut input = Input::default();
		input.keyboard(key(Key::KeyW, ch("w"), true));
		input.mouse_input(MouseButton::Left, true);
		input.set_modifiers(Modifiers {
			shift: true,
			..Default::default()
		});
		input.end_frame();
		input.focus(false);
		for state in [
			input.key(Key::KeyW),
			input.char('w'),
			input.mouse_button(MouseButton::Left),
		] {
			assert!(!state.down && state.released);
		}
		assert!(input.modifiers().none());
	}

	#[test]
	fn mouse_buttons_are_never_typed() {
		let mut input = Input::default();
		input.mouse_input(MouseButton::Right, true);
		let state = input.mouse_button(MouseButton::Right);
		assert!(state.pressed && state.down && !state.typed);
	}

	#[test]
	fn scroll_accumulates_by_kind_and_clears_each_frame() {
		let mut input = Input::default();
		input.scroll(ScrollDelta::Lines(Vec2::new(0.0, 1.0)));
		input.scroll(ScrollDelta::Lines(Vec2::new(0.0, 2.0)));
		input.scroll(ScrollDelta::Pixels(Vec2::new(5.0, -3.0)));
		assert_eq!(input.scroll_lines(), Vec2::new(0.0, 3.0));
		assert_eq!(input.scroll_pixels(), Vec2::new(5.0, -3.0));
		input.end_frame();
		assert_eq!(input.scroll_lines(), Vec2::ZERO);
		assert_eq!(input.scroll_pixels(), Vec2::ZERO);
	}

	#[test]
	fn text_collects_only_presses() {
		let mut input = Input::default();
		input.keyboard(KeyEvent {
			text: Some("é".into()),
			..key(Key::Digit2, ch("é"), true)
		});
		input.keyboard(KeyEvent {
			text: Some("x".into()),
			..key(Key::Digit2, ch("é"), false)
		});
		assert_eq!(input.text(), "é");
	}
}

use std::collections::HashMap;

use winit::event::{ElementState, KeyEvent, MouseButton as WinitMouseButton, MouseScrollDelta};
use winit::keyboard::PhysicalKey;

pub use winit::keyboard::KeyCode;

use crate::prim::{Point, Vec2};

/// The state of a key or button this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonState {
	/// Held down right now.
	pub down: bool,
	/// Went down since the last frame.
	pub pressed: bool,
	/// Went up since the last frame.
	pub released: bool,
	/// Pressed or auto-repeated since the last frame (for text-like input).
	pub typed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
	Left,
	Right,
	Middle,
	Back,
	Forward,
}

/// One window's input, collected between frames. Positions are physical pixels.
#[derive(Debug, Default)]
pub struct Input {
	keys: HashMap<KeyCode, ButtonState>,
	buttons: HashMap<MouseButton, ButtonState>,
	mouse: Option<Point>,
	scroll: Vec2,
	text: String,
	focused: bool,
}

impl Input {
	pub fn key(&self, key: KeyCode) -> ButtonState {
		self.keys.get(&key).copied().unwrap_or_default()
	}

	pub fn mouse_button(&self, button: MouseButton) -> ButtonState {
		self.buttons.get(&button).copied().unwrap_or_default()
	}

	/// Cursor position, or `None` while the cursor is outside the window.
	pub fn mouse(&self) -> Option<Point> {
		self.mouse
	}

	/// Scroll since the last frame, in lines (y positive = away from the user).
	pub fn scroll(&self) -> Vec2 {
		self.scroll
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
		for state in self.keys.values_mut().chain(self.buttons.values_mut()) {
			state.pressed = false;
			state.released = false;
			state.typed = false;
		}
		self.scroll = Vec2::ZERO;
		self.text.clear();
	}

	pub(crate) fn keyboard(&mut self, event: &KeyInput) {
		if let Some(code) = event.code {
			let state = self.keys.entry(code).or_default();
			// `|=` so a press and release in the same frame both register.
			if event.pressed {
				state.pressed |= !event.repeat;
				state.typed = true;
				state.down = true;
			} else {
				state.released = true;
				state.down = false;
			}
		}
		if event.pressed
			&& let Some(text) = &event.text
		{
			self.text.push_str(text);
		}
	}

	pub(crate) fn mouse_input(&mut self, button: WinitMouseButton, element: ElementState) {
		let button = match button {
			WinitMouseButton::Left => MouseButton::Left,
			WinitMouseButton::Right => MouseButton::Right,
			WinitMouseButton::Middle => MouseButton::Middle,
			WinitMouseButton::Back => MouseButton::Back,
			WinitMouseButton::Forward => MouseButton::Forward,
			WinitMouseButton::Other(_) => return,
		};
		let state = self.buttons.entry(button).or_default();
		match element {
			ElementState::Pressed => {
				state.pressed = true;
				state.typed = true;
				state.down = true;
			}
			ElementState::Released => {
				state.released = true;
				state.down = false;
			}
		}
	}

	pub(crate) fn cursor_moved(&mut self, position: Point) {
		self.mouse = Some(position);
	}

	pub(crate) fn cursor_left(&mut self) {
		self.mouse = None;
	}

	pub(crate) fn wheel(&mut self, delta: MouseScrollDelta) {
		// Pixel deltas (touchpads) are roughly converted to lines.
		let (x, y) = match delta {
			MouseScrollDelta::LineDelta(x, y) => (x as f64, y as f64),
			MouseScrollDelta::PixelDelta(p) => (p.x / 40.0, p.y / 40.0),
		};
		self.scroll.x += x;
		self.scroll.y += y;
	}

	pub(crate) fn focus(&mut self, focused: bool) {
		self.focused = focused;
		if !focused {
			// Keys released while unfocused never reach us; don't leave them stuck.
			for state in self.keys.values_mut().chain(self.buttons.values_mut()) {
				if state.down {
					state.down = false;
					state.released = true;
				}
			}
		}
	}
}

/// A key event reduced to what purple uses; plain data, so it can be sent
/// to a window's thread.
#[derive(Clone, Debug)]
pub(crate) struct KeyInput {
	pub(crate) code: Option<KeyCode>,
	pub(crate) pressed: bool,
	pub(crate) repeat: bool,
	pub(crate) text: Option<String>,
}

impl From<&KeyEvent> for KeyInput {
	fn from(event: &KeyEvent) -> Self {
		Self {
			code: match event.physical_key {
				PhysicalKey::Code(code) => Some(code),
				PhysicalKey::Unidentified(_) => None,
			},
			pressed: event.state == ElementState::Pressed,
			repeat: event.repeat,
			text: event.text.as_ref().map(|t| t.to_string()),
		}
	}
}

//! winit events to purple's input types. The only place (with `keys.rs`)
//! that knows winit's event types.

use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::keyboard::PhysicalKey;

use crate::input::keys::{key_from_winit, named_from_winit};
use crate::input::types::{Key, KeyEvent, LogicalKey, Modifiers, MouseButton, ScrollDelta, WindowInput};
use crate::math::{Dimensions, Point, Vec2};

/// A winit window event as [`WindowInput`], or `None` for events purple
/// doesn't use.
pub(crate) fn window_input(event: WindowEvent) -> Option<WindowInput> {
	Some(match event {
		WindowEvent::Resized(size) => WindowInput::Resized(Dimensions::new(size.width, size.height)),
		WindowEvent::RedrawRequested => WindowInput::Redraw,
		WindowEvent::CloseRequested => WindowInput::CloseRequested,
		WindowEvent::Occluded(occluded) => WindowInput::Occluded(occluded),
		WindowEvent::Focused(focused) => WindowInput::Focused(focused),
		WindowEvent::CursorMoved { position, .. } => WindowInput::CursorMoved(point(position)),
		WindowEvent::CursorLeft { .. } => WindowInput::CursorLeft,
		WindowEvent::MouseInput { state, button, .. } => WindowInput::Mouse {
			button: mouse_button(button)?,
			pressed: state == ElementState::Pressed,
		},
		WindowEvent::MouseWheel { delta, .. } => WindowInput::Scroll(scroll(delta)),
		WindowEvent::KeyboardInput { event, .. } => WindowInput::Key(key_event(&event)),
		WindowEvent::ModifiersChanged(m) => WindowInput::Modifiers(modifiers(&m)),
		_ => return None,
	})
}

fn key_event(event: &winit::event::KeyEvent) -> KeyEvent {
	KeyEvent {
		key: match event.physical_key {
			PhysicalKey::Code(code) => key_from_winit(code),
			PhysicalKey::Unidentified(_) => Key::Unidentified,
		},
		logical: logical_key(&unmodified_key(event)),
		pressed: event.state == ElementState::Pressed,
		repeat: event.repeat,
		text: event.text.as_ref().map(|t| t.to_string()),
	}
}

/// The key's meaning without modifiers (Shift+Z is still `z`), where the
/// platform can tell; elsewhere the plain logical key, which `Input`
/// lowercases.
#[cfg(any(
	target_os = "windows",
	target_os = "macos",
	target_os = "linux",
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd",
))]
fn unmodified_key(event: &winit::event::KeyEvent) -> winit::keyboard::Key {
	use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
	event.key_without_modifiers()
}

#[cfg(not(any(
	target_os = "windows",
	target_os = "macos",
	target_os = "linux",
	target_os = "dragonfly",
	target_os = "freebsd",
	target_os = "netbsd",
	target_os = "openbsd",
)))]
fn unmodified_key(event: &winit::event::KeyEvent) -> winit::keyboard::Key {
	event.logical_key.clone()
}

fn logical_key(key: &winit::keyboard::Key) -> LogicalKey {
	use winit::keyboard::Key as W;
	match key {
		W::Named(named) => LogicalKey::Named(named_from_winit(*named)),
		W::Character(text) => LogicalKey::Character(text.to_string()),
		W::Dead(c) => LogicalKey::Dead(*c),
		W::Unidentified(_) => LogicalKey::Unidentified,
	}
}

fn modifiers(modifiers: &winit::event::Modifiers) -> Modifiers {
	let state = modifiers.state();
	Modifiers {
		shift: state.shift_key(),
		ctrl: state.control_key(),
		alt: state.alt_key(),
		logo: state.super_key(),
	}
}

/// `None` for buttons purple doesn't name.
fn mouse_button(button: winit::event::MouseButton) -> Option<MouseButton> {
	use winit::event::MouseButton as W;
	Some(match button {
		W::Left => MouseButton::Left,
		W::Right => MouseButton::Right,
		W::Middle => MouseButton::Middle,
		W::Back => MouseButton::Back,
		W::Forward => MouseButton::Forward,
		W::Other(_) => return None,
	})
}

fn scroll(delta: MouseScrollDelta) -> ScrollDelta {
	match delta {
		MouseScrollDelta::LineDelta(x, y) => ScrollDelta::Lines(Vec2::new(x, y)),
		MouseScrollDelta::PixelDelta(p) => ScrollDelta::Pixels(Vec2::new(p.x, p.y)),
	}
}

fn point(position: PhysicalPosition<f64>) -> Point {
	Point::new(position.x, position.y)
}

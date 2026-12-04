//! Typed window state: what a window's initializer returns, handed to its
//! listeners as `&mut S`.
//!
//! A window's state and events are generic over `S`; the window itself
//! isn't. [`Typed`] holds both and fires events behind the object-safe
//! [`Listeners`], so the runners store every window the same way.

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};

use winit::window::Window;

use crate::canvas::Canvas;
use crate::events::{Event, Listen, WindowEvents};
use crate::input::types::{KeyEvent, MouseButton, ScrollDelta};
use crate::math::{Dimensions, Point};
use crate::scene::Scene;
use crate::window::CallbackFlags;
use crate::{AppContext, Input, WindowContext, WindowId, WindowSetup};

/// What a window passes to its listeners besides their state and events.
pub(crate) struct Parts<'a> {
	pub(crate) scene: &'a mut Scene,
	pub(crate) canvas: &'a mut Canvas,
	pub(crate) input: &'a Input,
	pub(crate) app: AppContext<'a>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
	pub(crate) window_size: Dimensions<u32>,
	pub(crate) delta: f64,
	pub(crate) flags: &'a mut CallbackFlags,
}

/// What an initializer gets besides the window's events.
pub(crate) struct Setup<'a> {
	pub(crate) scene: &'a mut Scene,
	pub(crate) canvas: &'a mut Canvas,
	pub(crate) app: AppContext<'a>,
	pub(crate) id: WindowId,
	pub(crate) window: &'a Window,
}

/// An event to fire, with what its listeners get.
pub(crate) enum Fire<'a> {
	Frame,
	Resized,
	CloseRequested,
	Focus(bool),
	MouseMoved(Point),
	MouseLeft,
	MouseDown(MouseButton),
	MouseUp(MouseButton),
	Scroll(ScrollDelta),
	KeyDown(&'a KeyEvent),
	KeyUp(&'a KeyEvent),
	Text(&'a str),
	/// A message, of whatever type it was sent as.
	Message(&'a dyn Any),
}

/// A window's state and events, whatever the state's type.
pub(crate) trait Listeners {
	/// Call `event`'s listeners. A panic in one is caught and returned.
	fn fire(&mut self, event: Fire<'_>, parts: Parts<'_>) -> std::thread::Result<()>;
}

/// A window's state and its events.
pub(crate) struct Typed<S> {
	state: S,
	on: WindowEvents<S>,
}

/// Before a window's initializer has run.
pub(crate) fn empty() -> Box<dyn Listeners> {
	Box::new(Typed {
		state: (),
		on: WindowEvents::default(),
	})
}

/// A window initializer, made to return its state and events boxed.
pub(crate) fn erase<S: 'static>(
	init: impl FnOnce(&mut WindowSetup<'_, S>) -> S,
) -> impl FnOnce(Setup<'_>) -> Box<dyn Listeners> {
	move |setup| {
		let mut on = WindowEvents::default();
		let state = init(&mut WindowSetup {
			scene: setup.scene,
			canvas: setup.canvas,
			on: &mut on,
			app: setup.app,
			id: setup.id,
			window: setup.window,
		});
		Box::new(Typed { state, on })
	}
}

impl<S: 'static> Listeners for Typed<S> {
	fn fire(&mut self, event: Fire<'_>, parts: Parts<'_>) -> std::thread::Result<()> {
		match event {
			Fire::Frame => self.run(parts, |on| &mut on.frame, |l, s, ctx| l(s, ctx)),
			Fire::Resized => self.run(parts, |on| &mut on.resized, |l, s, ctx| l(s, ctx)),
			Fire::CloseRequested => self.run(parts, |on| &mut on.close_requested, |l, s, ctx| l(s, ctx)),
			Fire::Focus(focused) => self.run(parts, |on| &mut on.focus, |l, s, ctx| l(s, ctx, focused)),
			Fire::MouseMoved(at) => self.run(parts, |on| &mut on.mouse_moved, |l, s, ctx| l(s, ctx, at)),
			Fire::MouseLeft => self.run(parts, |on| &mut on.mouse_left, |l, s, ctx| l(s, ctx)),
			Fire::MouseDown(button) => self.run(parts, |on| &mut on.mouse_down, |l, s, ctx| l(s, ctx, button)),
			Fire::MouseUp(button) => self.run(parts, |on| &mut on.mouse_up, |l, s, ctx| l(s, ctx, button)),
			Fire::Scroll(delta) => self.run(parts, |on| &mut on.scroll, |l, s, ctx| l(s, ctx, delta)),
			Fire::KeyDown(key) => self.run(parts, |on| &mut on.key_down, |l, s, ctx| l(s, ctx, key)),
			Fire::KeyUp(key) => self.run(parts, |on| &mut on.key_up, |l, s, ctx| l(s, ctx, key)),
			Fire::Text(text) => self.run(parts, |on| &mut on.text, |l, s, ctx| l(s, ctx, text)),
			Fire::Message(message) => self.message(parts, message),
		}
	}
}

impl<S: 'static> Typed<S> {
	/// Fire one event. Its listeners are taken out of it meanwhile, so they
	/// can add or remove listeners (see [`Event`]).
	fn run<F: ?Sized>(
		&mut self,
		parts: Parts<'_>,
		event: fn(&mut WindowEvents<S>) -> &mut Event<F>,
		mut call: impl FnMut(&mut F, &mut S, &mut WindowContext<'_, S>) -> Listen,
	) -> std::thread::Result<()> {
		let mut firing = event(&mut self.on).take();
		let state = &mut self.state;
		let mut ctx = context(parts, &mut self.on);
		let result = panic::catch_unwind(AssertUnwindSafe(|| {
			firing.fire(|listener| call(listener, state, &mut ctx));
		}));
		event(&mut self.on).restore(firing);
		result
	}

	/// Fire the event for `message`'s type, if anyone listens.
	fn message(&mut self, parts: Parts<'_>, message: &dyn Any) -> std::thread::Result<()> {
		let id = message.type_id();
		// Out of the map while it fires: listeners added meanwhile go into
		// a new entry, appended afterwards.
		let Some(mut event) = self.on.messages.0.remove(&id) else {
			return Ok(());
		};
		let state = &mut self.state;
		let mut ctx = context(parts, &mut self.on);
		let result = panic::catch_unwind(AssertUnwindSafe(|| event.fire(state, &mut ctx, message)));
		if let Some(added) = self.on.messages.0.remove(&id) {
			event.append(added);
		}
		if event.listeners() > 0 {
			self.on.messages.0.insert(id, event);
		}
		result
	}
}

fn context<'a, S>(parts: Parts<'a>, on: &'a mut WindowEvents<S>) -> WindowContext<'a, S> {
	WindowContext {
		scene: parts.scene,
		canvas: parts.canvas,
		input: parts.input,
		on,
		app: parts.app,
		id: parts.id,
		window: parts.window,
		window_size: parts.window_size,
		delta: parts.delta,
		flags: parts.flags,
	}
}

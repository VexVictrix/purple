//! Typed window state against the real API. These initializers are only
//! type-checked (no window opens): if this file compiles, the signatures
//! infer the way the docs say.
#![allow(dead_code)]

use purple_app::prelude::*;

struct Ping(u32);

/// A window's state: plain fields, no `Copy`, `Clone` or `Send` needed.
struct Game {
	hits: u32,
	trail: Vec<Point>,
	pos: Point,
	layer: Layer,
	pending: Option<Subscription>,
	not_send: std::rc::Rc<()>,
}

/// An initializer as a function: the signature names the state.
fn game(w: &mut WindowSetup<Game>) -> Game {
	w.on.mouse_down += |s, ctx, _button| {
		s.hits += 1;
		if let Some(m) = ctx.input.mouse() {
			s.pos = m;
			s.trail.push(m);
		}
		if s.hits > 10 {
			ctx.app().exit();
		}
	};
	w.on.frame += |s, ctx| {
		// State and context together: separate borrows.
		let mut g = ctx.scene.draw(s.layer);
		for p in &s.trail {
			g.fill(&circle(p.x, p.y, 3.0), Color::WHITE);
		}
		g.fill(&circle(s.pos.x, s.pos.y, 20.0), Color::WHITE);
	};
	*w.on.message::<Ping>() += |s, _ctx, ping| s.hits += ping.0;
	w.on.key_down += |s, ctx, key| {
		if key.key == Key::Space {
			// Listeners added from listeners, and kept in the state.
			s.pending = Some(ctx.on.frame.add(|s, _ctx| {
				s.hits += 1;
				Listen::Stop
			}));
			ctx.window().send(Ping(s.hits));
		}
	};
	w.on.focus += |_, ctx, focused| {
		if !focused {
			ctx.request_redraw();
		}
	};
	let layer = w.scene.immediate(w.scene.root());
	Game {
		hits: 0,
		trail: Vec::new(),
		pos: Point::ZERO,
		layer,
		pending: None,
		not_send: std::rc::Rc::new(()),
	}
}

/// Opening windows from closures: annotated, and stateless.
fn open(app: &AppContext) -> purple_app::Result<()> {
	app.create_window(WindowConfig::new(), game)?;
	app.create_window(WindowConfig::new(), |w: &mut WindowSetup<u32>| {
		w.on.mouse_down += |count, _, _| *count += 1;
		0
	})?;
	// No state: `()` is inferred, no annotation needed.
	app.create_window(WindowConfig::new(), |w| {
		w.on.key_down += |_, ctx, key| {
			if key.key == Key::Escape {
				ctx.close();
			}
		};
		w.on.frame += |_, ctx| {
			ctx.create_window(WindowConfig::new(), |w: &mut WindowSetup<String>| {
				w.on.text += |s, _, text| s.push_str(text);
				String::new()
			})
			.ok();
		};
	})?;
	Ok(())
}

#[test]
fn initializers_have_the_initializer_type() {
	let _: fn(&mut WindowSetup<Game>) -> Game = game;
	let _: fn(&AppContext) -> purple_app::Result<()> = open;
}

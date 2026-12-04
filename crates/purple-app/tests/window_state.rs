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

#[cfg(feature = "macros")]
mod inferred {
	use std::rc::Rc;
	use std::sync::atomic::{AtomicU64, Ordering};

	use super::*;

	struct Totals(AtomicU64);
	struct Ping;

	#[purple_app::window]
	fn counter(w: &mut WindowSetup<(), Totals>) {
		#[state]
		let mut clicks = 0u64;
		#[state]
		let format_count = {
			let prefix = Rc::new(String::from("Clicks"));
			move |n| format!("{prefix}: {n}")
		};
		#[state]
		let mut next = |n| n + 1;
		let step = 1;

		w.on.mouse_down += move |ctx, _| {
			clicks = next(clicks);
			ctx.app().state().0.fetch_add(step, Ordering::Relaxed);
			ctx.set_title(&format_count(clicks));
		};
		*w.on.message::<Ping>() += |ctx, _| {
			clicks += 1;
			ctx.set_title(&format_count(clicks));
		};

		#[state]
		let mut subscription: Option<Subscription> = None;
		subscription = Some(w.on.frame.add(|ctx| {
			if let Some(clicks) = Some("shadowed")
				&& !clicks.is_empty()
			{
				assert_eq!(clicks.len(), 8);
			}
			{
				assert_eq!(clicks(), "item shadows the window field");
				fn clicks() -> &'static str {
					"item shadows the window field"
				}
			}
			let width = 2;
			ctx.set_title(&format!("{clicks:width$} {}", format_count(clicks)));
		}));
		// The earlier listeners use the marked binding even when setup shadows it.
		let clicks = Rc::new(4);
		w.on.key_down += move |_, _| assert_eq!(*clicks, 4);
		w.on.close_requested += |ctx| {
			ctx.on.frame += |ctx| ctx.close();
			subscription.take();
		};
		let w = ();
		#[state]
		let _unused_window_field = w;
	}

	fn open_two() -> purple_app::Result<()> {
		Purple::run_with_state(Totals(AtomicU64::new(0)), |app| {
			assert_eq!(app.state().0.load(Ordering::Relaxed), 0);
			app.create_window_inferred(WindowConfig::new(), counter).unwrap();
			app.create_window_inferred(WindowConfig::new(), counter).unwrap();
		})
	}
}

#[cfg(not(threaded))]
fn inline_app_accepts_thread_local_state() -> purple_app::Result<()> {
	use std::{cell::Cell, rc::Rc};

	Purple::run_with_state(Rc::new(Cell::new(0)), |app| {
		let captured = app.state().clone();
		app.create_window(WindowConfig::new(), move |w| {
			w.on.frame += move |_, ctx| {
				assert!(Rc::ptr_eq(ctx.app().state(), &captured));
				ctx.app().state().set(1);
			};
		})
		.unwrap();
	})
}

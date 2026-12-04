//! `#[purple_app::window]` against the real API. These initializers are only
//! type-checked (no window opens): if this file compiles, the rewritten code
//! fits purple's types.
#![cfg(feature = "macros")]
#![allow(dead_code)]

use purple_app::prelude::*;

struct Ping(u32);

#[derive(Debug)]
struct Score {
	hits: u32,
}

/// Shared locals, inferred types, drawing while reading state, and calling
/// `ctx.app()` in a listener that uses state.
#[purple_app::window]
fn basics(w: &mut WindowSetup) {
	let mut hits = 0;
	let mut trail = Vec::new();
	let mut pos: Point = Point::ZERO;
	let label = String::from("not mut: moved into the closure as usual");
	hits += 1u32; // in the initializer, before any listener

	w.on.mouse_down += |ctx, _button| {
		hits += 1;
		if let Some(m) = ctx.input.mouse() {
			pos = m;
			trail.push(m);
		}
		if hits > 10 {
			ctx.app().exit();
		}
	};
	let layer = w.scene.immediate(w.scene.root());
	w.on.frame += move |ctx| {
		let mut g = ctx.scene.draw(layer);
		for p in &trail {
			g.fill(&circle(p.x, p.y, 3.0), Color::WHITE);
		}
		g.fill(&circle(pos.x, pos.y, 20.0), Color::WHITE);
		drop(g);
		let _ = &label;
		println!("{hits} hits, {} points", trail.len());
		let _score = Score { hits };
	};
}

/// Explicit vars mixed in, messages, subscriptions kept in a var, nested
/// listeners, shadowing, and state in closures inside listeners.
#[purple_app::window]
fn mixed(w: &mut WindowSetup) {
	let mut got = 0u32;
	let mut values = vec![1u32, 2, 3];
	let explicit = w.var(0.5f64);
	let keep: Var<Option<Subscription>> = w.var(None);

	*w.on.message::<Ping>() += |ctx, ping| got += ping.0;
	let sub = w.on.frame.add(|ctx| {
		ctx[explicit] += 0.1;
		got += 1;
	});
	w.vars[keep] = Some(sub);

	w.on.key_down += |ctx, key| {
		let total: u32 = values.iter().map(|v| v + got).sum();
		match key.key {
			Key::Space => got = total,
			Key::KeyR => values.clear(),
			_ => {}
		}
		ctx.on.frame += |inner| {
			got += 1;
			let got = "shadowed: a plain &str here";
			let _ = got.len();
			Listen::Stop
		};
	};
	w.on.focus += |ctx, focused| {
		if focused {
			ctx.window().send(Ping(got));
		}
	};
}

/// The README's example.
#[purple_app::window]
fn readme(w: &mut WindowSetup) {
	let mut clicks = 0;
	w.on.mouse_down += |ctx, _| clicks += 1;
	w.on.frame += |ctx| println!("{clicks} clicks");
}

/// A plain `fn(&mut WindowSetup)` is what `create_window` takes.
#[test]
fn rewritten_initializers_have_the_initializer_type() {
	let _: fn(&mut WindowSetup) = basics;
	let _: fn(&mut WindowSetup) = mixed;
	let _: fn(&mut WindowSetup) = readme;
}

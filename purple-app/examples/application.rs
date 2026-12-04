//! The shortest purple app: `#[purple_app::application]` makes one window
//! initializer the whole program, and its listeners share plain `let mut`
//! locals. Every ball is a node in the window's scene; each frame moves them.
//!
//! Click to add a ball; Esc quits. Set PURPLE_EXIT_AFTER_FRAMES=n to quit
//! automatically (used for testing).

use purple_app::prelude::*;

/// The window's config, given to `#[purple_app::application]` (like macroquad's
/// `#[macroquad::main(window_conf)]`).
fn window_conf() -> WindowConfig {
	WindowConfig::new()
		.with_title("purple: application (click to add balls)")
		.with_size(800, 600)
}

#[purple_app::application(window_conf)]
fn balls(w: &mut WindowSetup) {
	let ball = || Path::fill(&circle(0.0, 0.0, 20.0), Color::rgb(255, 80, 140));
	let first = w.scene.add(w.scene.root(), ball());
	let mut balls: Vec<(NodeId<Path>, Point, Vec2)> = vec![(first, Point::new(400, 300), Vec2::new(180, 140))];
	let style = TextStyle::new(18.0, Color::WHITE);
	let label = w.scene.add(
		w.scene.root(),
		Text::new(w.gpu().fonts(), "", &style).with_transform(Affine::IDENTITY.translate(16, 12)),
	);
	w.canvas.set_background(Color::rgb(24, 16, 36));
	let mut frames = 0u64;
	let exit_after = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
		.ok()
		.and_then(|v| v.parse::<u64>().ok());

	w.on.mouse_down += |ctx, _button| {
		if let Some(at) = ctx.input.mouse() {
			let speed = Vec2::new(120.0 + 40.0 * (balls.len() % 5) as f64, 160.0);
			// Below the label, which stays on top.
			let node = ctx.scene.insert(ctx.scene.root(), balls.len(), ball());
			balls.push((node, at, speed));
		}
	};
	w.on.key_down += |ctx, key| {
		if key.key == Key::Escape {
			ctx.app().exit();
		}
	};

	w.on.frame += move |ctx| {
		frames += 1;
		if exit_after.is_some_and(|limit| frames >= limit) {
			println!("{frames} frames, {} balls", balls.len());
			ctx.app().exit();
		}
		let size = ctx.size().to_f64();
		let dt = ctx.delta().min(0.1);
		for (node, pos, vel) in balls.iter_mut() {
			*pos += *vel * dt;
			if pos.x < 20.0 || pos.x > size.width - 20.0 {
				vel.x = -vel.x;
			}
			if pos.y < 20.0 || pos.y > size.height - 20.0 {
				vel.y = -vel.y;
			}
			ctx.scene[*node].transform = Affine::IDENTITY.translate(pos.x, pos.y);
		}

		let text = format!("{} balls · {:.0} fps", balls.len(), ctx.fps());
		ctx.scene[label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &style);
	};
}

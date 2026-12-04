//! The shortest purple app: `#[purple_app::application]` makes one window
//! initializer the whole program. Its listeners share the window's state,
//! a plain struct the initializer returns. Every ball is a node in the
//! window's scene; each frame moves them.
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

/// What the listeners share.
struct Balls {
	balls: Vec<Ball>,
	label: NodeId<Text>,
	style: TextStyle,
	frames: u64,
}

struct Ball {
	node: NodeId<Path>,
	pos: Point,
	vel: Vec2,
}

fn ball() -> Path {
	Path::fill(&circle(0.0, 0.0, 20.0), Color::rgb(255, 80, 140))
}

#[purple_app::application(window_conf)]
fn balls(w: &mut WindowSetup<Balls>) -> Balls {
	let first = w.scene.add(w.scene.root(), ball());
	let style = TextStyle::new(18.0, Color::WHITE);
	let label = w.scene.add(
		w.scene.root(),
		Text::new(w.gpu().fonts(), "", &style).with_transform(Affine::IDENTITY.translate(16, 12)),
	);
	w.canvas.set_background(Color::rgb(24, 16, 36));
	let exit_after = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
		.ok()
		.and_then(|v| v.parse::<u64>().ok());

	w.on.mouse_down += |s, ctx, _button| {
		if let Some(at) = ctx.input.mouse() {
			let speed = Vec2::new(120.0 + 40.0 * (s.balls.len() % 5) as f64, 160.0);
			// Below the label, which stays on top.
			let node = ctx.scene.insert(ctx.scene.root(), s.balls.len(), ball());
			s.balls.push(Ball { node, pos: at, vel: speed });
		}
	};
	w.on.key_down += |_, ctx, key| {
		if key.key == Key::Escape {
			ctx.app().exit();
		}
	};

	// Listeners can still own things of their own, like `exit_after`.
	w.on.frame += move |s, ctx| {
		s.frames += 1;
		if exit_after.is_some_and(|limit| s.frames >= limit) {
			println!("{} frames, {} balls", s.frames, s.balls.len());
			ctx.app().exit();
		}
		let size = ctx.size().to_f64();
		let dt = ctx.delta().min(0.1);
		for ball in &mut s.balls {
			ball.pos += ball.vel * dt;
			if ball.pos.x < 20.0 || ball.pos.x > size.width - 20.0 {
				ball.vel.x = -ball.vel.x;
			}
			if ball.pos.y < 20.0 || ball.pos.y > size.height - 20.0 {
				ball.vel.y = -ball.vel.y;
			}
			ctx.scene[ball.node].transform = Affine::IDENTITY.translate(ball.pos.x, ball.pos.y);
		}

		let text = format!("{} balls · {:.0} fps", s.balls.len(), ctx.fps());
		ctx.scene[s.label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.style);
	};

	Balls {
		balls: vec![Ball {
			node: first,
			pos: Point::new(400, 300),
			vel: Vec2::new(180, 140),
		}],
		label,
		style,
		frames: 0,
	}
}

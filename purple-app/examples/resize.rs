//! Resize test bed for purple-app windows, threaded (the default `threads`
//! feature) or on the event loop's thread (without it).
//!
//! Everything here is drawn relative to the canvas edges, so any mismatch
//! between canvas, surface and window shows up as a visible defect:
//!
//! - a 1-pixel white border on the outermost pixels (should never be cut
//!   off or doubled),
//! - coloured 16x16 squares in each corner,
//! - diagonals from corner to corner (should always meet the corners),
//! - a vertical bar sweeping left to right (a stretched or stale frame
//!   makes it jump or smear),
//! - the canvas size next to the window's size for this frame (the size
//!   purple's event loop last recorded); the screen turns red if they
//!   disagree, i.e. the canvas didn't follow the window. During a fast drag
//!   the window may already be one step further: the next frame catches up.
//!
//! Keys: Space = toggle automatic resizing, Esc = quit.
//! Args: `--on-demand` (redraw only on input/resize), `--fps N` (at most N
//!       frames per second), `--no-vsync`.
//! Env:  `PURPLE_EXIT_AFTER_FRAMES=n` quits after n frames (with `--auto`
//!       to start with automatic resizing on), with exit code 1 if any
//!       frame was mismatched.
//!
//! ```sh
//! cargo run --example resize
//! cargo run --example resize -- --auto
//! ```

use purple_app::prelude::*;

fn main() {
	let args: Vec<String> = std::env::args().collect();
	let has = |flag: &str| args.iter().any(|a| a == flag);
	let fps = args
		.iter()
		.position(|a| a == "--fps")
		.and_then(|i| args.get(i + 1))
		.map(|v| v.parse::<f64>().expect("--fps takes a number"));
	let redraw = match fps {
		Some(fps) => Redraw::TargetFps(fps),
		None if has("--on-demand") => Redraw::OnDemand,
		None => Redraw::Continuous,
	};
	let config = WindowConfig::new()
		.with_title("purple: resize test (Space = auto-resize, Esc = quit)")
		.with_size(800, 600)
		.with_min_size(64, 64)
		.with_redraw(redraw)
		.with_vsync(!has("--no-vsync"));
	let auto_at_start = has("--auto");
	Purple::run(move |app| {
		app.create_window(config, move |w| resize_test(w, auto_at_start))
			.expect("could not open the window");
	})
	.unwrap();
}

/// Every `let mut` the listeners use becomes window state, thanks to
/// `#[purple_app::window]`: no `w.var`, no `ctx[…]`.
#[purple_app::window]
fn resize_test(w: &mut WindowSetup, auto_at_start: bool) {
	let mut frames = 0u64;
	let mut resizes = 0u64;
	let mut mismatched_frames = 0u64;
	let mut time = 0.0f64;
	let mut auto = auto_at_start;
	let mut auto_time = 0.0f64;

	w.on.resized += |ctx| {
		resizes += 1;
		let size = ctx.size();
		println!(
			"resize #{:<5} frame {:<6} -> {}x{}",
			resizes, frames, size.width, size.height
		);
	};

	w.on.key_down += |ctx, key| match key.key {
		Key::Escape => ctx.app().exit(),
		Key::Space if !key.repeat => auto = !auto,
		_ => {}
	};

	let layer = w.scene.immediate(w.scene.root());
	w.on.frame += |ctx| {
		frames += 1;
		let dt = ctx.delta().min(0.1);
		time += dt;

		if let Some(limit) = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
			.ok()
			.and_then(|v| v.parse::<u64>().ok())
			&& frames >= limit
		{
			println!(
				"{} frames, {} resizes, {} mismatched frames",
				frames, resizes, mismatched_frames
			);
			if mismatched_frames > 0 {
				// A failed check, for scripts and CI.
				std::process::exit(1);
			}
			ctx.app().exit();
		}

		let canvas_size = ctx.size();
		let window_size = ctx.window_size();
		let mismatch = (canvas_size.width, canvas_size.height) != (window_size.width, window_size.height);
		if mismatch {
			mismatched_frames += 1;
			eprintln!(
				"frame {}: canvas {}x{} but window {}x{}",
				frames, canvas_size.width, canvas_size.height, window_size.width, window_size.height
			);
		}

		// Automatic resizing: sweep the size along a Lissajous curve. Requested
		// after the check above, since it applies from the next frame on.
		if auto {
			auto_time += dt;
			let t = auto_time;
			let w = 500.0 + 300.0 * (t * 1.3).sin();
			let h = 400.0 + 200.0 * (t * 1.9).cos();
			ctx.window().set_size(w as u32, h as u32);
		}

		let info = format!(
			"canvas {}x{}   window {}x{}\nframe {}   resizes {}   mismatched frames {}\n{:.0} fps   auto-resize {}",
			canvas_size.width,
			canvas_size.height,
			window_size.width,
			window_size.height,
			frames,
			resizes,
			mismatched_frames,
			ctx.fps(),
			if auto { "on" } else { "off" },
		);
		let bar_time = time;

		let (w, h) = (canvas_size.width as f64, canvas_size.height as f64);
		let id = Affine::IDENTITY;
		ctx.canvas.set_background(if mismatch {
			Color::rgb(160, 0, 0)
		} else {
			Color::rgb(24, 16, 36)
		});
		// An immediate layer: redrawn every frame, since it follows the size.
		let mut g = ctx.scene.draw(layer);

		// Grid every 50 px from the top-left.
		let grid = Color::rgb(50, 40, 70);
		let thin = Stroke::new(1.0);
		let mut x = 50.0;
		while x < w {
			g.stroke(&line(x + 0.5, 0.0, x + 0.5, h), grid, &thin);
			x += 50.0;
		}
		let mut y = 50.0;
		while y < h {
			g.stroke(&line(0.0, y + 0.5, w, y + 0.5), grid, &thin);
			y += 50.0;
		}

		// Diagonals.
		let diag = Color::rgb(120, 90, 170);
		g.stroke(&line(0.0, 0.0, w, h), diag, &Stroke::new(2.0));
		g.stroke(&line(w, 0.0, 0.0, h), diag, &Stroke::new(2.0));

		// Sweeping bar, once across every 2 seconds.
		let bar_x = (bar_time * 0.5).fract() * w;
		g.fill(&rect(bar_x - 4.0, 0.0, 8.0, h), Color::rgb(255, 170, 60));

		// Centre marker.
		g.stroke(&circle(w / 2.0, h / 2.0, 40.0), Color::WHITE, &Stroke::new(2.0));

		// Corner squares.
		let s = 16.0;
		g.fill(&rect(0.0, 0.0, s, s), Color::RED);
		g.fill(&rect(w - s, 0.0, s, s), Color::GREEN);
		g.fill(&rect(0.0, h - s, s, s), Color::BLUE);
		g.fill(&rect(w - s, h - s, s, s), Color::rgb(255, 255, 0));

		// 1-pixel border on the outermost pixels.
		g.stroke(&rect(0.5, 0.5, w - 1.0, h - 1.0), Color::WHITE, &thin);

		g.text(&info, &TextStyle::new(16.0, Color::WHITE), id.translate(28, 28));
	};
}

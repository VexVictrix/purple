//! Two independent windows: animated shapes and CPU-drawn pixels.
//!
//! - Shapes window: hold the left mouse button to drag the ball,
//!   N opens another shapes window, Space flashes the pixels window,
//!   Esc closes the window.
//! - Pixels window: a 128x128 PixelBuffer redrawn on the CPU each frame,
//!   uploaded, and scaled up with nearest-neighbour sampling.
//!
//! Between windows: every shapes window counts its ball's bounces in one
//! app-state counter that the pixels window shows, and Space sends the pixels
//! window a `Pulse` message.
//!
//! Set PURPLE_EXIT_AFTER_FRAMES=n to quit automatically (used for testing).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use purple_app::prelude::*;

/// Sent to the pixels window to make it flash.
struct Pulse;

/// One value for the whole app, reached from either kind of window.
#[derive(Default)]
struct Totals {
	bounces: Shared<u32>,
	pixels: OnceLock<WindowId>,
}

fn main() -> purple_app::Result<()> {
	let startup_error = Rc::new(Cell::new(None));
	let report = startup_error.clone();
	Purple::run_with_state(Totals::default(), move |app| {
		if let Err(error) = open(app) {
			report.set(Some(error));
			app.exit();
		}
	})?;
	startup_error.take().map_or(Ok(()), Err)
}

fn open(app: &AppContext<Totals>) -> purple_app::Result<()> {
	let pixels = app.create_window(
		WindowConfig::new().with_title("purple: pixels").with_size(512, 512),
		pixels,
	)?;
	app.state().pixels.set(pixels).unwrap();
	app.create_window_inferred(
		WindowConfig::new().with_title("purple: shapes (N = new window, Space = pulse, Esc = close)"),
		shapes,
	)?;
	Ok(())
}

const RADIUS: f64 = 30.0;

/// A window initializer can be a plain function, so N can open more of them.
#[purple_app::window]
fn shapes(w: &mut WindowSetup<(), Totals>) {
	#[state]
	let mut pos = Point::new(200, 150);
	#[state]
	let mut vel = Vec2::new(240, 180);
	#[state]
	let mut frames = 0u64;

	// Shaped once here; only the frame listener uses it, so it just moves in.
	let title = TextLayout::new(w.gpu().fonts(), "purple", &TextStyle::new(30.0, Color::WHITE).bold());

	w.on.key_down += |ctx, key| match key.key {
		Key::Escape => ctx.close(),
		Key::Space if !key.repeat => {
			ctx.app().window(*ctx.app().state().pixels.get().unwrap()).send(Pulse);
		}
		Key::KeyN if !key.repeat => {
			let config = WindowConfig::new()
				.with_title("purple: another window")
				.with_size(480, 320);
			if let Err(e) = ctx.app().create_window_inferred(config, shapes) {
				eprintln!("could not open another window: {e}");
			}
		}
		_ => {}
	};

	let layer = w.scene.immediate(w.scene.root());
	w.canvas.set_background(Color::rgb(24, 16, 36));
	w.on.frame += move |ctx| {
		exit_after_frames(ctx, &mut frames);
		let size = ctx.size().to_f64();
		let dt = ctx.delta().min(0.1);
		let radius = RADIUS;
		// Polling works alongside events: drag the ball while the button is held.
		match (ctx.input.mouse_button(MouseButton::Left).down, ctx.input.mouse()) {
			(true, Some(mouse)) => pos = mouse,
			_ => {
				let (p, v) = (&mut pos, &mut vel);
				*p += *v * dt;
				let mut bounced = false;
				if p.x < radius || p.x > size.width - radius {
					v.x = -v.x;
					bounced = true;
				}
				if p.y < radius || p.y > size.height - radius {
					v.y = -v.y;
					bounced = true;
				}
				if bounced {
					ctx.app().state().bounces.with(|b| *b += 1);
				}
				p.x = p.x.clamp(radius, (size.width - radius).max(radius));
				p.y = p.y.clamp(radius, (size.height - radius).max(radius));
			}
		}

		let fps = format!("{:.0} fps · {}x{}", ctx.fps(), ctx.size().width, ctx.size().height);
		let spin = frames as f64 * 0.03;
		let ball = pos;
		let id = Affine::IDENTITY;
		// An immediate layer: it all moves or follows the size.
		let mut g = ctx.scene.draw(layer);
		g.fill(&rounded_rect(20.0, 20.0, 160.0, 90.0, 16.0), Color::rgb(120, 60, 200));
		g.stroke(
			&cubic(
				(20.0, size.height - 20.0),
				(200.0, size.height - 200.0),
				(size.width - 200.0, size.height),
				(size.width - 20.0, 120.0),
			),
			Color::rgb(230, 200, 255),
			&Stroke::new(4.0),
		);
		g.fill(
			&circle_segment(size.width - 90.0, 80.0, 50.0, 25.0, spin, std::f64::consts::PI * 1.5),
			Color::rgb(255, 170, 60),
		);
		g.fill(&circle(ball.x, ball.y, RADIUS), Color::rgb(255, 80, 140));
		g.draw_text(&title, id.translate(36, 30));
		// Changes every frame; text the layer drew last build is reused.
		g.text(
			&fps,
			&TextStyle::new(14.0, Color::rgb(220, 205, 245)),
			id.translate(36, 76),
		);
	};
}

/// The pixels window's state.
#[derive(Default)]
struct Pixels {
	time: f64,
	frames: u64,
	flash: f64,
}

/// A 128x128 PixelBuffer redrawn on the CPU each frame, uploaded, and scaled
/// up with nearest-neighbour sampling.
fn pixels(w: &mut WindowSetup<Pixels, Totals>) -> Pixels {
	let mut buffer = PixelBuffer::new(128, 128);
	let texture = w.gpu().create_texture(128, 128).unwrap();
	let image = w.scene.add(
		w.scene.root(),
		Image::new(&texture).with_options(ImageOptions::pixelated()),
	);
	let label_style = TextStyle::new(20.0, Color::WHITE).bold();
	let label = w.scene.add(
		w.scene.root(),
		Text::new(w.gpu().fonts(), "", &label_style).with_transform(Affine::IDENTITY.translate(16, 12)),
	);

	// A pulse from a shapes window: flash for half a second.
	*w.on.message::<Pulse>() += |s, _ctx, _pulse| s.flash = 0.5;

	w.on.key_down += |_, ctx, key| {
		if key.key == Key::Escape {
			ctx.close();
		}
	};

	// `buffer` and `texture` are only used here, so the closure owns them.
	w.on.frame += move |s, ctx| {
		exit_after_frames(ctx, &mut s.frames);
		s.time += ctx.delta();
		s.flash = (s.flash - ctx.delta()).max(0.0);

		// "CPU rendering": write pixels straight into the buffer.
		let t = s.time;
		for y in 0..buffer.height() {
			for x in 0..buffer.width() {
				let (fx, fy) = (x as f64 / 16.0, y as f64 / 16.0);
				let v = (fx + t).sin() + (fy * 1.3 - t).sin() + ((fx + fy) * 0.7 + t * 0.5).sin();
				let v = (v / 3.0 + 1.0) / 2.0;
				buffer.set_pixel(
					x,
					y,
					Color::rgb((v * 180.0) as u8, (v * 60.0) as u8, (120.0 + v * 135.0) as u8),
				);
			}
		}
		texture.upload_dirty(&mut buffer).unwrap();

		// Scale to fit, centred, crisp pixels.
		let size = ctx.size().to_f64();
		let scale = (size.width / 128.0).min(size.height / 128.0);
		let offset_x = (size.width - 128.0 * scale) / 2.0;
		let offset_y = (size.height - 128.0 * scale) / 2.0;
		let flash = (s.flash * 2.0 * 255.0) as u8;
		ctx.canvas.set_background(Color::rgb(flash, flash, flash));
		ctx.scene[image].transform = Affine::IDENTITY.translate(offset_x, offset_y).scale(scale);
		// The texture's pixels changed, which the scene can't see: mark the
		// image changed so the window renders again.
		ctx.scene.touch(image);
		let text = format!("{} bounces", ctx.app().state().bounces.get());
		ctx.scene[label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &label_style);
	};
	Pixels::default()
}

/// With `PURPLE_EXIT_AFTER_FRAMES=n`, quit after n frames (for testing).
fn exit_after_frames<S, A>(ctx: &mut WindowContext<S, A>, frames: &mut u64) {
	*frames += 1;
	if let Some(limit) = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
		.ok()
		.and_then(|v| v.parse::<u64>().ok())
		&& *frames >= limit
	{
		println!("{frames} frames, last frame {:.1} fps", ctx.fps());
		ctx.app().exit();
	}
}

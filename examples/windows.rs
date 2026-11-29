//! Two independent windows: animated shapes and CPU-drawn pixels.
//!
//! - Shapes window: hold the left mouse button to drag the ball,
//!   N opens another shapes window, Esc closes the window.
//! - Pixels window: a 128x128 PixelBuffer redrawn on the CPU each frame,
//!   uploaded, and scaled up with nearest-neighbour sampling.
//!
//! Set PURPLE_EXIT_AFTER_FRAMES=n to quit automatically (used for testing).

use purple::prelude::*;

fn main() {
	Purple::run(|app| {
		app.create_window(
			WindowConfig::new().with_title("purple: shapes (N = new window, Esc = close)"),
			Shapes::new(),
		)
		.expect("could not open the shapes window");
		let pixels = Pixels::new(app.gpu());
		app.create_window(
			WindowConfig::new().with_title("purple: pixels").with_size(512, 512),
			pixels,
		)
		.expect("could not open the pixels window");
	})
	.unwrap();
}

struct Shapes {
	pos: Point,
	vel: Vec2,
	frames: u64,
	title: Option<TextLayout>,
}

impl Shapes {
	fn new() -> Self {
		Self {
			pos: Point::new(200, 150),
			vel: Vec2::new(240, 180),
			frames: 0,
			title: None,
		}
	}
}

impl WindowHandler for Shapes {
	fn frame(&mut self, ctx: &mut WindowContext) {
		exit_after_frames(ctx, &mut self.frames);
		if ctx.input().key(KeyCode::Escape).pressed {
			ctx.close();
		}
		if ctx.input().key(KeyCode::KeyN).pressed
			&& let Err(e) = ctx.create_window(
				WindowConfig::new()
					.with_title("purple: another window")
					.with_size(480, 320),
				Shapes::new(),
			) {
			eprintln!("could not open another window: {e}");
		}

		let size = ctx.size().to_f64();
		let radius = 30.0;
		let dt = ctx.delta().min(0.1);
		match (ctx.input().mouse_button(MouseButton::Left).down, ctx.input().mouse()) {
			(true, Some(mouse)) => self.pos = mouse,
			_ => {
				self.pos += self.vel * dt;
				if self.pos.x < radius || self.pos.x > size.width - radius {
					self.vel.x = -self.vel.x;
				}
				if self.pos.y < radius || self.pos.y > size.height - radius {
					self.vel.y = -self.vel.y;
				}
				self.pos.x = self.pos.x.clamp(radius, (size.width - radius).max(radius));
				self.pos.y = self.pos.y.clamp(radius, (size.height - radius).max(radius));
			}
		}

		// The title never changes, so shape it once and keep the layout.
		let fonts = ctx.gpu().fonts().clone();
		let title = self
			.title
			.get_or_insert_with(|| TextLayout::new(&fonts, "purple", &TextStyle::new(30.0, Color::WHITE).bold()));
		let fps = format!("{:.0} fps · {}x{}", ctx.fps(), ctx.size().width, ctx.size().height);

		let canvas = ctx.canvas();
		let id = Affine::IDENTITY;
		canvas.clear(Color::rgb(24, 16, 36));
		canvas.fill(
			&rounded_rect(20.0, 20.0, 160.0, 90.0, 16.0),
			Color::rgb(120, 60, 200),
			id,
		);
		canvas.stroke(
			&cubic(
				(20.0, size.height - 20.0),
				(200.0, size.height - 200.0),
				(size.width - 200.0, size.height),
				(size.width - 20.0, 120.0),
			),
			Color::rgb(230, 200, 255),
			&Stroke::new(4.0),
			id,
		);
		let spin = self.frames as f64 * 0.03;
		canvas.fill(
			&circle_segment(size.width - 90.0, 80.0, 50.0, 25.0, spin, std::f64::consts::PI * 1.5),
			Color::rgb(255, 170, 60),
			id,
		);
		canvas.fill(&circle(self.pos.x, self.pos.y, radius), Color::rgb(255, 80, 140), id);
		canvas.draw_text(title, id.translate(36, 30));
		// Changes every frame, so the one-shot `text` call is fine here.
		canvas.text(
			&fps,
			&TextStyle::new(14.0, Color::rgb(220, 205, 245)),
			id.translate(36, 76),
		);
	}
}

struct Pixels {
	buffer: PixelBuffer,
	texture: Texture,
	time: f64,
	frames: u64,
}

impl Pixels {
	fn new(gpu: &Gpu) -> Self {
		let buffer = PixelBuffer::new(128, 128);
		let texture = gpu.create_texture(128, 128).unwrap();
		Self {
			buffer,
			texture,
			time: 0.0,
			frames: 0,
		}
	}
}

impl WindowHandler for Pixels {
	fn frame(&mut self, ctx: &mut WindowContext) {
		exit_after_frames(ctx, &mut self.frames);
		if ctx.input().key(KeyCode::Escape).pressed {
			ctx.close();
		}
		self.time += ctx.delta();

		// "CPU rendering": write pixels straight into the Vec.
		let t = self.time;
		for y in 0..self.buffer.height() {
			for x in 0..self.buffer.width() {
				let (fx, fy) = (x as f64 / 16.0, y as f64 / 16.0);
				let v = (fx + t).sin() + (fy * 1.3 - t).sin() + ((fx + fy) * 0.7 + t * 0.5).sin();
				let v = (v / 3.0 + 1.0) / 2.0;
				self.buffer.set_pixel(
					x,
					y,
					Color::rgb((v * 180.0) as u8, (v * 60.0) as u8, (120.0 + v * 135.0) as u8),
				);
			}
		}
		self.texture.upload_dirty(&mut self.buffer).unwrap();

		// Scale to fit, centred, crisp pixels.
		let size = ctx.size().to_f64();
		let scale = (size.width / 128.0).min(size.height / 128.0);
		let offset_x = (size.width - 128.0 * scale) / 2.0;
		let offset_y = (size.height - 128.0 * scale) / 2.0;
		let canvas = ctx.canvas();
		canvas.clear(Color::BLACK);
		canvas.draw_texture_with(
			&self.texture,
			Affine::IDENTITY.translate(offset_x, offset_y).scale(scale),
			ImageOptions::pixelated(),
		);
	}
}

fn exit_after_frames(ctx: &mut WindowContext, frames: &mut u64) {
	*frames += 1;
	if let Some(limit) = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
		.ok()
		.and_then(|v| v.parse::<u64>().ok())
		&& *frames >= limit
	{
		println!("{} frames, last frame {:.1} fps", frames, ctx.fps());
		ctx.app().exit();
	}
}

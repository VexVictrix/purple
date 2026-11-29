//! purple in the browser. Build with wasm-pack and serve this folder:
//!
//!     wasm-pack build examples/web --target web
//!     python3 -m http.server 8000 --directory examples/web
//!
//! then open http://localhost:8000 (add `?webgl` to force the WebGL2 fallback).

use purple::prelude::*;
use purple::wgpu;
use wasm_bindgen::prelude::*;

const GREYSCALE: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	return vec4f(vec3f(dot(c.rgb, vec3f(0.299, 0.587, 0.114))), c.a);
}";

#[wasm_bindgen(start)]
pub fn start() {
	std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));
	let force_webgl = web_sys::window()
		.and_then(|w| w.location().search().ok())
		.is_some_and(|query| query.contains("webgl"));
	let options = if force_webgl {
		GpuOptions::default().force_webgl()
	} else {
		GpuOptions::default()
	};

	Purple::run_with(options, |app| {
		let gpu = app.gpu().clone();
		let backend = match gpu.backend() {
			Some(wgpu::Backend::BrowserWebGpu) => "WebGPU",
			Some(wgpu::Backend::Gl) => "WebGL2",
			_ => "unknown backend",
		};
		web_sys::console::log_1(&format!("purple: using {backend}").into());
		app.create_window(
			WindowConfig::new().with_canvas_id("main").with_size(720, 420),
			Demo::new(&gpu, backend),
		)
		.expect("could not open the main canvas");
		// WebGL2 can only show one canvas; opening the second then fails
		// right here, and the page shows just the first.
		let mut frames = 0u64;
		let second = app.create_window(
			WindowConfig::new().with_canvas_id("second").with_size(240, 240),
			move |ctx: &mut WindowContext| {
				frames += 1;
				let c = ctx.canvas();
				let spin = frames as f64 * 0.04;
				c.clear(Color::rgb(28, 20, 44));
				c.fill(
					&circle_segment(120.0, 110.0, 80.0, 45.0, spin, 4.2),
					Color::rgb(255, 170, 60),
					Affine::IDENTITY,
				);
				c.text(
					"second canvas",
					&TextStyle::new(16.0, Color::WHITE)
						.with_max_width(240.0)
						.with_align(Alignment::Center),
					Affine::IDENTITY.translate(0, 205),
				);
			},
		);
		if let Err(e) = second {
			web_sys::console::log_1(&format!("purple: second canvas stays empty: {e}").into());
		}
	})
	.unwrap();
}

struct Demo {
	backend: &'static str,
	greyscale: Effect,
	grey: bool,
	pixels: PixelBuffer,
	texture: Texture,
	ball: Point,
	vel: Vec2,
	time: f64,
	clicks: u32,
}

impl Demo {
	fn new(gpu: &Gpu, backend: &'static str) -> Self {
		Self {
			backend,
			greyscale: Effect::new(gpu, GREYSCALE).unwrap(),
			grey: false,
			pixels: PixelBuffer::new(64, 64),
			texture: gpu.create_texture(64, 64).unwrap(),
			ball: Point::new(200, 200),
			vel: Vec2::new(220, 160),
			time: 0.0,
			clicks: 0,
		}
	}
}

impl WindowHandler for Demo {
	fn frame(&mut self, ctx: &mut WindowContext) {
		let dt = ctx.delta().min(0.1);
		self.time += dt;
		let size = ctx.size().to_f64();
		if ctx.input().key(KeyCode::KeyG).pressed {
			self.grey = !self.grey;
		}
		if ctx.input().mouse_button(MouseButton::Left).pressed {
			self.clicks += 1;
		}

		// Ball bounces, or follows the mouse while it's over the canvas.
		match ctx.input().mouse() {
			Some(mouse) => self.ball = mouse,
			None => {
				self.ball += self.vel * dt;
				if self.ball.x < 30.0 || self.ball.x > size.width - 30.0 {
					self.vel.x = -self.vel.x;
				}
				if self.ball.y < 30.0 || self.ball.y > size.height - 30.0 {
					self.vel.y = -self.vel.y;
				}
			}
		}

		// CPU pixels, uploaded every frame.
		let t = self.time as f32;
		for y in 0..64 {
			for x in 0..64 {
				let v = ((x as f32 / 6.0 + t).sin() + (y as f32 / 5.0 - t).cos()) * 0.25 + 0.5;
				self.pixels.set_pixel(
					x,
					y,
					Color::rgb((v * 120.0) as u8, (v * 220.0) as u8, (140.0 + v * 110.0) as u8),
				);
			}
		}
		self.texture.upload_dirty(&mut self.pixels).unwrap();

		let status = format!(
			"{} · {:.0} fps · {}x{} px · scale {:.2} · {} clicks",
			self.backend,
			ctx.fps(),
			ctx.size().width,
			ctx.size().height,
			ctx.scale_factor(),
			self.clicks
		);
		let canvas = ctx.canvas();
		let id = Affine::IDENTITY;
		canvas.clear(Color::rgb(24, 16, 38));
		canvas.fill(
			&rounded_rect(16.0, 16.0, size.width - 32.0, 96.0, 14.0),
			Color::rgb(80, 44, 140),
			id,
		);
		canvas.text(
			"purple in the browser",
			&TextStyle::new(30.0, Color::WHITE).bold(),
			id.translate(34, 28),
		);
		canvas.text(
			&status,
			&TextStyle::new(15.0, Color::rgb(225, 210, 250)),
			id.translate(36, 74),
		);
		canvas.draw_texture_with(
			&self.texture,
			id.translate(size.width - 176.0, size.height - 176.0).scale(2.5),
			ImageOptions::pixelated(),
		);
		canvas.stroke(
			&cubic(
				(20.0, size.height - 30.0),
				(200.0, 120.0),
				(size.width - 300.0, size.height),
				(size.width - 200.0, 150.0),
			),
			Color::rgb(230, 200, 255),
			&Stroke::new(3.0),
			id,
		);
		canvas.fill(&circle(self.ball.x, self.ball.y, 30.0), Color::rgb(255, 80, 140), id);
		if self.grey {
			canvas.apply_effect(&self.greyscale, &[]).unwrap();
		}
	}
}

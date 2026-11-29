//! Post-processing with effects.
//!
//! - The ripple effect is written in WESL (examples/shaders/ripple.wesl),
//!   importing purple's effect API and a helper module.
//! - The greyscale effect is plain WGSL, written inline.
//!
//! Click to move the ripple, G toggles greyscale, Space toggles the ripple.
//!
//!     cargo run --example effects --features wesl

use purple::prelude::*;

const GREYSCALE: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	let grey = dot(c.rgb, vec3f(0.299, 0.587, 0.114));
	return vec4f(vec3f(grey), c.a);
}";

fn main() {
	Purple::run(|app| {
		// Compile WESL to WGSL at runtime. A build.rs with
		// `CompileResult::write_artifact` works the same way, at compile time.
		let ripple_wgsl = purple::shader::wesl_compiler("examples/shaders")
			.compile_module(&"package::ripple".parse().unwrap())
			.unwrap_or_else(|e| panic!("{e}"))
			.to_string();
		let ripple = Effect::new(app.gpu(), &ripple_wgsl).unwrap_or_else(|e| panic!("{e}"));
		let greyscale = Effect::new(app.gpu(), GREYSCALE).unwrap();
		app.create_window(
			WindowConfig::new().with_title("purple: effects (click, G, Space)"),
			Demo {
				ripple,
				greyscale,
				time: 0.0,
				center: (0.5, 0.5),
				use_ripple: true,
				use_grey: false,
				frames: 0,
			},
		)
		.expect("could not open the window");
	})
	.unwrap();
}

struct Demo {
	ripple: Effect,
	greyscale: Effect,
	time: f32,
	center: (f32, f32),
	use_ripple: bool,
	use_grey: bool,
	frames: u64,
}

impl WindowHandler for Demo {
	fn frame(&mut self, ctx: &mut WindowContext) {
		self.frames += 1;
		if let Some(limit) = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
			.ok()
			.and_then(|v| v.parse::<u64>().ok())
			&& self.frames >= limit
		{
			println!("{} frames, last frame {:.1} fps", self.frames, ctx.fps());
			ctx.app().exit();
		}
		self.time += ctx.delta() as f32;
		let size = ctx.size().to_f64();
		let input = ctx.input();
		if input.mouse_button(MouseButton::Left).pressed
			&& let Some(m) = input.mouse()
		{
			self.center = ((m.x / size.width) as f32, (m.y / size.height) as f32);
			self.time = 0.0;
		}
		if input.key(KeyCode::KeyG).pressed {
			self.use_grey = !self.use_grey;
		}
		if input.key(KeyCode::Space).pressed {
			self.use_ripple = !self.use_ripple;
		}

		let canvas = ctx.canvas();
		let id = Affine::IDENTITY;
		canvas.clear(Color::rgb(30, 20, 50));
		for i in 0..12 {
			let x = size.width * (i as f64 + 0.5) / 12.0;
			let hue = i as u8 * 20;
			canvas.fill(
				&circle(x, size.height * 0.62, 28.0),
				Color::rgb(255 - hue, 90 + hue / 2, 160 + hue / 3),
				id,
			);
		}
		canvas.fill(
			&rounded_rect(40.0, 40.0, size.width - 80.0, 120.0, 20.0),
			Color::rgb(90, 50, 160),
			id,
		);
		canvas.text(
			"Effects run after drawing",
			&TextStyle::new(36.0, Color::WHITE).bold(),
			id.translate(70, 62),
		);
		canvas.text(
			"click to move the ripple · G greyscale · Space ripple",
			&TextStyle::new(18.0, Color::rgb(220, 205, 245)),
			id.translate(72, 112),
		);

		if self.use_ripple {
			let params: Vec<u8> = [self.time, 1.0, self.center.0, self.center.1]
				.iter()
				.flat_map(|v| v.to_le_bytes())
				.collect();
			canvas.apply_effect(&self.ripple, &params).unwrap();
		}
		if self.use_grey {
			canvas.apply_effect(&self.greyscale, &[]).unwrap();
		}
	}
}

//! purple in the browser. Build with wasm-pack and serve this folder:
//!
//!     wasm-pack build crates/purple-app/examples/web --target web
//!     python3 -m http.server 8000 --directory crates/purple-app/examples/web
//!
//! then open http://localhost:8000 (add `?webgl` to force the WebGL2 fallback).

use purple::prelude::*;
use purple::wgpu;

const GREYSCALE: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	return vec4f(vec3f(dot(c.rgb, vec3f(0.299, 0.587, 0.114))), c.a);
}";

/// `?webgl` in the page's URL forces the WebGL2 fallback.
fn gpu_options() -> GpuOptions {
	let force_webgl = web_sys::window()
		.and_then(|w| w.location().search().ok())
		.is_some_and(|query| query.contains("webgl"));
	if force_webgl {
		GpuOptions::default().force_webgl()
	} else {
		GpuOptions::default()
	}
}

/// Not called `main`, so `#[purple::main]` makes it the wasm start function
/// (it also logs panics to the console).
#[purple::main(gpu = gpu_options())]
pub fn start(app: &AppContext) -> purple::Result<()> {
	let backend = match app.gpu().backend() {
		Some(wgpu::Backend::BrowserWebGpu) => "WebGPU",
		Some(wgpu::Backend::Gl) => "WebGL2",
		_ => "unknown backend",
	};
	web_sys::console::log_1(&format!("purple: using {backend}").into());
	app.create_window(
		WindowConfig::new().with_canvas_id("main").with_size(720, 420),
		move |w| demo(w, backend),
	)?;
	// WebGL2 can only show one canvas; opening the second then fails
	// right here, and the page shows just the first.
	let second = app.create_window_inferred(
		WindowConfig::new().with_canvas_id("second").with_size(240, 240),
		second_canvas,
	);
	if let Err(e) = second {
		web_sys::console::log_1(&format!("purple: second canvas stays empty: {e}").into());
	}
	Ok(())
}

#[purple::window]
fn second_canvas(w: &mut WindowSetup) {
	#[state]
	let mut frames = 0u64;

	w.canvas.set_background(Color::rgb(28, 20, 44));
	let arc = w.scene.add(
		w.scene.root(),
		Path::fill(
			&circle_segment(120.0, 110.0, 80.0, 45.0, 0.0, 4.2),
			Color::rgb(255, 170, 60),
		),
	);
	let style = TextStyle::new(16.0, Color::WHITE)
		.with_max_width(240.0)
		.with_align(Alignment::Center);
	w.scene.add(
		w.scene.root(),
		Text::new(w.gpu().fonts(), "second canvas", &style).with_transform(Affine::IDENTITY.translate(0, 205)),
	);
	w.on.frame += move |ctx| {
		frames += 1;
		let spin = frames as f64 * 0.04;
		let segment = circle_segment(120.0, 110.0, 80.0, 45.0, spin, 4.2);
		ctx.scene[arc].set_shape(&segment);
	};
}

/// The demo window's state.
struct Demo {
	layer: Layer,
	ball: Point,
	vel: Vec2,
	time: f64,
	clicks: u32,
}

fn demo(w: &mut WindowSetup<Demo>, backend: &'static str) -> Demo {
	let greyscale = Effect::new(w.gpu(), GREYSCALE).unwrap();
	let mut pixels = PixelBuffer::new(64, 64);
	let texture = w.gpu().create_texture(64, 64).unwrap();

	// G toggles a greyscale effect on the drawing's group.
	w.on.key_down += move |s, ctx, key| {
		if key.key == Key::KeyG && !key.repeat {
			let effects = &mut ctx.scene[s.layer].effects;
			if effects.is_empty() {
				effects.push(LayerEffect::new(&greyscale, &()));
			} else {
				effects.clear();
			}
		}
	};
	w.on.mouse_down += |s, _, button| {
		if button == MouseButton::Left {
			s.clicks += 1;
		}
	};

	let layer = w.scene.immediate(w.scene.root());
	w.canvas.set_background(Color::rgb(24, 16, 38));
	w.on.frame += move |s, ctx| {
		let dt = ctx.delta().min(0.1);
		s.time += dt;
		let size = ctx.size().to_f64();

		// Ball bounces, or follows the mouse while it's over the canvas.
		match ctx.input.mouse() {
			Some(mouse) => s.ball = mouse,
			None => {
				let (b, v) = (&mut s.ball, &mut s.vel);
				*b += *v * dt;
				if b.x < 30.0 || b.x > size.width - 30.0 {
					v.x = -v.x;
				}
				if b.y < 30.0 || b.y > size.height - 30.0 {
					v.y = -v.y;
				}
			}
		}

		// CPU pixels, uploaded every frame.
		let t = s.time as f32;
		for y in 0..64 {
			for x in 0..64 {
				let v = ((x as f32 / 6.0 + t).sin() + (y as f32 / 5.0 - t).cos()) * 0.25 + 0.5;
				pixels.set_pixel(
					x,
					y,
					Color::rgb((v * 120.0) as u8, (v * 220.0) as u8, (140.0 + v * 110.0) as u8),
				);
			}
		}
		texture.upload_dirty(&mut pixels).unwrap();

		let status = format!(
			"{} · {:.0} fps · {}x{} px · scale {:.2} · {} clicks",
			backend,
			ctx.fps(),
			ctx.size().width,
			ctx.size().height,
			ctx.scale_factor(),
			s.clicks
		);
		let b = s.ball;
		let id = Affine::IDENTITY;
		// An immediate layer: it all moves or follows the size.
		let mut g = ctx.scene.draw(s.layer);
		g.fill(
			&rounded_rect(16.0, 16.0, size.width - 32.0, 96.0, 14.0),
			Color::rgb(80, 44, 140),
		);
		g.text(
			"purple in the browser",
			&TextStyle::new(30.0, Color::WHITE).bold(),
			id.translate(34, 28),
		);
		g.text(
			&status,
			&TextStyle::new(15.0, Color::rgb(225, 210, 250)),
			id.translate(36, 74),
		);
		g.image_with(
			&texture,
			id.translate(size.width - 176.0, size.height - 176.0).scale(2.5),
			ImageOptions::pixelated(),
		);
		g.stroke(
			&cubic(
				(20.0, size.height - 30.0),
				(200.0, 120.0),
				(size.width - 300.0, size.height),
				(size.width - 200.0, 150.0),
			),
			Color::rgb(230, 200, 255),
			&Stroke::new(3.0),
		);
		g.fill(&circle(b.x, b.y, 30.0), Color::rgb(255, 80, 140));
	};
	Demo {
		layer,
		ball: Point::new(200, 200),
		vel: Vec2::new(220, 160),
		time: 0.0,
		clicks: 0,
	}
}

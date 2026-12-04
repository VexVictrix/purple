//! Post-processing with effects.
//!
//! - The ripple effect is written in WESL (examples/shaders/ripple.wesl),
//!   importing purple's effect API and a helper module.
//!   It runs on the whole canvas, after rendering.
//! - The greyscale effect is plain WGSL, written inline. It runs on a scene
//!   group (the row of circles) as part of rendering.
//!
//! Click to move the ripple, G toggles greyscale, Space toggles the ripple.
//!
//!     cargo run -p purple-app --example effects --features wesl

use purple_app::prelude::*;

const GREYSCALE: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	let grey = dot(c.rgb, vec3f(0.299, 0.587, 0.114));
	return vec4f(vec3f(grey), c.a);
}";

/// The ripple's parameters, laid out like `Params` in ripple.wesl
/// (`RippleParams::wgsl()` would give that declaration).
#[derive(ShaderParams)]
struct RippleParams {
	time: f32,
	strength: f32,
	center: [f32; 2],
}

#[purple_app::main]
fn main(app: &AppContext) -> purple_app::Result<()> {
	app.create_window(
		WindowConfig::new().with_title("purple: effects (click, G, Space)"),
		|w| {
			// Compile WESL to WGSL at runtime. A build.rs with
			// `CompileResult::write_artifact` works the same way, at compile time.
			let ripple_wgsl = purple_app::shader::wesl_compiler(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/shaders"))
				.compile_module(&"package::ripple".parse().unwrap())
				.unwrap_or_else(|e| panic!("{e}"))
				.to_string();
			let ripple = Effect::new(w.gpu(), &ripple_wgsl).unwrap_or_else(|e| panic!("{e}"));
			let greyscale = Effect::new(w.gpu(), GREYSCALE).unwrap();

			let time = w.var(0.0f32);
			let center = w.var([0.5f32, 0.5]);
			let use_ripple = w.var(true);
			let use_grey = w.var(false);
			let frames = w.var(0u64);

			// Clicks move the ripple.
			w.on.mouse_down += move |ctx, button| {
				if button == MouseButton::Left
					&& let Some(m) = ctx.input.mouse()
				{
					let size = ctx.size().to_f64();
					ctx[center] = [(m.x / size.width) as f32, (m.y / size.height) as f32];
					ctx[time] = 0.0;
				}
			};
			w.on.key_down += move |ctx, key| match key.key {
				Key::KeyG if !key.repeat => ctx[use_grey] = !ctx[use_grey],
				Key::Space if !key.repeat => ctx[use_ripple] = !ctx[use_ripple],
				_ => {}
			};

			let layer = w.scene.immediate(w.scene.root());
			w.on.frame += move |ctx| {
				exit_after_frames(ctx, frames);
				ctx[time] += ctx.delta() as f32;
				let size = ctx.size().to_f64();
				// An immediate layer: redrawn every frame, since it follows the size.
				let mut g = ctx.scene.draw(layer);
				let id = Affine::IDENTITY;
				// A group effect: everything drawn in the group goes through it.
				let mut circles = Group::new();
				if ctx.vars[use_grey] {
					circles = circles.with_effect(&greyscale, &());
				}
				g.group(circles, |g| {
					for i in 0..12 {
						let x = size.width * (i as f64 + 0.5) / 12.0;
						let hue = i as u8 * 20;
						g.fill(
							&circle(x, size.height * 0.62, 28.0),
							Color::rgb(255 - hue, 90 + hue / 2, 160 + hue / 3),
						);
					}
				});
				g.fill(
					&rounded_rect(40.0, 40.0, size.width - 80.0, 120.0, 20.0),
					Color::rgb(90, 50, 160),
				);
				g.text(
					"Effects on canvases and groups",
					&TextStyle::new(36.0, Color::WHITE).bold(),
					id.translate(70, 62),
				);
				g.text(
					"click to move the ripple · G greyscale circles · Space ripple",
					&TextStyle::new(18.0, Color::rgb(220, 205, 245)),
					id.translate(72, 112),
				);
				drop(g);

				// Render now, so the ripple can run on the pixels. The window
				// then shows the canvas as the effect left it.
				ctx.canvas.set_background(Color::rgb(30, 20, 50));
				ctx.canvas.render(ctx.scene).unwrap();
				if ctx.vars[use_ripple] {
					let params = RippleParams {
						time: ctx.vars[time],
						strength: 1.0,
						center: ctx.vars[center],
					};
					ctx.canvas.apply_effect(&ripple, &params).unwrap();
				}
			};
		},
	)?;
	Ok(())
}

/// With `PURPLE_EXIT_AFTER_FRAMES=n`, quit after n frames (for testing).
fn exit_after_frames(ctx: &mut WindowContext, frames: Var<u64>) {
	ctx[frames] += 1;
	if let Some(limit) = std::env::var("PURPLE_EXIT_AFTER_FRAMES")
		.ok()
		.and_then(|v| v.parse::<u64>().ok())
		&& ctx[frames] >= limit
	{
		println!("{} frames, last frame {:.1} fps", ctx[frames], ctx.fps());
		ctx.app().exit();
	}
}

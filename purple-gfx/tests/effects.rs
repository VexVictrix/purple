//! Effects and custom passes, checked by reading pixels back.
#![cfg(not(all(target_family = "wasm", target_os = "unknown")))]

use purple_gfx::prelude::*;
use purple_gfx::wgpu;

fn gpu() -> Gpu {
	Gpu::new_blocking().expect("these tests need a GPU adapter")
}

fn read(canvas: &mut Canvas) -> PixelBuffer {
	pollster::block_on(canvas.read_pixels()).unwrap()
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
	values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

const INVERT: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	return vec4f(c.a - c.rgb, c.a);
}";

#[test]
fn invert_in_place() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let mut canvas = gpu.create_canvas(16, 16).unwrap();
	canvas.clear(Color::RED).unwrap();
	canvas.apply_effect(&invert, &[]).unwrap();
	assert_eq!(read(&mut canvas).pixel(8, 8), Some([0, 255, 255, 255]));
}

#[test]
fn effects_keep_drawing_order() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let mut canvas = gpu.create_canvas(32, 16).unwrap();
	let mut scene = Scene::new();
	scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 16.0, 16.0), Color::RED));
	canvas.set_background(Color::BLACK);
	canvas.render(&scene).unwrap();
	canvas.apply_effect(&invert, &[]).unwrap(); // red -> cyan, black -> white
	// Drawn over the result: untouched by the effect.
	let mut after = Scene::new();
	after.add(after.root(), Path::fill(&rect(16.0, 0.0, 16.0, 16.0), Color::BLUE));
	canvas.set_background(None);
	canvas.render(&after).unwrap();
	let px = read(&mut canvas);
	assert_eq!(px.pixel(8, 8), Some([0, 255, 255, 255]));
	assert_eq!(px.pixel(24, 8), Some([0, 0, 255, 255]));
}

#[test]
fn params_reach_the_shader() {
	let gpu = gpu();
	let fill = Effect::new(
		&gpu,
		"struct Params { color: vec4f }
		@group(1) @binding(0) var<uniform> params: Params;
		fn effect(uv: vec2f, pixel: vec2f) -> vec4f { return params.color; }",
	)
	.unwrap();
	let mut canvas = gpu.create_canvas(8, 8).unwrap();
	canvas.apply_effect(&fill, &f32_bytes(&[0.0, 0.0, 1.0, 1.0])).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([0, 0, 255, 255]));
	canvas.apply_effect(&fill, &f32_bytes(&[0.0, 1.0, 0.0, 1.0])).unwrap();
	assert_eq!(
		read(&mut canvas).pixel(4, 4),
		Some([0, 255, 0, 255]),
		"buffers are rewritten each call"
	);
}

#[test]
fn uv_and_pixel_coordinates() {
	let gpu = gpu();
	let coords = Effect::new(
		&gpu,
		"fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
			return vec4f(uv.x, pixel.y / target_size().y, 0.0, 1.0);
		}",
	)
	.unwrap();
	let mut canvas = gpu.create_canvas(256, 256).unwrap();
	canvas.apply_effect(&coords, &[]).unwrap();
	let px = read(&mut canvas);
	let [r, g, ..] = px.pixel(0, 255).unwrap();
	assert!(r <= 1 && g >= 254, "bottom-left: {r},{g}");
	let [r, g, ..] = px.pixel(255, 0).unwrap();
	assert!(r >= 254 && g <= 1, "top-right: {r},{g}");
	let [r, g, ..] = px.pixel(128, 64).unwrap();
	assert!(
		(r as i32 - 128).abs() <= 1 && (g as i32 - 64).abs() <= 1,
		"middle: {r},{g}"
	);
}

#[test]
fn draw_effect_scales_a_smaller_source() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(2, 2);
	buf.set_pixel(0, 0, Color::RED);
	buf.set_pixel(1, 0, Color::GREEN);
	buf.set_pixel(0, 1, Color::BLUE);
	buf.set_pixel(1, 1, Color::WHITE);
	let tex = Texture::from_pixels(&gpu, &buf).unwrap();
	let copy = Effect::with_filter(
		&gpu,
		"fn effect(uv: vec2f, pixel: vec2f) -> vec4f { return source_sample(uv); }",
		EffectFilter::Nearest,
	)
	.unwrap();
	let mut canvas = gpu.create_canvas(40, 40).unwrap();
	canvas.draw_effect(&copy, &tex, &[]).unwrap();
	let px = read(&mut canvas);
	assert_eq!(px.pixel(5, 5), Some([255, 0, 0, 255]));
	assert_eq!(px.pixel(35, 5), Some([0, 255, 0, 255]));
	assert_eq!(px.pixel(5, 35), Some([0, 0, 255, 255]));
	assert_eq!(px.pixel(35, 35), Some([255, 255, 255, 255]));
}

#[test]
fn custom_pass_writes_the_canvas() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(16, 16).unwrap();
	canvas.clear(Color::RED).unwrap();
	canvas
		.custom_pass(|pass| {
			let _ = pass.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
				label: None,
				color_attachments: &[Some(wgpu::RenderPassColorAttachment {
					view: pass.target,
					depth_slice: None,
					resolve_target: None,
					ops: wgpu::Operations {
						load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
						store: wgpu::StoreOp::Store,
					},
				})],
				depth_stencil_attachment: None,
				timestamp_writes: None,
				occlusion_query_set: None,
				multiview_mask: None,
			});
		})
		.unwrap();
	assert_eq!(read(&mut canvas).pixel(8, 8), Some([0, 255, 0, 255]));
}

#[test]
fn shader_mistakes_are_errors_not_panics() {
	let gpu = gpu();
	let err = Effect::new(&gpu, "fn effect(uv: vec2f, pixel: vec2f) -> vec4f { return nope; }")
		.err()
		.expect("unknown identifier should fail");
	assert!(err.to_string().contains("nope"), "{err}");
	assert!(Effect::new(&gpu, "fn something_else() {}").is_err(), "missing effect()");
	assert!(Effect::new(&gpu, "fn effect(uv: vec2f, pixel: vec2f) -> vec4f { return 1.0; }").is_err());
}

#[cfg(feature = "wesl")]
#[test]
fn wesl_effects_import_purples_api() {
	let gpu = gpu();
	let wgsl = purple_gfx::shader::wesl_compiler("tests/shaders")
		.compile_module(&"package::invert".parse().unwrap())
		.unwrap_or_else(|e| panic!("{e}"))
		.to_string();
	let invert = Effect::new(&gpu, &wgsl).unwrap_or_else(|e| panic!("{e}"));
	let mut canvas = gpu.create_canvas(8, 8).unwrap();
	canvas.clear(Color::RED).unwrap();
	canvas.apply_effect(&invert, &[]).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([0, 255, 255, 255]));
}

/// A derived `ShaderParams` struct and its generated WGSL, checked by a real
/// shader: every field is read back as a channel, so a layout mismatch
/// between purple and WGSL shows up as wrong pixels (or a rejected shader).
#[cfg(feature = "macros")]
#[test]
fn derived_shader_params_match_wgsl() {
	#[derive(ShaderParams)]
	struct Inner {
		tint: Color,
	}
	#[derive(ShaderParams)]
	struct Small {
		a: f32,
	}
	#[derive(ShaderParams)]
	struct Params {
		mix: f32,
		offset: Vec2,
		flags: [u32; 3],
		on: bool,
		inner: Inner,
		small: Small,
		last: f32,
	}

	let params = Params {
		mix: 0.2,
		offset: Vec2::new(0.0, 0.4),
		flags: [0, 0, 102],
		on: true,
		inner: Inner {
			tint: Color::rgb(0, 153, 0),
		},
		small: Small { a: 0.8 },
		last: 0.2,
	};
	let declare = format!("{}@group(1) @binding(0) var<uniform> params: Params;\n", Params::wgsl());
	let first = format!(
		"{declare}fn effect(uv: vec2f, pixel: vec2f) -> vec4f {{
			return vec4f(params.mix, f32(params.flags.z) / 255.0, select(0.0, params.small.a, params.on == 1u), 1.0);
		}}"
	);
	let second = format!(
		"{declare}fn effect(uv: vec2f, pixel: vec2f) -> vec4f {{
			return vec4f(params.inner.tint.g, params.offset.y, params.last, 1.0);
		}}"
	);

	let gpu = gpu();
	let mut canvas = gpu.create_canvas(4, 4).unwrap();
	canvas
		.apply_effect(&Effect::new(&gpu, &first).unwrap_or_else(|e| panic!("{e}")), &params)
		.unwrap();
	assert_eq!(read(&mut canvas).pixel(1, 1), Some([51, 102, 204, 255]));
	canvas
		.apply_effect(&Effect::new(&gpu, &second).unwrap_or_else(|e| panic!("{e}")), &params)
		.unwrap();
	assert_eq!(read(&mut canvas).pixel(1, 1), Some([153, 102, 51, 255]));
}

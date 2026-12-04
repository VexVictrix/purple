//! Canvases that use only part of their texture after a resize.
#![cfg(not(all(target_family = "wasm", target_os = "unknown")))]

use purple_gfx::prelude::*;

fn gpu() -> Gpu {
	Gpu::new_blocking().expect("these tests need a GPU adapter")
}

fn read(canvas: &mut Canvas) -> PixelBuffer {
	pollster::block_on(canvas.read_pixels()).unwrap()
}

#[test]
fn shrinking_reuses_the_texture_and_clears_it() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(256, 256).unwrap();
	canvas.clear(Color::RED).unwrap();
	let id = canvas.texture().id();
	canvas.resize(200, 150).unwrap();
	assert_eq!(canvas.texture().id(), id, "no new texture");
	assert_eq!(canvas.size(), Dimensions::new(200, 150));
	assert_eq!(canvas.texture().extent(), Dimensions::new(256, 256));
	let px = read(&mut canvas);
	assert_eq!(px.size(), Dimensions::new(200, 150));
	assert_eq!(px.pixel(199, 149), Some([0, 0, 0, 0]), "transparent after resize");
}

#[test]
fn growing_past_the_texture_reallocates_in_steps() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(100, 100).unwrap();
	let id = canvas.texture().id();
	canvas.resize(300, 90).unwrap();
	assert_ne!(canvas.texture().id(), id);
	assert_eq!(canvas.texture().extent(), Dimensions::new(512, 256));
	// Growing again within that needs no new texture.
	let id = canvas.texture().id();
	canvas.resize(500, 250).unwrap();
	assert_eq!(canvas.texture().id(), id);
	// Shrinking to a small corner of it gives the memory back.
	canvas.resize(50, 50).unwrap();
	assert_ne!(canvas.texture().id(), id);
	assert_eq!(canvas.texture().extent(), Dimensions::new(256, 256));
}

#[test]
fn drawing_a_partial_canvas_samples_only_its_part() {
	let gpu = gpu();
	let mut source = gpu.create_canvas(256, 256).unwrap();
	source.resize(100, 50).unwrap();
	source.clear(Color::BLUE).unwrap();
	let mut target = gpu.create_canvas(256, 256).unwrap();
	// Scaled up with smooth sampling: the edges must clamp to the canvas's
	// own last pixels, not blend in the unused rest of its texture.
	let mut scene = Scene::new();
	scene.add(
		scene.root(),
		Image::new(source.texture()).with_transform(Affine::IDENTITY.scale(2.0)),
	);
	target.set_background(Color::BLACK);
	target.render(&scene).unwrap();
	let px = read(&mut target);
	assert_eq!(px.pixel(199, 99), Some([0, 0, 255, 255]));
	assert_eq!(px.pixel(210, 110), Some([0, 0, 0, 255]), "outside: untouched");
}

#[test]
fn effects_span_only_the_part_in_use() {
	let gpu = gpu();
	let coords = Effect::new(
		&gpu,
		"fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
			return vec4f(uv.x, uv.y, 0.0, 1.0);
		}",
	)
	.unwrap();
	let mut canvas = gpu.create_canvas(256, 256).unwrap();
	canvas.resize(200, 100).unwrap();
	canvas.apply_effect(&coords, &[]).unwrap();
	let px = read(&mut canvas);
	let [r, g, ..] = px.pixel(199, 99).unwrap();
	assert!(r >= 253 && g >= 253, "bottom-right: {r},{g}");

	// Reading a partial source: its right edge stays its own color.
	let copy = Effect::new(
		&gpu,
		"fn effect(uv: vec2f, pixel: vec2f) -> vec4f { return source_sample(uv); }",
	)
	.unwrap();
	canvas.clear(Color::GREEN).unwrap();
	canvas.apply_effect(&copy, &[]).unwrap();
	assert_eq!(read(&mut canvas).pixel(199, 50), Some([0, 255, 0, 255]));
}

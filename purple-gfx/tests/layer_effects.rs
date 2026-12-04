//! Effects on scene groups (effect layers), checked by reading pixels back.
#![cfg(not(all(target_family = "wasm", target_os = "unknown")))]

use purple_gfx::prelude::*;

fn gpu() -> Gpu {
	Gpu::new_blocking().expect("these tests need a GPU adapter")
}

fn read(canvas: &mut Canvas) -> PixelBuffer {
	pollster::block_on(canvas.read_pixels()).unwrap()
}

const INVERT: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let c = source_sample(uv);
	return vec4f(c.a - c.rgb, c.a);
}";

/// Paints the whole layer: shows how big it is.
const FILL_GREEN: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f { return vec4f(0.0, 1.0, 0.0, 1.0); }";

/// Spreads alpha: each pixel takes the brightest within 4 pixels.
const SPREAD: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	var best = vec4f(0.0);
	for (var y = -4; y <= 4; y++) {
		for (var x = -4; x <= 4; x++) {
			let c = source_sample((pixel + vec2f(f32(x), f32(y))) / target_size());
			if c.a > best.a { best = c; }
		}
	}
	return best;
}";

#[test]
fn an_effect_applies_to_its_group_only() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let mut canvas = gpu.create_canvas(48, 16).unwrap();
	canvas.set_background(Color::BLACK);
	let mut scene = Scene::new();
	let g = scene.add(scene.root(), Group::new().with_effect(&invert, &()));
	scene.add(g, Path::fill(&rect(0.0, 0.0, 16.0, 16.0), Color::RED));
	scene.add(scene.root(), Path::fill(&rect(16.0, 0.0, 16.0, 16.0), Color::RED));
	canvas.render(&scene).unwrap();
	let px = read(&mut canvas);
	assert_eq!(px.pixel(8, 8), Some([0, 255, 255, 255]), "inverted");
	assert_eq!(px.pixel(24, 8), Some([255, 0, 0, 255]), "outside the group");
	assert_eq!(px.pixel(40, 8), Some([0, 0, 0, 255]), "background untouched");
}

#[test]
fn nested_effects_run_innermost_first() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let fill = Effect::new(&gpu, FILL_GREEN).unwrap();
	let mut canvas = gpu.create_canvas(32, 16).unwrap();
	let mut scene = Scene::new();
	// Inverting twice gives the content back.
	let outer = scene.add(scene.root(), Group::new().with_effect(&invert, &()));
	let inner = scene.add(outer, Group::new().with_effect(&invert, &()));
	scene.add(inner, Path::fill(&rect(0.0, 0.0, 16.0, 16.0), Color::RED));
	// Green first, then inverted: magenta.
	let outer = scene.add(scene.root(), Group::new().with_effect(&invert, &()));
	let inner = scene.add(outer, Group::new().with_effect(&fill, &()));
	scene.add(inner, Path::fill(&rect(16.0, 0.0, 16.0, 16.0), Color::BLUE));
	canvas.render(&scene).unwrap();
	let px = read(&mut canvas);
	assert_eq!(px.pixel(8, 8), Some([255, 0, 0, 255]));
	assert_eq!(px.pixel(24, 8), Some([255, 0, 255, 255]));
}

#[test]
fn several_effects_on_one_group_chain() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let fill = Effect::new(&gpu, FILL_GREEN).unwrap();
	let mut canvas = gpu.create_canvas(16, 16).unwrap();
	let mut scene = Scene::new();
	let g = scene.add(
		scene.root(),
		Group::new().with_effect(&fill, &()).with_effect(&invert, &()),
	);
	scene.add(g, Path::fill(&rect(0.0, 0.0, 16.0, 16.0), Color::RED));
	canvas.render(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(8, 8), Some([255, 0, 255, 255]));
}

#[test]
fn reach_sizes_the_layer() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(64, 64).unwrap();
	canvas.set_background(Color::BLACK);
	let check = |canvas: &mut Canvas, reach: Reach| {
		let fill = Effect::new(&gpu, FILL_GREEN).unwrap().with_reach(reach);
		let mut scene = Scene::new();
		let g = scene.add(scene.root(), Group::new().with_effect(&fill, &()));
		scene.add(g, Path::fill(&rect(20.0, 20.0, 10.0, 10.0), Color::RED));
		canvas.render(&scene).unwrap();
		read(canvas)
	};
	const GREEN: Option<[u8; 4]> = Some([0, 255, 0, 255]);
	const BLACK: Option<[u8; 4]> = Some([0, 0, 0, 255]);

	let px = check(&mut canvas, Reach::Local(0));
	assert_eq!(px.pixel(25, 25), GREEN);
	assert_eq!(px.pixel(18, 25), BLACK, "no margin");

	let px = check(&mut canvas, Reach::Local(5));
	assert_eq!(px.pixel(16, 25), GREEN, "within the margin");
	assert_eq!(px.pixel(25, 34), GREEN, "within the margin");
	assert_eq!(px.pixel(13, 25), BLACK, "past the margin");

	let px = check(&mut canvas, Reach::Global);
	assert_eq!(px.pixel(0, 0), GREEN, "everywhere");
	assert_eq!(px.pixel(63, 63), GREEN, "everywhere");
}

#[test]
fn layer_origin_and_scale_reach_the_shader() {
	let gpu = gpu();
	let place = Effect::new(
		&gpu,
		"fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
			return vec4f(layer_origin() / 255.0, scale() / 4.0, 1.0);
		}",
	)
	.unwrap();
	let mut canvas = gpu.create_canvas(64, 64).unwrap();
	let mut scene = Scene::new();
	let g = scene.add(
		scene.root(),
		Group::new()
			.with_effect(&place, &())
			.with_transform(Affine::IDENTITY.translate(10, 20).scale(2)),
	);
	scene.add(g, Path::fill(&rect(0.0, 0.0, 8.0, 8.0), Color::RED));
	canvas.render(&scene).unwrap();
	let [r, g, b, a] = read(&mut canvas).pixel(15, 25).unwrap();
	assert!(r == 10 && g == 20 && (127..=128).contains(&b) && a == 255, "{r},{g},{b},{a}");
}

#[test]
fn group_clip_and_opacity_apply_to_the_result() {
	let gpu = gpu();
	let fill = Effect::new(&gpu, FILL_GREEN).unwrap().with_reach(Reach::Global);
	let mut canvas = gpu.create_canvas(32, 32).unwrap();
	canvas.set_background(Color::BLACK);
	let mut scene = Scene::new();
	let g = scene.add(
		scene.root(),
		Group::new()
			.with_effect(&fill, &())
			.with_clip(&rect(0.0, 0.0, 16.0, 32.0))
			.with_opacity(0.5),
	);
	scene.add(g, Path::fill(&rect(4.0, 4.0, 4.0, 4.0), Color::RED));
	canvas.render(&scene).unwrap();
	let px = read(&mut canvas);
	let [r, g, b, a] = px.pixel(8, 24).unwrap();
	assert!(r == 0 && (g as i32 - 128).abs() <= 2 && b == 0 && a == 255, "{r},{g},{b},{a}");
	assert_eq!(px.pixel(24, 24), Some([0, 0, 0, 255]), "clipped");
}

#[test]
fn damage_spreads_by_reach() {
	let gpu = gpu();
	let spread = Effect::new(&gpu, SPREAD).unwrap().with_reach(Reach::Local(4));
	let mut scene = Scene::new();
	let g = scene.add(scene.root(), Group::new().with_effect(&spread, &()));
	let a = scene.add(g, Path::fill(&rect(20.0, 20.0, 10.0, 10.0), Color::RED));
	let v = scene.version();
	scene[a].paint = Color::BLUE.into();
	let region = scene.damage_since(v, Affine::IDENTITY).unwrap();
	assert_eq!(region.rects(), [Rect::new(15.0, 15.0, 35.0, 35.0)], "1px slack + 4px reach");

	let global = Effect::new(&gpu, FILL_GREEN).unwrap().with_reach(Reach::Global);
	scene[g].effects.push(LayerEffect::new(&global, &()));
	let v = scene.version();
	scene[a].paint = Color::RED.into();
	assert!(scene.damage_since(v, Affine::IDENTITY).is_none(), "global: everything");
}

#[test]
fn immediate_damage_spreads_by_reach() {
	let gpu = gpu();
	let spread = Effect::new(&gpu, SPREAD).unwrap().with_reach(Reach::Local(4));
	let mut scene = Scene::new();
	let layer = scene.immediate(scene.root());
	let build = |scene: &mut Scene, color: Color| {
		let mut g = scene.draw(layer);
		g.group(Group::new().with_effect(&spread, &()), |g| {
			g.keyed(1, |g| g.fill(&rect(20.0, 20.0, 10.0, 10.0), color));
		});
		g.keyed(2, |g| g.fill(&rect(60.0, 20.0, 10.0, 10.0), Color::RED));
	};
	build(&mut scene, Color::RED);
	let v = scene.version();
	build(&mut scene, Color::BLUE);
	let region = scene.damage_since(v, Affine::IDENTITY).unwrap();
	assert_eq!(region.rects(), [Rect::new(15.0, 15.0, 35.0, 35.0)]);
}

/// Partial redraws of a scene with effect layers match full redraws.
#[test]
fn partial_redraw_with_effects_matches_full() {
	let gpu = gpu();
	let spread = Effect::new(&gpu, SPREAD).unwrap().with_reach(Reach::Local(4));
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let mut scene = Scene::new();
	let g = scene.add(scene.root(), Group::new().with_effect(&spread, &()));
	let moving = scene.add(g, Path::fill(&rect(10.0, 10.0, 12.0, 12.0), Color::RED));
	scene.add(g, Path::fill(&rect(70.0, 70.0, 12.0, 12.0), Color::GREEN));
	let inner = scene.add(g, Group::new().with_effect(&invert, &()));
	let inner_rect = scene.add(inner, Path::fill(&rect(40.0, 10.0, 10.0, 10.0), Color::BLUE));
	scene.add(scene.root(), Path::fill(&rect(0.0, 90.0, 100.0, 10.0), Color::WHITE));

	let mut canvas = gpu.create_canvas(100, 100).unwrap();
	canvas.set_background(Color::BLACK);
	canvas.render(&scene).unwrap();
	for step in 1..6 {
		scene[moving].transform = Affine::IDENTITY.translate(step * 9, step * 5);
		if step % 2 == 0 {
			scene[inner_rect].paint = Color::rgb(step as u8 * 40, 128, 50).into();
		}
		let redrawn = canvas.render(&scene).unwrap();
		assert!(!redrawn.covers(canvas.size()), "step {step}: partial");
		let mut full = gpu.create_canvas(100, 100).unwrap();
		full.set_background(Color::BLACK);
		full.render(&scene).unwrap();
		let (a, b) = (read(&mut canvas), read(&mut full));
		for y in 0..100 {
			for x in 0..100 {
				assert_eq!(a.pixel(x, y), b.pixel(x, y), "step {step} at {x},{y}");
			}
		}
	}
}

#[test]
fn unchanged_layers_are_kept_between_renders() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let mut pixels = PixelBuffer::new(8, 8);
	pixels.fill(Color::RED);
	let texture = Texture::from_pixels(&gpu, &pixels).unwrap();
	let mut scene = Scene::new();
	let g = scene.add(scene.root(), Group::new().with_effect(&invert, &()));
	let image = scene.add(g, Image::new(&texture));
	let mut canvas = gpu.create_canvas(16, 16).unwrap();
	canvas.render(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([0, 255, 255, 255]));

	// New pixels the scene can't see: a full render still shows the kept layer.
	pixels.fill(Color::BLUE);
	texture.upload(&pixels).unwrap();
	canvas.render_full(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([0, 255, 255, 255]), "kept");

	// Touching the node re-renders it.
	scene.touch(image);
	canvas.render(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([255, 255, 0, 255]), "touched");

	// So does invalidating where it is, and the whole layer is redrawn.
	pixels.fill(Color::GREEN);
	texture.upload(&pixels).unwrap();
	scene.invalidate(rect(0.0, 0.0, 1.0, 1.0));
	let region = canvas.render(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([255, 0, 255, 255]), "invalidated");
	assert_eq!(region.rects(), [Rect::new(0.0, 0.0, 8.0, 8.0)]);
}

#[test]
fn a_moved_or_changed_layer_is_rendered_again() {
	let gpu = gpu();
	let invert = Effect::new(&gpu, INVERT).unwrap();
	let mut scene = Scene::new();
	let g = scene.add(scene.root(), Group::new().with_effect(&invert, &()));
	let r = scene.add(g, Path::fill(&rect(0.0, 0.0, 8.0, 8.0), Color::RED));
	let mut canvas = gpu.create_canvas(32, 16).unwrap();
	canvas.set_background(Color::BLACK);
	canvas.render(&scene).unwrap();
	scene[g].transform = Affine::IDENTITY.translate(16, 0);
	canvas.render(&scene).unwrap();
	let px = read(&mut canvas);
	assert_eq!(px.pixel(4, 4), Some([0, 0, 0, 255]));
	assert_eq!(px.pixel(20, 4), Some([0, 255, 255, 255]));
	scene[r].paint = Color::BLUE.into();
	canvas.render(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(20, 4), Some([255, 255, 0, 255]));
	// A view change too.
	canvas.set_view(Affine::IDENTITY.translate(-16, 0));
	canvas.render(&scene).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([255, 255, 0, 255]));
}

/// Canvas positions as colors: shows where a layer thinks its pixels are.
const WHERE: &str = "
fn effect(uv: vec2f, pixel: vec2f) -> vec4f {
	let at = layer_origin() + pixel / resolution();
	let c = source_sample(uv);
	return vec4f(fract(at / 64.0), 0.0, 1.0) * select(0.5, 1.0, c.a > 0.0);
}";

#[test]
fn a_tiled_export_matches_one_render() {
	let gpu = gpu();
	let spread = Effect::new(&gpu, SPREAD).unwrap().with_reach(Reach::Local(4));
	let place = Effect::new(&gpu, WHERE).unwrap().with_reach(Reach::Global);
	let mut scene = Scene::new();
	let g = scene.add(scene.root(), Group::new().with_effect(&spread, &()));
	for i in 0..6 {
		let x = i as f64 * 33.0;
		scene.add(g, Path::fill(&circle(x + 10.0, 40.0 + x / 3.0, 12.0), Color::rgb(200, 40 * i as u8, 90)));
	}
	let global = scene.add(scene.root(), Group::new().with_effect(&place, &()));
	scene.add(global, Path::fill(&rect(60.0, 100.0, 70.0, 30.0), Color::WHITE));
	scene.add(scene.root(), Path::stroke(&rect(5.5, 5.5, 189.0, 139.0), Color::WHITE, Stroke::new(1.0)));

	let mut whole = gpu.create_canvas(200, 150).unwrap();
	whole.set_background(Color::BLACK);
	whole.render(&scene).unwrap();
	let expected = read(&mut whole);

	let mut tiles = gpu.create_canvas(64, 48).unwrap();
	tiles.set_background(Color::BLACK);
	let got = pollster::block_on(tiles.export(&scene, 200, 150)).unwrap();
	assert_eq!((got.width(), got.height()), (200, 150));
	for y in 0..150 {
		for x in 0..200 {
			let (a, b) = (got.pixel(x, y).unwrap(), expected.pixel(x, y).unwrap());
			let close = a.iter().zip(b).all(|(a, b)| (*a as i32 - b as i32).abs() <= 1);
			assert!(close, "at {x},{y}: {a:?} vs {b:?}");
		}
	}
	// The canvas works as before afterwards.
	tiles.render(&scene).unwrap();
	assert_eq!(read(&mut tiles).pixel(6, 20), expected.pixel(6, 20));
}

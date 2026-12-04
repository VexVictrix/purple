//! Headless GPU tests: render scenes, read the pixels back, check them.
//! Needs a GPU adapter (a software one like llvmpipe works).
#![cfg(not(all(target_family = "wasm", target_os = "unknown")))]

use purple_gfx::prelude::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

fn gpu() -> Gpu {
	Gpu::new_blocking().expect("these tests need a GPU adapter")
}

fn read(canvas: &Canvas) -> PixelBuffer {
	pollster::block_on(canvas.read_pixels()).unwrap()
}

/// Render `scene` over `background` and read it back.
fn render(canvas: &mut Canvas, background: Color, scene: &Scene) -> PixelBuffer {
	canvas.set_background(background);
	canvas.render(scene).unwrap();
	read(canvas)
}

#[test]
fn canvases_on_separate_render_cores_draw_from_threads() {
	let gpu = gpu();
	let handles: Vec<_> = (0..3)
		.map(|_| {
			let core = gpu.create_render_core();
			let fonts = gpu.fonts().clone();
			std::thread::spawn(move || {
				let mut canvas = core.create_canvas(16, 16).unwrap();
				// Shapes text on this thread and caches glyphs in this core.
				let mut scene = Scene::new();
				scene.add(scene.root(), Text::new(&fonts, "a", &TextStyle::new(8.0, Color::BLACK)));
				let pixels = render(&mut canvas, Color::WHITE, &scene);
				assert_eq!(pixels.pixel(15, 15), Some(WHITE));
			})
		})
		.collect();
	for handle in handles {
		handle.join().unwrap();
	}
}

#[test]
fn gpu_handles_are_send_and_sync() {
	fn send_sync<T: Send + Sync>() {}
	fn send<T: Send>() {}
	send_sync::<Gpu>();
	send_sync::<Texture>();
	send_sync::<RenderCore>();
	send::<Canvas>();
	send_sync::<Scene>();
}

#[test]
fn new_canvas_is_transparent() {
	let canvas = gpu().create_canvas(8, 8).unwrap();
	assert_eq!(read(&canvas).pixel(4, 4), Some([0, 0, 0, 0]));
}

#[test]
fn background_then_fill() {
	let mut canvas = gpu().create_canvas(64, 64).unwrap();
	let mut scene = Scene::new();
	scene.add(scene.root(), Path::fill(&rect(16.0, 16.0, 32.0, 32.0), Color::RED));
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(2, 2), Some(BLACK));
	assert_eq!(px.pixel(32, 32), Some(RED));
	assert_eq!(px.pixel(60, 60), Some(BLACK));
}

#[test]
fn changing_a_node_changes_the_next_render() {
	let mut canvas = gpu().create_canvas(32, 32).unwrap();
	let mut scene = Scene::new();
	let square = scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 16.0, 32.0), Color::RED));
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(4, 16), Some(RED));

	scene[square].paint = Color::BLUE.into();
	scene[square].transform = Affine::IDENTITY.translate(16, 0);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(4, 16), Some(BLACK), "old place cleared");
	assert_eq!(px.pixel(28, 16), Some(BLUE));

	scene.remove(square);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(28, 16), Some(BLACK));
}

#[test]
fn no_background_draws_over_the_pixels() {
	let mut canvas = gpu().create_canvas(32, 32).unwrap();
	canvas.clear(Color::BLACK).unwrap();
	let mut scene = Scene::new();
	scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 16.0, 32.0), Color::RED));
	canvas.set_background(None);
	canvas.render(&scene).unwrap();
	let px = read(&canvas);
	assert_eq!(px.pixel(4, 16), Some(RED));
	assert_eq!(px.pixel(28, 16), Some(BLACK), "existing pixels kept");

	canvas.clear(Color::WHITE).unwrap();
	assert_eq!(read(&canvas).pixel(4, 16), Some(WHITE));
}

#[test]
fn transforms_compose_through_groups_and_the_view() {
	let mut canvas = gpu().create_canvas(64, 64).unwrap();
	let mut scene = Scene::new();
	let group = scene.add(scene.root(), Group::new().with_transform(Affine::IDENTITY.translate(10, 10)));
	scene.add(
		group,
		Path::fill(&rect(0.0, 0.0, 4.0, 4.0), Color::GREEN).with_transform(Affine::IDENTITY.translate(6, 6)),
	);
	// Node at 16..20; the view doubles it to 32..40.
	canvas.set_view(Affine::IDENTITY.scale(2));
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(20, 20), Some(BLACK));
	assert_eq!(px.pixel(36, 36), Some(GREEN));
}

#[test]
fn group_opacity_clip_and_visibility() {
	let mut canvas = gpu().create_canvas(32, 32).unwrap();
	let mut scene = Scene::new();
	let faded = scene.add(scene.root(), Group::new().with_opacity(0.5));
	scene.add(faded, Path::fill(&rect(0.0, 0.0, 16.0, 16.0), Color::WHITE));
	let clipped = scene.add(scene.root(), Group::new().with_clip(&rect(16.0, 16.0, 8.0, 8.0)));
	scene.add(clipped, Path::fill(&rect(16.0, 16.0, 16.0, 16.0), Color::RED));

	let px = render(&mut canvas, Color::BLACK, &scene);
	let [r, g, b, a] = px.pixel(8, 8).unwrap();
	assert!((120..=136).contains(&r) && r == g && g == b && a == 255, "half white: {r}");
	assert_eq!(px.pixel(20, 20), Some(RED), "inside the clip");
	assert_eq!(px.pixel(28, 28), Some(BLACK), "outside the clip");

	scene[clipped].visible = false;
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(20, 20), Some(BLACK), "hidden");
}

#[test]
fn children_draw_in_order() {
	let mut canvas = gpu().create_canvas(8, 8).unwrap();
	let mut scene = Scene::new();
	let root = scene.root();
	let red = scene.add(root, Path::fill(&rect(0.0, 0.0, 8.0, 8.0), Color::RED));
	scene.add(root, Path::fill(&rect(0.0, 0.0, 8.0, 8.0), Color::BLUE));
	assert_eq!(render(&mut canvas, Color::BLACK, &scene).pixel(4, 4), Some(BLUE));
	scene.move_to(red, root);
	assert_eq!(render(&mut canvas, Color::BLACK, &scene).pixel(4, 4), Some(RED));
}

#[test]
fn affine_scale_keeps_origin() {
	let t = Affine::IDENTITY.translate(10, 20).scale(3);
	assert_eq!(t.translation(), (10.0, 20.0));
}

#[test]
fn pixel_buffer_round_trips_through_texture() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(4, 4);
	buf.fill(Color::BLACK);
	buf.set_pixel(1, 2, Color::RED);
	let tex = Texture::from_pixels(&gpu, &buf).unwrap();
	let back = pollster::block_on(tex.read_pixels()).unwrap();
	assert_eq!(back.pixels(), buf.pixels());
}

#[test]
fn upload_dirty_only_sends_changes() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(8, 8);
	buf.fill(Color::BLACK);
	let tex = gpu.create_texture(8, 8).unwrap();
	tex.upload_dirty(&mut buf).unwrap();
	assert_eq!(buf.dirty(), None);

	buf.set_pixel(5, 6, Color::BLUE);
	buf.set_pixel(6, 7, Color::GREEN);
	assert_eq!(buf.dirty(), Some(BoundingBox::new(5, 6, 2, 2)));
	tex.upload_dirty(&mut buf).unwrap();

	let back = pollster::block_on(tex.read_pixels()).unwrap();
	assert_eq!(back.pixel(5, 6), Some(BLUE));
	assert_eq!(back.pixel(6, 7), Some(GREEN));
	assert_eq!(back.pixel(0, 0), Some(BLACK));
}

#[test]
fn image_pixelated_and_scaled() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(2, 2);
	buf.set_pixel(0, 0, Color::RED);
	buf.set_pixel(1, 0, Color::GREEN);
	buf.set_pixel(0, 1, Color::BLUE);
	buf.set_pixel(1, 1, Color::WHITE);
	let tex = Texture::from_pixels(&gpu, &buf).unwrap();

	let mut canvas = gpu.create_canvas(40, 40).unwrap();
	let mut scene = Scene::new();
	// 2x2 texture scaled 10x, placed at (10, 10): covers 10..30.
	scene.add(
		scene.root(),
		Image::new(&tex)
			.with_options(ImageOptions::pixelated())
			.with_transform(Affine::IDENTITY.translate(10, 10).scale(10)),
	);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(5, 5), Some(BLACK));
	assert_eq!(px.pixel(15, 15), Some(RED));
	assert_eq!(px.pixel(25, 15), Some(GREEN));
	assert_eq!(px.pixel(15, 25), Some(BLUE));
	assert_eq!(px.pixel(25, 25), Some(WHITE));
	assert_eq!(px.pixel(35, 35), Some(BLACK));
}

#[test]
fn canvas_into_canvas() {
	let gpu = gpu();
	let mut src = gpu.create_canvas(8, 8).unwrap();
	src.clear(Color::GREEN).unwrap();
	let mut dst = gpu.create_canvas(32, 32).unwrap();
	let mut scene = Scene::new();
	scene.add(
		scene.root(),
		Image::new(src.texture()).with_transform(Affine::IDENTITY.translate(16, 16)),
	);
	let px = render(&mut dst, Color::BLACK, &scene);
	assert_eq!(px.pixel(4, 4), Some(BLACK));
	assert_eq!(px.pixel(20, 20), Some(GREEN));
}

#[test]
fn the_scene_keeps_textures_alive() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(4, 4);
	buf.fill(Color::RED);
	let mut canvas = gpu.create_canvas(8, 8).unwrap();
	let mut scene = Scene::new();
	{
		let tex = Texture::from_pixels(&gpu, &buf).unwrap();
		scene.add(scene.root(), Image::new(&tex));
	}
	assert_eq!(render(&mut canvas, Color::BLACK, &scene).pixel(1, 1), Some(RED));
	// Removing (dropping) it after rendering is fine too.
	let image = scene.children(scene.root()).next().unwrap();
	scene.remove(image);
	assert_eq!(render(&mut canvas, Color::BLACK, &scene).pixel(1, 1), Some(BLACK));
}

#[test]
fn every_shape_renders() {
	use std::f64::consts::PI;
	let mut canvas = gpu().create_canvas(128, 128).unwrap();
	let mut scene = Scene::new();
	let root = scene.root();
	// Strokes first so the fills checked below sit on top.
	let stroke = Stroke::new(2.0);
	scene.add(root, Path::stroke(&line(0.0, 127.0, 127.0, 0.0), Color::WHITE, stroke.clone()));
	scene.add(
		root,
		Path::stroke(&quad((0.0, 0.0), (64.0, 128.0), (128.0, 0.0)), Color::GREEN, stroke.clone()),
	);
	scene.add(
		root,
		Path::stroke(
			&cubic((0.0, 64.0), (40.0, 0.0), (88.0, 128.0), (128.0, 64.0)),
			Color::BLUE,
			stroke.clone(),
		),
	);
	scene.add(
		root,
		Path::stroke(&ellipse_arc(64.0, 64.0, 30.0, 20.0, 0.0, PI, 0.0), Color::RED, stroke),
	);
	scene.add(root, Path::fill(&rounded_rect(4.0, 4.0, 30.0, 20.0, 5.0), Color::RED));
	scene.add(root, Path::fill(&circle(64.0, 64.0, 10.0), Color::GREEN));
	scene.add(root, Path::fill(&circle_segment(100.0, 20.0, 15.0, 5.0, 0.0, PI), Color::BLUE));
	scene.add(root, Path::fill(&ellipse(30.0, 100.0, 20.0, 10.0, 0.3), Color::WHITE));
	scene.add(
		root,
		Path::fill(&ellipse_segment(100.0, 100.0, 20.0, 10.0, 0.0, PI / 2.0, 0.0), Color::RED),
	);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(64, 64), Some(GREEN), "circle centre");
	assert_eq!(px.pixel(10, 14), Some(RED), "rounded rect body");
}

#[test]
fn rejects_bad_sizes() {
	let gpu = gpu();
	assert!(gpu.create_canvas(0, 10).is_err());
	assert!(gpu.create_canvas(100_000, 10).is_err());
	assert!(PixelBuffer::from_vec(2, 2, vec![0; 15]).is_err());
}

#[test]
fn immediate_layer_renders_its_latest_build() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(32, 32).unwrap();
	let mut scene = gpu.create_scene();
	let layer = scene.immediate(scene.root());
	let draw = |scene: &mut Scene, x: f64| {
		let mut g = scene.draw(layer);
		g.fill(&rect(x, 0.0, 8.0, 8.0), Color::RED);
		g.transformed(Affine::IDENTITY.translate(0, 16), |g| {
			g.cached(&(), |g, ()| g.fill(&rect(0.0, 0.0, 8.0, 8.0), Color::BLUE));
		});
	};
	draw(&mut scene, 0.0);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(4, 4), Some(RED));
	assert_eq!(px.pixel(4, 20), Some(BLUE));

	draw(&mut scene, 16.0);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(4, 4), Some(BLACK), "old build gone");
	assert_eq!(px.pixel(20, 4), Some(RED));
	assert_eq!(px.pixel(4, 20), Some(BLUE), "cached group reused, still drawn");
}

#[test]
fn immediate_text_is_drawn_and_layer_opacity_applies() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(64, 32).unwrap();
	let mut scene = gpu.create_scene();
	let layer = scene.immediate(scene.root());
	let size = scene
		.draw(layer)
		.text("Hi", &TextStyle::new(24.0, Color::BLACK), Affine::IDENTITY);
	assert!(size.width > 10.0);
	let px = render(&mut canvas, Color::WHITE, &scene);
	let dark = (0..32).flat_map(|y| (0..64).map(move |x| (x, y))).any(|(x, y)| px.pixel(x, y).unwrap()[0] < 100);
	assert!(dark, "glyphs drawn");

	scene[layer].opacity = 0.0;
	let px = render(&mut canvas, Color::WHITE, &scene);
	assert!((0..32).all(|y| (0..64).all(|x| px.pixel(x, y) == Some(WHITE))));
}

#[test]
fn retained_hud_over_an_immediate_world() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(16, 16).unwrap();
	let mut scene = gpu.create_scene();
	let world = scene.immediate(scene.root());
	scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 8.0, 16.0), Color::GREEN));
	scene.draw(world).fill(&rect(0.0, 0.0, 16.0, 16.0), Color::RED);
	let px = render(&mut canvas, Color::BLACK, &scene);
	assert_eq!(px.pixel(4, 8), Some(GREEN), "HUD on top");
	assert_eq!(px.pixel(12, 8), Some(RED));
}

/// A scene with a bit of everything, and a node to move.
fn busy_scene(gpu: &Gpu) -> (Scene, NodeId<Path>, Layer) {
	let mut scene = gpu.create_scene();
	let root = scene.root();
	let faded = scene.add(root, Group::new().with_opacity(0.6));
	scene.add(faded, Path::fill(&rect(4.0, 4.0, 40.0, 40.0), Color::GREEN));
	scene.add(
		root,
		Text::new(gpu.fonts(), "damage", &TextStyle::new(14.0, Color::WHITE)).with_transform(Affine::IDENTITY.translate(4, 70)),
	);
	let mover = scene.add(root, Path::fill(&circle(80.0, 20.0, 8.0), Color::RED));
	let layer = scene.immediate(root);
	{
		let mut g = scene.draw(layer);
		g.keyed(1, |g| g.fill(&rect(60.0, 60.0, 10.0, 10.0), Color::BLUE));
		g.keyed(2, |g| g.stroke(&circle(100.0, 90.0, 6.0), Color::WHITE, &Stroke::new(2.0)));
	}
	(scene, mover, layer)
}

#[test]
fn partial_redraw_matches_a_full_redraw() {
	let gpu = gpu();
	let (mut scene, mover, layer) = busy_scene(&gpu);
	let mut canvas = gpu.create_canvas(128, 128).unwrap();
	canvas.set_background(Color::BLACK);
	assert!(canvas.render(&scene).unwrap().covers(canvas.size()), "first render is full");

	scene[mover].transform = Affine::IDENTITY.translate(-60, 40);
	{
		let mut g = scene.draw(layer);
		g.keyed(1, |g| g.fill(&rect(60.0, 60.0, 10.0, 10.0), Color::BLUE));
		g.keyed(2, |g| g.stroke(&circle(110.0, 100.0, 6.0), Color::WHITE, &Stroke::new(2.0)));
	}
	let region = canvas.render(&scene).unwrap();
	assert!(!region.is_empty() && region.area() < 128.0 * 128.0 / 4.0, "{region:?}");

	let mut reference = gpu.create_canvas(128, 128).unwrap();
	let expected = render(&mut reference, Color::BLACK, &scene);
	assert_eq!(read(&canvas).pixels(), expected.pixels());
}

#[test]
fn pixels_outside_the_damage_are_kept() {
	let gpu = gpu();
	let mut pixels = PixelBuffer::new(8, 8);
	pixels.fill(Color::RED);
	let texture = Texture::from_pixels(&gpu, &pixels).unwrap();
	let mut scene = Scene::new();
	scene.add(scene.root(), Image::new(&texture));
	let dot = scene.add(scene.root(), Path::fill(&rect(20.0, 20.0, 4.0, 4.0), Color::WHITE));
	let mut canvas = gpu.create_canvas(32, 32).unwrap();
	assert_eq!(render(&mut canvas, Color::BLACK, &scene).pixel(4, 4), Some(RED));

	// New texture pixels the scene can't see, then a change elsewhere.
	pixels.fill(Color::BLUE);
	texture.upload_dirty(&mut pixels).unwrap();
	scene[dot].paint = Color::GREEN.into();
	let region = canvas.render(&scene).unwrap();
	let px = read(&canvas);
	assert_eq!(px.pixel(22, 22), Some(GREEN));
	assert_eq!(px.pixel(4, 4), Some(RED), "not redrawn: {region:?}");

	// Invalidating it brings the new pixels in.
	scene.invalidate(rect(0.0, 0.0, 8.0, 8.0));
	canvas.render(&scene).unwrap();
	assert_eq!(read(&canvas).pixel(4, 4), Some(BLUE));
}

#[test]
fn renders_with_nothing_changed_redraw_nothing() {
	let gpu = gpu();
	let (scene, _, _) = busy_scene(&gpu);
	let mut canvas = gpu.create_canvas(64, 64).unwrap();
	canvas.render(&scene).unwrap();
	assert!(canvas.pending_damage(&scene).is_empty());
	assert!(canvas.render(&scene).unwrap().is_empty());

	// A new view, another scene, an effect or no damage tracking: all full.
	canvas.set_view(Affine::IDENTITY.scale(0.5));
	assert!(canvas.render(&scene).unwrap().covers(canvas.size()));
	let other = Scene::new();
	assert!(canvas.render(&other).unwrap().covers(canvas.size()));
	assert!(canvas.render(&scene).unwrap().covers(canvas.size()));
	canvas.clear(Color::WHITE).unwrap();
	assert!(canvas.render(&scene).unwrap().covers(canvas.size()));
	let mut untracked = gpu.create_scene();
	untracked.set_damage_tracking(false);
	canvas.render(&untracked).unwrap();
	assert!(canvas.render(&untracked).unwrap().covers(canvas.size()));
}

//! Headless GPU tests: draw, read the pixels back, check them.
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

fn read(canvas: &mut Canvas) -> PixelBuffer {
	pollster::block_on(canvas.read_pixels()).unwrap()
}

#[test]
fn canvases_on_separate_render_cores_draw_from_threads() {
	let gpu = gpu();
	let handles: Vec<_> = (0..3)
		.map(|_| {
			let core = gpu.create_render_core();
			std::thread::spawn(move || {
				let mut canvas = core.create_canvas(16, 16).unwrap();
				canvas.clear(Color::WHITE);
				// Shapes text on this thread and caches glyphs in this core.
				canvas.text("a", &TextStyle::new(8.0, Color::BLACK), Affine::IDENTITY);
				let pixels = read(&mut canvas);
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
}

#[test]
fn new_canvas_is_transparent() {
	let mut canvas = gpu().create_canvas(8, 8).unwrap();
	assert_eq!(read(&mut canvas).pixel(4, 4), Some([0, 0, 0, 0]));
}

#[test]
fn clear_then_fill() {
	let mut canvas = gpu().create_canvas(64, 64).unwrap();
	canvas.clear(Color::BLACK);
	canvas.fill(&rect(16.0, 16.0, 32.0, 32.0), Color::RED, Affine::IDENTITY);
	let px = read(&mut canvas);
	assert_eq!(px.pixel(2, 2), Some(BLACK));
	assert_eq!(px.pixel(32, 32), Some(RED));
	assert_eq!(px.pixel(60, 60), Some(BLACK));
}

#[test]
fn contents_persist_until_cleared() {
	let mut canvas = gpu().create_canvas(32, 32).unwrap();
	canvas.clear(Color::BLACK);
	canvas.fill(&rect(0.0, 0.0, 16.0, 32.0), Color::RED, Affine::IDENTITY);
	canvas.flush().unwrap();
	canvas.fill(&rect(16.0, 0.0, 16.0, 32.0), Color::BLUE, Affine::IDENTITY);
	let px = read(&mut canvas);
	assert_eq!(px.pixel(4, 16), Some(RED), "first flush survived");
	assert_eq!(px.pixel(28, 16), Some(BLUE));

	canvas.clear(Color::WHITE);
	let px = read(&mut canvas);
	assert_eq!(px.pixel(4, 16), Some(WHITE));
	assert_eq!(px.pixel(28, 16), Some(WHITE));
}

#[test]
fn transform_moves_shapes() {
	let mut canvas = gpu().create_canvas(32, 32).unwrap();
	canvas.clear(Color::BLACK);
	canvas.fill(
		&rect(0.0, 0.0, 8.0, 8.0),
		Color::GREEN,
		Affine::IDENTITY.translate(20, 20),
	);
	let px = read(&mut canvas);
	assert_eq!(px.pixel(4, 4), Some(BLACK));
	assert_eq!(px.pixel(24, 24), Some(GREEN));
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
fn draw_texture_pixelated_and_scaled() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(2, 2);
	buf.set_pixel(0, 0, Color::RED);
	buf.set_pixel(1, 0, Color::GREEN);
	buf.set_pixel(0, 1, Color::BLUE);
	buf.set_pixel(1, 1, Color::WHITE);
	let tex = Texture::from_pixels(&gpu, &buf).unwrap();

	let mut canvas = gpu.create_canvas(40, 40).unwrap();
	canvas.clear(Color::BLACK);
	// 2x2 texture scaled 10x, placed at (10, 10): covers 10..30.
	canvas.draw_texture_with(
		&tex,
		Affine::IDENTITY.translate(10, 10).scale(10),
		ImageOptions::pixelated(),
	);
	let px = read(&mut canvas);
	assert_eq!(px.pixel(5, 5), Some(BLACK));
	assert_eq!(px.pixel(15, 15), Some(RED));
	assert_eq!(px.pixel(25, 15), Some(GREEN));
	assert_eq!(px.pixel(15, 25), Some(BLUE));
	assert_eq!(px.pixel(25, 25), Some(WHITE));
	assert_eq!(px.pixel(35, 35), Some(BLACK));
}

#[test]
fn draw_canvas_into_canvas() {
	let gpu = gpu();
	let mut src = gpu.create_canvas(8, 8).unwrap();
	src.clear(Color::GREEN);
	let mut dst = gpu.create_canvas(32, 32).unwrap();
	dst.clear(Color::BLACK);
	dst.draw_canvas(&mut src, Affine::IDENTITY.translate(16, 16)).unwrap();
	let px = read(&mut dst);
	assert_eq!(px.pixel(4, 4), Some(BLACK));
	assert_eq!(px.pixel(20, 20), Some(GREEN));
}

#[test]
fn dropping_a_texture_before_flush_is_safe() {
	let gpu = gpu();
	let mut buf = PixelBuffer::new(4, 4);
	buf.fill(Color::RED);
	let mut canvas = gpu.create_canvas(8, 8).unwrap();
	{
		let tex = Texture::from_pixels(&gpu, &buf).unwrap();
		canvas.draw_texture(&tex, Affine::IDENTITY);
	} // the canvas keeps it alive until it renders
	assert_eq!(read(&mut canvas).pixel(1, 1), Some(RED));
}

#[test]
fn every_shape_renders() {
	use std::f64::consts::PI;
	let mut canvas = gpu().create_canvas(128, 128).unwrap();
	canvas.clear(Color::BLACK);
	let id = Affine::IDENTITY;
	// Strokes first so the fills checked below sit on top.
	let stroke = Stroke::new(2.0);
	canvas.stroke(&line(0.0, 127.0, 127.0, 0.0), Color::WHITE, &stroke, id);
	canvas.stroke(
		&quad((0.0, 0.0), (64.0, 128.0), (128.0, 0.0)),
		Color::GREEN,
		&stroke,
		id,
	);
	canvas.stroke(
		&cubic((0.0, 64.0), (40.0, 0.0), (88.0, 128.0), (128.0, 64.0)),
		Color::BLUE,
		&stroke,
		id,
	);
	canvas.stroke(
		&ellipse_arc(64.0, 64.0, 30.0, 20.0, 0.0, PI, 0.0),
		Color::RED,
		&stroke,
		id,
	);
	canvas.fill(&rounded_rect(4.0, 4.0, 30.0, 20.0, 5.0), Color::RED, id);
	canvas.fill(&circle(64.0, 64.0, 10.0), Color::GREEN, id);
	canvas.fill(&circle_segment(100.0, 20.0, 15.0, 5.0, 0.0, PI), Color::BLUE, id);
	canvas.fill(&ellipse(30.0, 100.0, 20.0, 10.0, 0.3), Color::WHITE, id);
	canvas.fill(
		&ellipse_segment(100.0, 100.0, 20.0, 10.0, 0.0, PI / 2.0, 0.0),
		Color::RED,
		id,
	);
	let px = read(&mut canvas);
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

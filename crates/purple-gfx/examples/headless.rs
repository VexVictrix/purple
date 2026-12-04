//! Draw without a window and save the result as a PNG.
//!
//!     cargo run -p purple-gfx --example headless --features image -- out.png

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use purple_gfx::prelude::*;

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn main() {} // blocking GPU setup and file output are native-only

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn main() {
	let path = std::env::args().nth(1).unwrap_or_else(|| "headless.png".into());
	let gpu = Gpu::new_blocking().expect("no GPU adapter");
	let mut canvas = gpu.create_canvas(640, 360).unwrap();
	let id = Affine::IDENTITY;
	let fonts = gpu.fonts();

	let mut scene = Scene::new();
	let root = scene.root();
	scene.add(
		root,
		Path::fill(&rounded_rect(24.0, 24.0, 592.0, 312.0, 18.0), Color::rgb(36, 22, 54)),
	);
	let text = |s: &str, style: TextStyle, x: f64, y: f64| Text::new(fonts, s, &style).with_transform(id.translate(x, y));
	scene.add(
		root,
		text("purple", TextStyle::new(64.0, Color::rgb(200, 150, 255)).bold(), 56.0, 48.0),
	);
	scene.add(
		root,
		text(
			"Text is shaped by parley and drawn by vello_gpu. This paragraph wraps at 520 pixels and is centred.",
			TextStyle::new(22.0, Color::rgb(235, 230, 245))
				.with_max_width(520.0)
				.with_align(Alignment::Center),
			60.0,
			150.0,
		),
	);
	scene.add(
		root,
		text(
			"italic · underlined · struck · spaced",
			TextStyle::new(20.0, Color::rgb(255, 190, 120)),
			60.0,
			250.0,
		),
	);
	let (x, y) = (60.0, 290.0);
	scene.add(root, text("italic", TextStyle::new(20.0, Color::WHITE).italic(), x, y));
	scene.add(
		root,
		text("underlined", TextStyle::new(20.0, Color::WHITE).underlined(), x + 80.0, y),
	);
	scene.add(root, text("struck", TextStyle::new(20.0, Color::WHITE).struck(), x + 210.0, y));
	scene.add(
		root,
		text(
			"spaced",
			TextStyle::new(20.0, Color::WHITE).with_letter_spacing(4.0),
			x + 300.0,
			y,
		),
	);

	canvas.set_background(Color::rgb(250, 248, 255));
	canvas.render(&scene).unwrap();

	let pixels = pollster::block_on(canvas.read_pixels()).unwrap();
	image::save_buffer(
		&path,
		pixels.pixels(),
		pixels.width(),
		pixels.height(),
		image::ColorType::Rgba8,
	)
	.unwrap();
	println!("wrote {path}");
}

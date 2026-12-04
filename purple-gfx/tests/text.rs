//! Text tests: layout metrics, and glyphs actually landing on a canvas.
#![cfg(not(all(target_family = "wasm", target_os = "unknown")))]

use purple_gfx::prelude::*;

fn gpu() -> Gpu {
	Gpu::new_blocking().expect("these tests need a GPU adapter")
}

fn read(canvas: &mut Canvas) -> PixelBuffer {
	pollster::block_on(canvas.read_pixels()).unwrap()
}

/// Count pixels in a region that are noticeably darker than white.
fn ink(px: &PixelBuffer, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
	let mut n = 0;
	for y in y0..y1.min(px.height()) {
		for x in x0..x1.min(px.width()) {
			let [r, g, b, _] = px.pixel(x, y).unwrap();
			if (r as u32 + g as u32 + b as u32) < 600 {
				n += 1;
			}
		}
	}
	n
}

#[cfg(feature = "default-font")]
#[test]
fn bundled_font_is_the_default() {
	assert_eq!(gpu().fonts().default_family(), "Inter");
}

#[test]
fn layout_has_sensible_metrics() {
	let gpu = gpu();
	let layout = TextLayout::new(gpu.fonts(), "Hello, purple", &TextStyle::new(32.0, Color::BLACK));
	assert_eq!(layout.line_count(), 1);
	assert!(
		layout.width() > 100.0 && layout.width() < 400.0,
		"width {}",
		layout.width()
	);
	let expected = 32.0 * 1.2;
	assert!((layout.height() - expected).abs() < 2.0, "height {}", layout.height());
	assert!(layout.first_baseline() > 16.0 && layout.first_baseline() < 38.0);
}

#[test]
fn max_width_wraps_lines() {
	let gpu = gpu();
	let style = TextStyle::new(20.0, Color::BLACK).with_max_width(80.0);
	let layout = TextLayout::new(gpu.fonts(), "the quick brown fox jumps over the lazy dog", &style);
	assert!(layout.line_count() >= 4, "{} lines", layout.line_count());
	assert!(layout.width() <= 80.0 + 0.5);
	let newlines = TextLayout::new(gpu.fonts(), "a\nb\nc", &TextStyle::default());
	assert_eq!(newlines.line_count(), 3);
}

#[test]
fn text_renders_where_the_layout_says() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(300, 80).unwrap();
	canvas.clear(Color::WHITE);
	let layout = TextLayout::new(gpu.fonts(), "Hello", &TextStyle::new(48.0, Color::BLACK));
	canvas.draw_text(&layout, Affine::IDENTITY.translate(10, 10));
	let px = read(&mut canvas);
	let right = 10 + layout.width().ceil() as u32 + 2;
	let bottom = 10 + layout.height().ceil() as u32;
	assert!(
		ink(&px, 10, 10, right, bottom) > 300,
		"glyphs drawn inside the layout box"
	);
	assert_eq!(ink(&px, right, 0, 300, 80), 0, "nothing right of the text");
	assert_eq!(ink(&px, 0, 0, 300, 9), 0, "nothing above the text");
}

#[test]
fn text_uses_its_color() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(120, 60).unwrap();
	canvas.clear(Color::WHITE);
	canvas.text("Red", &TextStyle::new(40.0, Color::RED).bold(), Affine::IDENTITY);
	let px = read(&mut canvas);
	let mut saw_red = false;
	for y in 0..60 {
		for x in 0..120 {
			let [r, g, b, _] = px.pixel(x, y).unwrap();
			assert!(r >= g && r >= b, "only white-to-red shades expected, got {r},{g},{b}");
			saw_red |= r > 200 && g < 60;
		}
	}
	assert!(saw_red);
}

#[test]
fn underline_adds_ink_below_the_baseline() {
	let gpu = gpu();
	let draw = |style: TextStyle| {
		let mut canvas = gpu.create_canvas(200, 60).unwrap();
		canvas.clear(Color::WHITE);
		let layout = TextLayout::new(gpu.fonts(), "aaaa", &style);
		let baseline = layout.first_baseline().ceil() as u32;
		canvas.draw_text(&layout, Affine::IDENTITY);
		let px = read(&mut canvas);
		ink(&px, 0, baseline + 1, 200, 60)
	};
	let plain = draw(TextStyle::new(32.0, Color::BLACK));
	let underlined = draw(TextStyle::new(32.0, Color::BLACK).underlined());
	assert!(underlined > plain + 40, "plain {plain}, underlined {underlined}");
}

#[test]
fn loading_garbage_fails() {
	assert!(gpu().fonts().load(vec![1, 2, 3, 4]).is_err());
}

#[test]
fn center_alignment_centres_within_max_width() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(300, 40).unwrap();
	canvas.clear(Color::WHITE);
	let style = TextStyle::new(24.0, Color::BLACK)
		.with_max_width(300.0)
		.with_align(Alignment::Center);
	canvas.text("mid", &style, Affine::IDENTITY);
	let px = read(&mut canvas);
	assert_eq!(ink(&px, 0, 0, 100, 40), 0, "left third empty");
	assert_eq!(ink(&px, 200, 0, 300, 40), 0, "right third empty");
	assert!(ink(&px, 100, 0, 200, 40) > 50, "text in the middle");
}

#[test]
fn bold_draws_heavier_than_regular() {
	let gpu = gpu();
	let draw = |style: TextStyle| {
		let mut canvas = gpu.create_canvas(200, 50).unwrap();
		canvas.clear(Color::WHITE);
		canvas.text("Heavy", &style, Affine::IDENTITY);
		ink(&read(&mut canvas), 0, 0, 200, 50)
	};
	let regular = draw(TextStyle::new(32.0, Color::BLACK));
	let bold = draw(TextStyle::new(32.0, Color::BLACK).bold());
	assert!(bold as f64 > regular as f64 * 1.15, "regular {regular}, bold {bold}");
}

#[test]
fn drawing_text_returns_its_size() {
	let gpu = gpu();
	let mut canvas = gpu.create_canvas(200, 100).unwrap();
	let style = TextStyle::new(24.0, Color::BLACK).with_max_width(120.0);
	let text = "wraps onto more than one line";
	let layout = TextLayout::new(gpu.fonts(), text, &style);
	assert_eq!(canvas.draw_text(&layout, Affine::IDENTITY), layout.size());
	let size = canvas.text(text, &style, Affine::IDENTITY.translate(5, 5));
	assert_eq!(size, layout.size());
	assert!(size.width <= 120.5 && size.height > 24.0 * 1.2 * 1.5, "{size:?}");
}

#[test]
fn point_and_vec2_arithmetic() {
	let a = Point::new(1, 2);
	let b = Point::new(4, 6);
	assert_eq!(b - a, Vec2::new(3, 4));
	assert_eq!(a.distance(b), 5.0);
	assert_eq!(a + Vec2::new(3, 4) * 1.0, b);
	assert_eq!(a.lerp(b, 0.5), Point::new(2.5, 4.0));
	assert_eq!(Vec2::new(3, 4).normalized().length(), 1.0);
	assert_eq!(Vec2::ZERO.normalized(), Vec2::ZERO);
}

use vello_gpu::peniko;

/// An 8-bit sRGB color with straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Color {
	pub r: u8,
	pub g: u8,
	pub b: u8,
	pub a: u8,
}

impl Color {
	pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);
	pub const BLACK: Self = Self::rgb(0, 0, 0);
	pub const WHITE: Self = Self::rgb(255, 255, 255);
	pub const RED: Self = Self::rgb(255, 0, 0);
	pub const GREEN: Self = Self::rgb(0, 255, 0);
	pub const BLUE: Self = Self::rgb(0, 0, 255);

	pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
		Self { r, g, b, a }
	}

	pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
		Self::new(r, g, b, 255)
	}

	pub const fn with_alpha(self, a: u8) -> Self {
		Self { a, ..self }
	}

	/// RGBA8 with the color channels multiplied by alpha (the layout
	/// textures and [`PixelBuffer`](crate::canvas::PixelBuffer) use).
	pub fn premultiplied(self) -> [u8; 4] {
		let mul = |c: u8| ((c as u16 * self.a as u16 + 127) / 255) as u8;
		[mul(self.r), mul(self.g), mul(self.b), self.a]
	}
}

impl From<[u8; 4]> for Color {
	fn from([r, g, b, a]: [u8; 4]) -> Self {
		Self { r, g, b, a }
	}
}

impl From<[u8; 3]> for Color {
	fn from([r, g, b]: [u8; 3]) -> Self {
		Self::rgb(r, g, b)
	}
}

impl From<&[u8; 4]> for Color {
	fn from(rgba: &[u8; 4]) -> Self {
		(*rgba).into()
	}
}

impl From<&[u8; 3]> for Color {
	fn from(rgb: &[u8; 3]) -> Self {
		(*rgb).into()
	}
}

impl From<Color> for peniko::Color {
	fn from(c: Color) -> Self {
		peniko::Color::from_rgba8(c.r, c.g, c.b, c.a)
	}
}

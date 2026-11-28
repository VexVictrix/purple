use vello_gpu::PaintType;
use vello_gpu::peniko::{self, Gradient, ImageQuality};

use crate::prim::Color;

/// What a shape is filled or stroked with.
#[derive(Clone, Debug)]
pub enum Paint {
	Solid(Color),
	Gradient(Gradient),
}

impl From<Color> for Paint {
	fn from(color: Color) -> Self {
		Self::Solid(color)
	}
}

impl From<[u8; 4]> for Paint {
	fn from(rgba: [u8; 4]) -> Self {
		Self::Solid(rgba.into())
	}
}

impl From<[u8; 3]> for Paint {
	fn from(rgb: [u8; 3]) -> Self {
		Self::Solid(rgb.into())
	}
}

impl From<Gradient> for Paint {
	fn from(gradient: Gradient) -> Self {
		Self::Gradient(gradient)
	}
}

impl From<Paint> for PaintType {
	fn from(paint: Paint) -> Self {
		match paint {
			Paint::Solid(color) => peniko::Color::from(color).into(),
			Paint::Gradient(gradient) => gradient.into(),
		}
	}
}

/// How a texture is sampled when drawn.
#[derive(Clone, Copy, Debug)]
pub struct ImageOptions {
	/// `Low` is nearest-neighbour (crisp pixel art); `Medium`/`High` filter.
	pub quality: ImageQuality,
	/// Extra opacity multiplier, 0.0..=1.0.
	pub alpha: f32,
}

impl Default for ImageOptions {
	fn default() -> Self {
		Self {
			quality: ImageQuality::Medium,
			alpha: 1.0,
		}
	}
}

impl ImageOptions {
	/// Nearest-neighbour sampling.
	pub fn pixelated() -> Self {
		Self {
			quality: ImageQuality::Low,
			..Self::default()
		}
	}
}

use vello_gpu::PaintType;
use vello_gpu::peniko::{self, Gradient};

use crate::color::Color;

/// What a shape is filled or stroked with.
#[derive(Clone, Debug)]
pub enum Paint {
	Solid(Color),
	/// Boxed: gradients are big and rare, and every scene node pays for
	/// the largest variant.
	Gradient(Box<Gradient>),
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
		Self::Gradient(Box::new(gradient))
	}
}

impl From<Paint> for PaintType {
	fn from(paint: Paint) -> Self {
		match paint {
			Paint::Solid(color) => peniko::Color::from(color).into(),
			Paint::Gradient(gradient) => (*gradient).into(),
		}
	}
}

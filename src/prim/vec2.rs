use vello_gpu::kurbo;

/// A displacement or direction, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
	pub x: f64,
	pub y: f64,
}

impl Vec2 {
	pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

	pub fn new(x: impl Into<f64>, y: impl Into<f64>) -> Self {
		Self {
			x: x.into(),
			y: y.into(),
		}
	}

	pub fn length(self) -> f64 {
		self.x.hypot(self.y)
	}
}

impl<T: Into<f64>> From<(T, T)> for Vec2 {
	fn from((x, y): (T, T)) -> Self {
		Self::new(x, y)
	}
}

impl From<kurbo::Vec2> for Vec2 {
	fn from(v: kurbo::Vec2) -> Self {
		Self { x: v.x, y: v.y }
	}
}

impl From<Vec2> for kurbo::Vec2 {
	fn from(v: Vec2) -> Self {
		kurbo::Vec2::new(v.x, v.y)
	}
}

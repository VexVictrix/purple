use vello_gpu::kurbo;

/// A position in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
	pub x: f64,
	pub y: f64,
}

impl Point {
	pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

	pub fn new(x: impl Into<f64>, y: impl Into<f64>) -> Self {
		Self {
			x: x.into(),
			y: y.into(),
		}
	}
}

impl<T: Into<f64>> From<(T, T)> for Point {
	fn from((x, y): (T, T)) -> Self {
		Self::new(x, y)
	}
}

impl From<kurbo::Point> for Point {
	fn from(p: kurbo::Point) -> Self {
		Self { x: p.x, y: p.y }
	}
}

impl From<Point> for kurbo::Point {
	fn from(p: Point) -> Self {
		kurbo::Point::new(p.x, p.y)
	}
}

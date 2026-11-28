use vello_gpu::kurbo;

use super::Vec2;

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

impl Point {
	pub fn distance(self, other: Point) -> f64 {
		(self - other).length()
	}

	/// Linear interpolation: `self` at `t = 0`, `other` at `t = 1`.
	pub fn lerp(self, other: Point, t: f64) -> Point {
		self + (other - self) * t
	}

	/// The displacement from the origin to this point.
	pub fn to_vec2(self) -> Vec2 {
		Vec2::new(self.x, self.y)
	}
}

/// Moving a point gives a point.
impl std::ops::Add<Vec2> for Point {
	type Output = Point;
	fn add(self, v: Vec2) -> Point {
		Point::new(self.x + v.x, self.y + v.y)
	}
}

impl std::ops::Sub<Vec2> for Point {
	type Output = Point;
	fn sub(self, v: Vec2) -> Point {
		Point::new(self.x - v.x, self.y - v.y)
	}
}

/// The difference of two points is a displacement.
impl std::ops::Sub for Point {
	type Output = Vec2;
	fn sub(self, o: Point) -> Vec2 {
		Vec2::new(self.x - o.x, self.y - o.y)
	}
}

impl std::ops::AddAssign<Vec2> for Point {
	fn add_assign(&mut self, v: Vec2) {
		*self = *self + v;
	}
}

impl std::ops::SubAssign<Vec2> for Point {
	fn sub_assign(&mut self, v: Vec2) {
		*self = *self - v;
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

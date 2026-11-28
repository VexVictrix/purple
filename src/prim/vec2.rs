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

	pub fn dot(self, other: Vec2) -> f64 {
		self.x * other.x + self.y * other.y
	}

	/// Same direction, length 1. Zero stays zero.
	pub fn normalized(self) -> Vec2 {
		let len = self.length();
		if len > 0.0 { self / len } else { Vec2::ZERO }
	}
}

impl std::ops::Add for Vec2 {
	type Output = Vec2;
	fn add(self, o: Vec2) -> Vec2 {
		Vec2::new(self.x + o.x, self.y + o.y)
	}
}

impl std::ops::Sub for Vec2 {
	type Output = Vec2;
	fn sub(self, o: Vec2) -> Vec2 {
		Vec2::new(self.x - o.x, self.y - o.y)
	}
}

impl std::ops::Mul<f64> for Vec2 {
	type Output = Vec2;
	fn mul(self, s: f64) -> Vec2 {
		Vec2::new(self.x * s, self.y * s)
	}
}

impl std::ops::Div<f64> for Vec2 {
	type Output = Vec2;
	fn div(self, s: f64) -> Vec2 {
		Vec2::new(self.x / s, self.y / s)
	}
}

impl std::ops::Neg for Vec2 {
	type Output = Vec2;
	fn neg(self) -> Vec2 {
		Vec2::new(-self.x, -self.y)
	}
}

impl std::ops::AddAssign for Vec2 {
	fn add_assign(&mut self, o: Vec2) {
		*self = *self + o;
	}
}

impl std::ops::SubAssign for Vec2 {
	fn sub_assign(&mut self, o: Vec2) {
		*self = *self - o;
	}
}

impl std::ops::MulAssign<f64> for Vec2 {
	fn mul_assign(&mut self, s: f64) {
		*self = *self * s;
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

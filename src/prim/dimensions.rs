/// A width and height. Use `Dimensions<u32>` for pixel sizes and
/// `Dimensions<f64>` for geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Dimensions<T> {
	pub width: T,
	pub height: T,
}

impl<T> Dimensions<T> {
	pub const fn new(width: T, height: T) -> Self {
		Self { width, height }
	}

	/// Convert each side with `f`, e.g. `size.map(|v| v as f64)`.
	pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Dimensions<U> {
		Dimensions {
			width: f(self.width),
			height: f(self.height),
		}
	}
}

impl<T: Copy + Into<f64>> Dimensions<T> {
	pub fn to_f64(self) -> Dimensions<f64> {
		self.map(Into::into)
	}

	pub fn area(self) -> f64 {
		self.width.into() * self.height.into()
	}
}

impl<T: Default + PartialEq> Dimensions<T> {
	pub fn is_zero(&self) -> bool {
		self.width == T::default() && self.height == T::default()
	}
}

impl<T> From<(T, T)> for Dimensions<T> {
	fn from((width, height): (T, T)) -> Self {
		Self { width, height }
	}
}

impl<T> From<[T; 2]> for Dimensions<T> {
	fn from([width, height]: [T; 2]) -> Self {
		Self { width, height }
	}
}

impl<T> From<Dimensions<T>> for (T, T) {
	fn from(dim: Dimensions<T>) -> Self {
		(dim.width, dim.height)
	}
}

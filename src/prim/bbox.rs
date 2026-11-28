use std::ops::{Add, Sub};

use crate::prim::{Dimensions, Point};

/// An axis-aligned rectangle given by its top-left corner and size.
/// `BoundingBox<u32>` for pixel regions, `BoundingBox<f64>` for geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BoundingBox<T> {
	pub x: T,
	pub y: T,
	pub width: T,
	pub height: T,
}

impl<T> BoundingBox<T> {
	pub const fn new(x: T, y: T, width: T, height: T) -> Self {
		Self { x, y, width, height }
	}
}

impl<T: Copy> BoundingBox<T> {
	pub fn dimensions(&self) -> Dimensions<T> {
		Dimensions::new(self.width, self.height)
	}
}

impl<T: Copy + Into<f64>> BoundingBox<T> {
	pub fn point(&self) -> Point {
		Point::new(self.x, self.y)
	}
}

impl<T: Copy + PartialOrd + Add<Output = T> + Sub<Output = T>> BoundingBox<T> {
	pub fn right(&self) -> T {
		self.x + self.width
	}

	pub fn bottom(&self) -> T {
		self.y + self.height
	}

	/// The smallest box containing both.
	pub fn union(&self, other: &Self) -> Self {
		let x = min(self.x, other.x);
		let y = min(self.y, other.y);
		let right = max(self.right(), other.right());
		let bottom = max(self.bottom(), other.bottom());
		Self {
			x,
			y,
			width: right - x,
			height: bottom - y,
		}
	}

	/// The overlap of both, or `None` if they don't overlap.
	pub fn intersect(&self, other: &Self) -> Option<Self> {
		let x = max(self.x, other.x);
		let y = max(self.y, other.y);
		let right = min(self.right(), other.right());
		let bottom = min(self.bottom(), other.bottom());
		(right > x && bottom > y).then(|| Self {
			x,
			y,
			width: right - x,
			height: bottom - y,
		})
	}
}

fn min<T: PartialOrd>(a: T, b: T) -> T {
	if b < a { b } else { a }
}

fn max<T: PartialOrd>(a: T, b: T) -> T {
	if b > a { b } else { a }
}

impl<T> From<(T, T, T, T)> for BoundingBox<T> {
	fn from((x, y, width, height): (T, T, T, T)) -> Self {
		Self { x, y, width, height }
	}
}

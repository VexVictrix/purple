use crate::prim::Point;

pub const PI: f64 = std::f64::consts::PI;

pub fn deg(deg: f64) -> f64 {
	deg / 180.0 * PI
}

pub fn norm(perc: f64) -> f64 {
	perc * 2.0 * PI
}

pub fn atan2(a: impl Into<Point>, b: impl Into<Point>) -> f64 {
	let a = a.into();
	let b = b.into();
	f64::atan2(b.y - a.y, b.x - a.x)
} // end fn atan2

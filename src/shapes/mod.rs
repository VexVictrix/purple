//! Shapes are kurbo's types; anything implementing [`Shape`] can be
//! filled or stroked. The functions here are short constructors in
//! purple's (x, y, width, height) style. Angles are radians, 0 = +x,
//! increasing clockwise (y points down).

pub use vello_gpu::kurbo::{
	Arc, BezPath, Circle, CircleSegment, CubicBez, Ellipse, Line, PathEl, QuadBez, Rect, RoundedRect, Shape,
};

use vello_gpu::kurbo::{Point, Vec2};

/// Rectangle from its top-left corner and size.
pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
	Rect::new(x, y, x + width, y + height)
}

/// Rectangle with every corner rounded by `radius`.
pub fn rounded_rect(x: f64, y: f64, width: f64, height: f64, radius: f64) -> RoundedRect {
	RoundedRect::new(x, y, x + width, y + height, radius)
}

pub fn circle(cx: f64, cy: f64, radius: f64) -> Circle {
	Circle::new((cx, cy), radius)
}

/// A slice of a ring. `inner_radius = 0` gives a pie slice.
pub fn circle_segment(cx: f64, cy: f64, outer_radius: f64, inner_radius: f64, start: f64, sweep: f64) -> CircleSegment {
	CircleSegment::new((cx, cy), outer_radius, inner_radius, start, sweep)
}

/// Ellipse with radii `rx`, `ry`, rotated by `rotation`.
pub fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64, rotation: f64) -> Ellipse {
	Ellipse::new((cx, cy), (rx, ry), rotation)
}

/// Open elliptical arc (for strokes).
pub fn ellipse_arc(cx: f64, cy: f64, rx: f64, ry: f64, start: f64, sweep: f64, rotation: f64) -> Arc {
	Arc::new((cx, cy), (rx, ry), start, sweep, rotation)
}

/// Closed pie slice of an ellipse.
pub fn ellipse_segment(cx: f64, cy: f64, rx: f64, ry: f64, start: f64, sweep: f64, rotation: f64) -> BezPath {
	let arc = Arc::new(Point::new(cx, cy), Vec2::new(rx, ry), start, sweep, rotation);
	let mut path = BezPath::new();
	path.move_to((cx, cy));
	for el in arc.path_elements(0.1) {
		match el {
			PathEl::MoveTo(p) => path.line_to(p),
			el => path.push(el),
		}
	}
	path.close_path();
	path
}

pub fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Line {
	Line::new((x0, y0), (x1, y1))
}

/// Quadratic bézier from `p0` to `p2` with control point `p1`.
pub fn quad(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) -> QuadBez {
	QuadBez::new(p0, p1, p2)
}

/// Cubic bézier from `p0` to `p3` with control points `p1`, `p2`.
pub fn cubic(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)) -> CubicBez {
	CubicBez::new(p0, p1, p2, p3)
}

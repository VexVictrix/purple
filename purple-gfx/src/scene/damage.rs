//! Damage: the parts of a canvas that a render has to redraw.

use vello_gpu::kurbo::Rect;

use crate::math::Dimensions;

/// Past this many rectangles a region collapses into its bounding box.
const MAX_RECTS: usize = 16;

/// A set of device-space rectangles (whole pixels): what changed since a
/// canvas's last render, or what a render redrew.
///
/// Overlapping rectangles are merged, and more than a handful collapse
/// into their bounding box, so a region stays cheap to test against.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
	rects: Vec<Rect>,
}

impl Region {
	/// Nothing.
	pub fn new() -> Self {
		Self::default()
	}

	/// All of a `size` canvas.
	pub fn full(size: Dimensions<u32>) -> Self {
		let mut region = Self::new();
		region.add(Rect::new(0.0, 0.0, size.width as f64, size.height as f64));
		region
	}

	/// Add `rect` (rounded out to whole pixels).
	pub fn add(&mut self, rect: Rect) {
		if !(rect.width() > 0.0 && rect.height() > 0.0) || !rect.is_finite() {
			return;
		}
		let mut rect = rect.expand();
		// Absorb everything it overlaps; the union may overlap more.
		loop {
			let before = self.rects.len();
			self.rects.retain(|r| {
				if overlaps(r, &rect) {
					rect = rect.union(*r);
					false
				} else {
					true
				}
			});
			if self.rects.len() == before {
				break;
			}
		}
		self.rects.push(rect);
		if self.rects.len() > MAX_RECTS {
			let bounds = self.bounds().unwrap_or(rect);
			self.rects.clear();
			self.rects.push(bounds);
		}
	}

	/// Add every rectangle of `other`.
	pub fn union(&mut self, other: &Region) {
		for &rect in &other.rects {
			self.add(rect);
		}
	}

	/// Keep only what's inside a `size` canvas.
	pub fn clip(&mut self, size: Dimensions<u32>) {
		let canvas = Rect::new(0.0, 0.0, size.width as f64, size.height as f64);
		self.rects = std::mem::take(&mut self.rects)
			.into_iter()
			.map(|r| r.intersect(canvas))
			.filter(|r| r.width() > 0.0 && r.height() > 0.0)
			.collect();
	}

	pub fn is_empty(&self) -> bool {
		self.rects.is_empty()
	}

	/// The rectangles, which don't overlap each other.
	pub fn rects(&self) -> &[Rect] {
		&self.rects
	}

	/// The smallest rectangle containing the whole region.
	pub fn bounds(&self) -> Option<Rect> {
		self.rects.iter().copied().reduce(|a, b| a.union(b))
	}

	/// Whether `rect` overlaps the region.
	pub fn intersects(&self, rect: Rect) -> bool {
		self.rects.iter().any(|r| overlaps(r, &rect))
	}

	/// Total area in pixels.
	pub fn area(&self) -> f64 {
		self.rects.iter().map(Rect::area).sum()
	}

	/// Whether the region is all of a `size` canvas.
	pub fn covers(&self, size: Dimensions<u32>) -> bool {
		self.area() >= size.width as f64 * size.height as f64
	}
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
	a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn overlapping_rects_merge_and_round_out() {
		let mut region = Region::new();
		region.add(Rect::new(0.5, 0.5, 10.2, 10.0));
		region.add(Rect::new(5.0, 5.0, 20.0, 20.0));
		region.add(Rect::new(40.0, 40.0, 50.0, 50.0));
		assert_eq!(region.rects(), [Rect::new(0.0, 0.0, 20.0, 20.0), Rect::new(40.0, 40.0, 50.0, 50.0)]);
	}

	#[test]
	fn many_rects_collapse() {
		let mut region = Region::new();
		for i in 0..20 {
			region.add(Rect::new(i as f64 * 10.0, 0.0, i as f64 * 10.0 + 5.0, 5.0));
		}
		assert_eq!(region.rects().len(), 1 + 3, "collapsed at 17, then 3 more");
		assert_eq!(region.bounds(), Some(Rect::new(0.0, 0.0, 195.0, 5.0)));
	}

	#[test]
	fn empty_and_infinite_rects_are_ignored() {
		let mut region = Region::new();
		region.add(Rect::new(1.0, 1.0, 1.0, 5.0));
		region.add(Rect::new(0.0, 0.0, f64::INFINITY, 1.0));
		assert!(region.is_empty());
	}
}

#[cfg(test)]
mod scene_tests {
	use super::*;
	use crate::color::Color;
	use crate::math::Affine;
	use crate::scene::{Path, Scene, rect};

	fn damage(scene: &Scene, since: u64) -> Vec<Rect> {
		let mut rects = scene.damage_since(since, Affine::IDENTITY).expect("tracked").rects().to_vec();
		rects.sort_by(|a, b| (a.x0, a.y0).partial_cmp(&(b.x0, b.y0)).unwrap());
		rects
	}

	#[test]
	fn nothing_changed_nothing_damaged() {
		let mut scene = Scene::new();
		scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED));
		let v = scene.version();
		assert!(damage(&scene, v).is_empty());
		let _ = &scene[scene.root()];
		assert!(damage(&scene, v).is_empty());
	}

	#[test]
	fn a_retained_change_damages_old_and_new_bounds() {
		let mut scene = Scene::new();
		let a = scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED));
		scene.add(scene.root(), Path::fill(&rect(100.0, 100.0, 10.0, 10.0), Color::RED));
		let v = scene.version();
		scene[a].transform = Affine::IDENTITY.translate(50, 0);
		assert_eq!(
			damage(&scene, v),
			[Rect::new(-1.0, -1.0, 11.0, 11.0), Rect::new(49.0, -1.0, 61.0, 11.0)]
		);
	}

	#[test]
	fn adds_and_removes_damage_their_bounds() {
		let mut scene = Scene::new();
		let v = scene.version();
		let a = scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED));
		assert_eq!(damage(&scene, v), [Rect::new(-1.0, -1.0, 11.0, 11.0)]);
		let v = scene.version();
		scene.remove(a);
		assert_eq!(damage(&scene, v), [Rect::new(-1.0, -1.0, 11.0, 11.0)]);
	}

	#[test]
	fn group_changes_damage_the_whole_subtree_through_the_view() {
		let mut scene = Scene::new();
		let g = scene.group(scene.root());
		scene.add(g, Path::fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED));
		scene.add(g, Path::fill(&rect(20.0, 0.0, 10.0, 10.0), Color::RED));
		let v = scene.version();
		scene[g].visible = false;
		let region = scene.damage_since(v, Affine::IDENTITY.scale(2)).unwrap();
		assert_eq!(region.rects(), [Rect::new(-1.0, -1.0, 61.0, 21.0)]);
	}

	#[test]
	fn unchanged_immediate_groups_report_no_damage() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		let build = |scene: &mut Scene, moved: f64| {
			let mut g = scene.draw(layer);
			g.keyed(1, |g| g.fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED));
			g.keyed(2, |g| g.fill(&rect(moved, 50.0, 10.0, 10.0), Color::BLUE));
			g.cached(&7u32, |g, _| g.fill(&rect(0.0, 100.0, 10.0, 10.0), Color::GREEN));
		};
		build(&mut scene, 0.0);
		let v = scene.version();
		build(&mut scene, 0.0);
		assert!(damage(&scene, v).is_empty(), "same output, no damage");

		let v = scene.version();
		build(&mut scene, 30.0);
		assert_eq!(
			damage(&scene, v),
			[Rect::new(-1.0, 49.0, 11.0, 61.0), Rect::new(29.0, 49.0, 41.0, 61.0)],
			"only the moved group"
		);
	}

	#[test]
	fn loose_content_and_vanished_groups() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		{
			let mut g = scene.draw(layer);
			g.fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED);
			g.keyed("gone", |g| g.fill(&rect(50.0, 0.0, 10.0, 10.0), Color::RED));
		}
		let v = scene.version();
		scene.draw(layer).fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED);
		assert_eq!(damage(&scene, v), [Rect::new(49.0, -1.0, 61.0, 11.0)], "loose part same");
	}

	#[test]
	fn an_undrawn_layer_reports_nothing_and_a_moved_layer_everything() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		scene.draw(layer).fill(&rect(0.0, 0.0, 10.0, 10.0), Color::RED);
		let v = scene.version();
		assert!(damage(&scene, v).is_empty());
		scene[layer].transform = Affine::IDENTITY.translate(20, 0);
		assert_eq!(
			damage(&scene, v),
			[Rect::new(-1.0, -1.0, 11.0, 11.0), Rect::new(19.0, -1.0, 31.0, 11.0)]
		);
	}

	#[test]
	fn unknown_damage_is_none() {
		let mut scene = Scene::new();
		let v = scene.version();
		scene.set_damage_tracking(false);
		assert!(scene.damage_since(v, Affine::IDENTITY).is_none());
		scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 1.0, 1.0), Color::RED));
		scene.set_damage_tracking(true);
		assert!(scene.damage_since(v, Affine::IDENTITY).is_none(), "changed while off");
		assert!(scene.damage_since(scene.version(), Affine::IDENTITY).is_some());

		let v = scene.version();
		for _ in 0..5000 {
			scene.invalidate(rect(0.0, 0.0, 1.0, 1.0));
		}
		assert!(scene.damage_since(v, Affine::IDENTITY).is_none(), "log trimmed");
		let recent = scene.version() - 10;
		assert_eq!(damage(&scene, recent), [Rect::new(-1.0, -1.0, 2.0, 2.0)]);
	}
}

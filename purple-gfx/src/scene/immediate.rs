//! Immediate layers: groups whose children are rebuilt in bulk.
//!
//! A build ([`Scene::draw`]) detaches the layer's children, the [`Builder`]
//! appends new ones, and when it is dropped whatever of the old children
//! wasn't reused is freed back to the arena. `cached` groups are reused
//! whole (moved from the old tree into the new one) while their inputs
//! hash the same.
//!
//! Identity is the call site (`#[track_caller]`), plus a key for `keyed`,
//! plus the identity of the enclosing `keyed`/`cached` group, plus how many
//! times that combination already came up in this build (so unkeyed loops
//! still get distinct identities, by position).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::{Index, IndexMut};
use std::panic::Location;

use vello_gpu::kurbo::{self, Rect, Shape, Stroke};

use super::node::hash_affine;
use super::{Group, Image, Kind, Node, NodeId, Path, Scene, Text};
use crate::color::{ImageOptions, Paint};
use crate::gpu::Texture;
use crate::math::{Affine, Dimensions};
use crate::text::{Fonts, TextLayout, TextStyle};

/// A handle to an immediate layer: a [`Group`] whose children are rebuilt
/// with [`Scene::draw`]. Index the scene with it (or with
/// [`group`](Self::group)) to change the group itself (transform,
/// opacity, …).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layer {
	group: NodeId<Group>,
}

impl Layer {
	/// The layer's group node. Don't [`add`](Scene::add) to it: the next
	/// build replaces its children.
	pub fn group(self) -> NodeId<Group> {
		self.group
	}
}

/// What a layer keeps between builds.
#[derive(Default)]
pub(crate) struct LayerState {
	/// `cached` groups of the last build, by identity.
	cache: HashMap<u64, CacheEntry>,
	/// Text laid out in the last build, by content.
	text: HashMap<u64, TextEntry>,
	/// What each `keyed`/`cached` group (and the loose content, id
	/// [`LOOSE`]) drew in the last build, for damage.
	records: HashMap<u64, Record>,
	/// Counts builds; entries remember the last build that used them.
	builds: u64,
}

struct CacheEntry {
	index: u32,
	generation: u32,
	/// Hash of the inputs the group was built from.
	deps: u64,
	used: u64,
	/// What the group draws, in its own coordinates (see [`Unit`]).
	output: u64,
	bounds: Option<Rect>,
	margin: f64,
}

/// What a group drew in a build, in layer coordinates.
#[derive(Clone, Copy, PartialEq)]
struct Record {
	/// Hash of what it drew and where.
	hash: u64,
	bounds: Option<Rect>,
	/// How far effects inside the layer spread it, in device pixels.
	margin: f64,
}

/// The record id of the content not inside any `keyed`/`cached` group.
const LOOSE: u64 = 0;

/// A `keyed`/`cached` group being built: a hash of what it draws and its
/// bounds, both in its own coordinates.
struct Unit {
	id: u64,
	hasher: DefaultHasher,
	bounds: Option<Rect>,
	/// How far effect groups spread what it draws, in device pixels.
	margin: f64,
	/// From the unit's coordinates to where drawing goes now.
	rel: kurbo::Affine,
	/// From the unit's coordinates to the layer's.
	start: kurbo::Affine,
}

impl Unit {
	fn new(id: u64, start: kurbo::Affine) -> Self {
		Self {
			id,
			hasher: DefaultHasher::new(),
			bounds: None,
			margin: 0.0,
			rel: kurbo::Affine::IDENTITY,
			start,
		}
	}

	fn grow(&mut self, bounds: Option<Rect>) {
		self.bounds = union(self.bounds, bounds);
	}
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
	match (a, b) {
		(Some(a), Some(b)) => Some(a.union(b)),
		(a, b) => a.or(b),
	}
}

struct TextEntry {
	layout: TextLayout,
	used: u64,
}

impl Scene {
	/// Add an immediate layer to `parent` (see [`Scene::draw`]).
	pub fn immediate(&mut self, parent: NodeId<Group>) -> Layer {
		let group = self.group(parent);
		self.layers.insert(group.index, LayerState::default());
		Layer { group }
	}

	/// Start a new build of `layer`: its children are replaced by what the
	/// returned [`Builder`] draws, once it is dropped. The layer's
	/// `cached` and `keyed` groups and laid-out text that this build doesn't
	/// use are dropped then too; a layer that isn't drawn keeps them all, so
	/// skipping frames never loses a cache.
	///
	/// Panics if the layer was removed.
	pub fn draw(&mut self, layer: Layer) -> Builder<'_> {
		let index = layer.group.index;
		assert!(
			self.arena.get(index, layer.group.generation).is_some(),
			"{layer:?} was removed from the scene"
		);
		let mut state = self.layers.remove(&index).expect("an immediate layer has its state");
		state.builds += 1;
		self.version += 1;
		let version = self.version;
		// Only the subtree stamp: the layer reports its own damage when the
		// build ends, instead of all of its new contents.
		let entry = self.arena.entry_mut(index);
		entry.subtree = version;
		let old = std::mem::take(&mut entry.children);
		if let Some(parent) = entry.parent {
			self.touch_ancestors(parent);
		}
		let track = self.tracking;
		Builder {
			scene: self,
			layer: index,
			parent: index,
			scope: 0,
			state,
			old,
			seen: HashMap::new(),
			track,
			transform: kurbo::Affine::IDENTITY,
			units: vec![Unit::new(LOOSE, kurbo::Affine::IDENTITY)],
			in_cached: 0,
			records: HashMap::new(),
			open_margin: 0.0,
		}
	}
}

impl Index<Layer> for Scene {
	type Output = Group;

	fn index(&self, layer: Layer) -> &Group {
		&self[layer.group]
	}
}

impl IndexMut<Layer> for Scene {
	fn index_mut(&mut self, layer: Layer) -> &mut Group {
		&mut self[layer.group]
	}
}

/// Draws one build of an immediate [`Layer`]; from [`Scene::draw`].
/// Everything drawn replaces the layer's previous contents when the builder
/// is dropped.
///
/// Drawing calls add nodes to the current group: the layer itself, or the
/// group of an enclosing [`group`](Self::group), [`transformed`](Self::transformed),
/// [`keyed`](Self::keyed) or [`cached`](Self::cached) call.
pub struct Builder<'s> {
	scene: &'s mut Scene,
	layer: u32,
	/// Where drawing goes.
	parent: u32,
	/// Identity of the innermost `keyed`/`cached` group (0 at the top).
	scope: u64,
	state: LayerState,
	/// The previous build's top-level nodes; freed at the end unless reused.
	old: Vec<u32>,
	/// How often each identity came up in this build.
	seen: HashMap<u64, u32>,
	/// Whether to hash and measure what's drawn (the scene tracks damage).
	track: bool,
	/// From where drawing goes now to the layer's coordinates.
	transform: kurbo::Affine,
	/// The groups being measured, innermost last; the first is [`LOOSE`].
	units: Vec<Unit>,
	/// How many `cached` groups we're inside: their contents are measured
	/// as part of them, with no records of their own.
	in_cached: u32,
	/// This build's records.
	records: HashMap<u64, Record>,
	/// How far the effect groups open around where drawing goes now spread
	/// it, in device pixels.
	open_margin: f64,
}

impl<'s> Builder<'s> {
	/// Add any node (a [`Path`], [`Text`], [`Image`] or an empty [`Group`]).
	pub fn add<K: Kind>(&mut self, node: K) {
		let node = node.into_node();
		self.measure(&node);
		self.scene.push_child(self.parent, node);
	}

	pub fn fill(&mut self, shape: &impl Shape, paint: impl Into<Paint>) {
		self.add(Path::fill(shape, paint));
	}

	pub fn stroke(&mut self, shape: &impl Shape, paint: impl Into<Paint>, stroke: &Stroke) {
		self.add(Path::stroke(shape, paint, stroke.clone()));
	}

	/// Draw `text` with its top-left corner at the transform's origin.
	/// Returns its size (before the transform).
	///
	/// The layout is cached by text and style, so text that stays the same
	/// from build to build is shaped only once.
	///
	/// Panics if the scene has no [fonts](Scene::with_fonts).
	pub fn text(&mut self, text: &str, style: &TextStyle, transform: Affine) -> Dimensions<f64> {
		let mut hasher = DefaultHasher::new();
		text.hash(&mut hasher);
		style.hash_into(&mut hasher);
		let key = hasher.finish();
		let builds = self.state.builds;
		let layout = match self.state.text.get_mut(&key) {
			Some(entry) => {
				entry.used = builds;
				entry.layout.clone()
			}
			None => {
				let fonts = self.scene.fonts.as_ref().expect(
					"Builder::text needs fonts: make the scene with Gpu::create_scene or Scene::with_fonts",
				);
				let layout = TextLayout::new(fonts, text, style);
				self.state.text.insert(
					key,
					TextEntry {
						layout: layout.clone(),
						used: builds,
					},
				);
				layout
			}
		};
		self.draw_text(&layout, transform)
	}

	/// Draw a layout you made yourself. Returns its size.
	pub fn draw_text(&mut self, layout: &TextLayout, transform: Affine) -> Dimensions<f64> {
		let size = layout.size();
		self.add(Text::from_layout(layout.clone()).with_transform(transform));
		size
	}

	/// Draw a texture with its top-left corner at the transform's origin.
	pub fn image(&mut self, texture: &Texture, transform: Affine) {
		self.image_with(texture, transform, ImageOptions::default());
	}

	pub fn image_with(&mut self, texture: &Texture, transform: Affine, options: ImageOptions) {
		self.add(Image::new(texture).with_options(options).with_transform(transform));
	}

	/// Draw into a child group with `group`'s transform, opacity, clip and blend.
	pub fn group(&mut self, group: Group, f: impl FnOnce(&mut Self)) {
		let transform = group.transform.0;
		let margin = group.effect_margin();
		let node = Node::Group(group);
		self.measure(&node);
		let (index, _) = self.scene.push_child(self.parent, node);
		self.open_margin += margin;
		self.within(index, self.scope, transform, f);
		self.open_margin -= margin;
	}

	/// Draw through `transform`. Short for a [`group`](Self::group) with
	/// only a transform.
	pub fn transformed(&mut self, transform: Affine, f: impl FnOnce(&mut Self)) {
		self.group(Group::new().with_transform(transform), f);
	}

	/// Draw a group whose identity is `key` (and this call site), e.g. one
	/// per entity: `for e in &enemies { g.keyed(e.id, |g| draw_enemy(g, e)) }`.
	///
	/// Its contents are rebuilt every time. The key keeps [`cached`](Self::cached)
	/// calls inside it apart from other keys' (and, from step 4 of the
	/// rewrite on, lets damage tracking compare it with its last build).
	#[track_caller]
	pub fn keyed(&mut self, key: impl Hash, f: impl FnOnce(&mut Self)) {
		let mut hasher = DefaultHasher::new();
		key.hash(&mut hasher);
		let id = self.identity(Location::caller(), Some(hasher.finish()));
		let (index, _) = self.scene.push_child(self.parent, Node::Group(Group::new()));
		if !self.track || self.in_cached > 0 {
			// Measured as part of the enclosing cached group.
			if let Some(unit) = self.units.last_mut().filter(|_| self.track) {
				id.hash(&mut unit.hasher);
			}
			self.within(index, id, kurbo::Affine::IDENTITY, f);
			return;
		}
		self.units.push(Unit::new(id, self.transform));
		self.within(index, id, kurbo::Affine::IDENTITY, f);
		let unit = self.units.pop().expect("pushed above");
		let (output, bounds) = (unit.hasher.finish(), unit.bounds);
		self.record(unit.id, output, bounds, unit.margin, unit.start);
	}

	/// Draw `f(builder, deps)` as a group that is reused, not rebuilt,
	/// while `deps` hashes the same as at the last build of this layer.
	///
	/// `f` is a plain function (a closure that captures nothing), so
	/// everything it draws comes from `deps`, and the cache can't go stale:
	/// `g.cached(&level, |g, level| draw_level(g, level))`.
	///
	/// Identity is this call site plus the enclosing `keyed`/`cached`
	/// group. Several calls from one call site (a loop) are told apart by
	/// order; wrap each in [`keyed`](Self::keyed) if the order changes,
	/// or they miss (they are still correct: a miss rebuilds).
	#[track_caller]
	pub fn cached<D: Hash + ?Sized>(&mut self, deps: &D, f: fn(&mut Builder<'_>, &D)) {
		let id = self.identity(Location::caller(), None);
		let mut hasher = DefaultHasher::new();
		deps.hash(&mut hasher);
		let deps_hash = hasher.finish();
		let builds = self.state.builds;

		if let Some(entry) = self.state.cache.get_mut(&id)
			&& entry.deps == deps_hash
			&& entry.used != builds
			&& self.scene.arena.get(entry.index, entry.generation).is_some()
		{
			entry.used = builds;
			let (index, output, bounds, margin) = (entry.index, entry.output, entry.bounds, entry.margin);
			self.reuse(index);
			// Effects around the call spread it too.
			self.place_cached(id, output, bounds, margin + self.open_margin);
			return;
		}

		let (index, generation) = self.scene.push_child(self.parent, Node::Group(Group::new()));
		// Measured on its own: margins from effects inside it only.
		let open_margin = std::mem::take(&mut self.open_margin);
		let (output, bounds, margin) = if self.track {
			self.units.push(Unit::new(id, self.transform));
			self.in_cached += 1;
			self.within(index, id, kurbo::Affine::IDENTITY, |g| f(g, deps));
			self.in_cached -= 1;
			let unit = self.units.pop().expect("pushed above");
			(unit.hasher.finish(), unit.bounds, unit.margin)
		} else {
			self.within(index, id, kurbo::Affine::IDENTITY, |g| f(g, deps));
			(0, None, 0.0)
		};
		self.open_margin = open_margin;
		self.state.cache.insert(
			id,
			CacheEntry {
				index,
				generation,
				deps: deps_hash,
				used: builds,
				output,
				bounds,
				margin,
			},
		);
		self.place_cached(id, output, bounds, margin + self.open_margin);
	}

	/// The fonts [`text`](Self::text) uses, if the scene has any.
	pub fn fonts(&self) -> Option<&Fonts> {
		self.scene.fonts.as_ref()
	}

	/// Draw into `group` (whose transform is `transform`) with identity
	/// `scope`, then come back out.
	fn within(&mut self, group: u32, scope: u64, transform: kurbo::Affine, f: impl FnOnce(&mut Self)) {
		let saved = (self.parent, self.scope, self.transform);
		let unit = self.units.len() - 1;
		let saved_rel = self.units[unit].rel;
		(self.parent, self.scope) = (group, scope);
		self.transform *= transform;
		self.units[unit].rel *= transform;
		f(self);
		self.units[unit].rel = saved_rel;
		(self.parent, self.scope, self.transform) = saved;
	}

	/// Add a node's look and bounds to the innermost unit.
	fn measure(&mut self, node: &Node) {
		if !self.track {
			return;
		}
		let unit = self.units.last_mut().expect("the loose unit is always there");
		hash_affine(unit.rel, &mut unit.hasher);
		node.hash_into(&mut unit.hasher);
		let bounds = node.leaf_bounds(unit.rel);
		unit.grow(bounds);
		if bounds.is_some() {
			unit.margin = unit.margin.max(self.open_margin);
		}
	}

	/// A cached group drew `output` within `bounds` (its own coordinates):
	/// record it, or add it to the enclosing cached group.
	fn place_cached(&mut self, id: u64, output: u64, bounds: Option<Rect>, margin: f64) {
		if !self.track {
			return;
		}
		if self.in_cached > 0 {
			let unit = self.units.last_mut().expect("inside a cached unit");
			output.hash(&mut unit.hasher);
			hash_affine(unit.rel, &mut unit.hasher);
			let bounds = bounds.map(|b| unit.rel.transform_rect_bbox(b));
			unit.grow(bounds);
			unit.margin = unit.margin.max(margin);
		} else {
			self.record(id, output, bounds, margin, self.transform);
		}
	}

	/// Keep what group `id` drew, placed by `start` in the layer.
	fn record(&mut self, id: u64, output: u64, bounds: Option<Rect>, margin: f64, start: kurbo::Affine) {
		let mut hasher = DefaultHasher::new();
		output.hash(&mut hasher);
		hash_affine(start, &mut hasher);
		let record = Record {
			hash: hasher.finish(),
			bounds: bounds.map(|b| start.transform_rect_bbox(b)),
			margin,
		};
		self.records.insert(id, record);
	}

	/// Compare this build's records with the last build's and log what
	/// differs as damage.
	fn log_damage(&mut self) {
		let loose = self.units.pop().expect("the loose unit is always there");
		let (output, bounds) = (loose.hasher.finish(), loose.bounds);
		self.record(LOOSE, output, bounds, loose.margin, kurbo::Affine::IDENTITY);
		let old = std::mem::replace(&mut self.state.records, std::mem::take(&mut self.records));
		let new = &self.state.records;
		let mut damage = Vec::new();
		let rect = |r: &Record| r.bounds.map(|b| (b, r.margin));
		for (id, record) in new {
			match old.get(id) {
				Some(previous) if previous == record => {}
				Some(previous) => damage.extend([rect(previous), rect(record)].into_iter().flatten()),
				None => damage.extend(rect(record)),
			}
		}
		for (id, previous) in &old {
			if !new.contains_key(id) {
				damage.extend(rect(previous));
			}
		}
		// Layer coordinates to scene; nothing shows under a hidden group.
		if let Some(transform) = self.scene.content_transform(self.layer) {
			let around = self.scene.margin_above(self.layer) + self.scene.subtree_margin_own(self.layer);
			for (bounds, margin) in damage {
				self.scene.log_rect(transform.transform_rect_bbox(bounds), margin + around);
			}
		}
	}

	/// The identity of a `keyed`/`cached` group drawn from `location`.
	fn identity(&mut self, location: &'static Location<'static>, key: Option<u64>) -> u64 {
		let mut hasher = DefaultHasher::new();
		self.scope.hash(&mut hasher);
		location.file().hash(&mut hasher);
		location.line().hash(&mut hasher);
		location.column().hash(&mut hasher);
		key.hash(&mut hasher);
		let base = hasher.finish();
		let seen = self.seen.entry(base).or_insert(0);
		let nth = *seen;
		*seen += 1;
		let mut hasher = DefaultHasher::new();
		base.hash(&mut hasher);
		nth.hash(&mut hasher);
		hasher.finish()
	}

	/// Move a node of the previous build (with its subtree) to the end of
	/// the current group.
	fn reuse(&mut self, index: u32) {
		let parent = self.scene.arena.entry(index).parent.expect("layer content has a parent");
		if parent == self.layer {
			// A top-level node of the previous build.
			self.old.retain(|&i| i != index);
		} else {
			self.scene.arena.entry_mut(parent).children.retain(|&i| i != index);
		}
		self.scene.arena.entry_mut(self.parent).children.push(index);
		self.scene.arena.entry_mut(index).parent = Some(self.parent);
	}
}

impl Drop for Builder<'_> {
	fn drop(&mut self) {
		if self.track {
			self.log_damage();
		} else {
			self.state.records.clear();
		}
		for index in std::mem::take(&mut self.old) {
			self.scene.free_subtree(index);
		}
		let builds = self.state.builds;
		let arena = &self.scene.arena;
		// Kept: groups used in this build, and groups inside a reused one
		// (still alive, though their own call didn't run). The rest were in
		// the previous build only, and were just freed.
		self.state
			.cache
			.retain(|_, e| e.used == builds || arena.get(e.index, e.generation).is_some());
		self.state.text.retain(|_, t| t.used == builds);
		let state = std::mem::take(&mut self.state);
		self.scene.layers.insert(self.layer, state);
	}
}

#[cfg(test)]
mod tests {
	use std::cell::Cell;

	use super::*;
	use crate::color::Color;
	use crate::scene::{circle, rect};

	thread_local! {
		static CALLS: Cell<u32> = const { Cell::new(0) };
	}

	fn calls() -> u32 {
		CALLS.with(Cell::get)
	}

	fn dots(g: &mut Builder, n: &u32) {
		CALLS.with(|c| c.set(c.get() + 1));
		for i in 0..*n {
			g.fill(&circle(i as f64, 0.0, 1.0), Color::RED);
		}
	}

	fn layer_children(scene: &Scene, layer: Layer) -> usize {
		scene.children(layer.group()).len()
	}

	#[test]
	fn a_build_replaces_the_children() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		{
			let mut g = scene.draw(layer);
			g.fill(&rect(0.0, 0.0, 1.0, 1.0), Color::RED);
			g.fill(&rect(0.0, 0.0, 1.0, 1.0), Color::RED);
		}
		assert_eq!(layer_children(&scene, layer), 2);
		scene.draw(layer).fill(&rect(0.0, 0.0, 1.0, 1.0), Color::RED);
		assert_eq!(layer_children(&scene, layer), 1);
		assert_eq!(scene.len(), 3, "root, layer, one rect");
	}

	#[test]
	fn rebuilding_reuses_arena_slots() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		for frame in 0..200 {
			let mut g = scene.draw(layer);
			for i in 0..50 {
				g.transformed(Affine::IDENTITY.translate(i, frame), |g| {
					g.fill(&circle(0.0, 0.0, 2.0), Color::RED);
				});
			}
		}
		// 2 + 100 live; the previous build's 100 are freed only after the
		// new one is made, so at most 200 more slots.
		assert!(scene.capacity() <= 2 + 200, "capacity {}", scene.capacity());
		assert_eq!(scene.len(), 102);
	}

	#[test]
	fn cached_reuses_until_deps_change() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		let start = calls();
		for n in [3, 3, 3, 4, 4] {
			let mut g = scene.draw(layer);
			g.fill(&rect(0.0, 0.0, 1.0, 1.0), Color::BLUE);
			g.cached(&n, dots);
		}
		assert_eq!(calls() - start, 2, "built for 3, then for 4");
		// root, layer, rect, cached group, 4 dots
		assert_eq!(scene.len(), 8);
	}

	#[test]
	fn skipped_builds_keep_the_cache() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		let start = calls();
		// One call site, so one identity.
		let build = |scene: &mut Scene| scene.draw(layer).cached(&5u32, dots);
		build(&mut scene);
		let version = scene.version();
		// Many frames without drawing the layer: nothing changes...
		assert!(!scene.changed_since(layer.group(), version));
		// ...and the next build still hits.
		build(&mut scene);
		assert_eq!(calls() - start, 1);
	}

	#[test]
	fn unused_cache_entries_are_evicted_per_build() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		let start = calls();
		let build = |scene: &mut Scene, draw: bool| {
			let mut g = scene.draw(layer);
			if draw {
				g.cached(&2u32, dots);
			}
		};
		build(&mut scene, true);
		build(&mut scene, false); // evicts it
		build(&mut scene, true); // so this misses
		assert_eq!(calls() - start, 2);
		assert_eq!(scene.len(), 2 + 1 + 2);
	}

	#[test]
	fn keyed_scopes_keep_loop_caches_apart() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		let start = calls();
		let build = |scene: &mut Scene, order: &[u32]| {
			let mut g = scene.draw(layer);
			for &id in order {
				g.keyed(id, |g| g.cached(&id, dots));
			}
		};
		build(&mut scene, &[1, 2, 3]);
		build(&mut scene, &[3, 1, 2]); // reordered: all hit
		assert_eq!(calls() - start, 3);
		build(&mut scene, &[3, 2]); // one gone
		assert_eq!(calls() - start, 3);
		// root, layer, 2 keyed groups each holding a cached group of id dots
		assert_eq!(scene.len(), 2 + 2 * 2 + 3 + 2);
	}

	#[test]
	fn nested_caches_survive_inside_a_reused_group() {
		fn outer(g: &mut Builder, n: &u32) {
			g.cached(n, dots);
		}
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		let start = calls();
		for _ in 0..3 {
			scene.draw(layer).cached(&2u32, outer);
		}
		assert_eq!(calls() - start, 1);
	}

	#[test]
	fn removing_a_layer_drops_its_state() {
		let mut scene = Scene::new();
		let layer = scene.immediate(scene.root());
		scene.draw(layer).cached(&1u32, dots);
		scene.remove(layer.group());
		assert!(scene.layers.is_empty());
		assert_eq!(scene.len(), 1);
	}

	#[test]
	fn layers_mix_with_retained_nodes() {
		let mut scene = Scene::new();
		let world = scene.immediate(scene.root());
		let hud = scene.add(scene.root(), Path::fill(&rect(0.0, 0.0, 5.0, 5.0), Color::WHITE));
		scene.draw(world).fill(&circle(0.0, 0.0, 1.0), Color::RED);
		scene[hud].paint = Color::BLUE.into();
		scene.draw(world).fill(&circle(0.0, 0.0, 1.0), Color::RED);
		assert!(scene.contains(hud));
		assert_eq!(scene.children(scene.root()).len(), 2);
	}
}

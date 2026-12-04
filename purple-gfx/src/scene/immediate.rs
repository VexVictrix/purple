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

use vello_gpu::kurbo::{Shape, Stroke};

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
	/// Counts builds; entries remember the last build that used them.
	builds: u64,
}

struct CacheEntry {
	index: u32,
	generation: u32,
	/// Hash of the inputs the group was built from.
	deps: u64,
	used: u64,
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
		let entry = self.arena.entry_mut(index);
		entry.changed = version;
		entry.subtree = version;
		let old = std::mem::take(&mut entry.children);
		if let Some(parent) = entry.parent {
			self.touch_ancestors(parent);
		}
		Builder {
			scene: self,
			layer: index,
			parent: index,
			scope: 0,
			state,
			old,
			seen: HashMap::new(),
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
}

impl<'s> Builder<'s> {
	/// Add any node (a [`Path`], [`Text`], [`Image`] or an empty [`Group`]).
	pub fn add<K: Kind>(&mut self, node: K) {
		self.scene.push_child(self.parent, node.into_node());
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
		let (index, _) = self.scene.push_child(self.parent, Node::Group(group));
		self.within(index, self.scope, f);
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
		self.within(index, id, f);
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
			let index = entry.index;
			self.reuse(index);
			return;
		}

		let (index, generation) = self.scene.push_child(self.parent, Node::Group(Group::new()));
		self.within(index, id, |g| f(g, deps));
		self.state.cache.insert(
			id,
			CacheEntry {
				index,
				generation,
				deps: deps_hash,
				used: builds,
			},
		);
	}

	/// The fonts [`text`](Self::text) uses, if the scene has any.
	pub fn fonts(&self) -> Option<&Fonts> {
		self.scene.fonts.as_ref()
	}

	/// Draw into `group` with identity `scope`, then come back out.
	fn within(&mut self, group: u32, scope: u64, f: impl FnOnce(&mut Self)) {
		let saved = (self.parent, self.scope);
		(self.parent, self.scope) = (group, scope);
		f(self);
		(self.parent, self.scope) = saved;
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

//! The scene graph: what to draw, kept between frames.
//!
//! A [`Scene`] is a tree of nodes: [`Group`]s with children, and leaves
//! that draw something ([`Path`], [`Text`], [`Image`]). A
//! [`Canvas`](crate::canvas::Canvas) renders it. A scene has no size and
//! no pixels: coordinates are scene units, which the canvas maps to pixels
//! with its [view](crate::canvas::Canvas::set_view) (one unit per pixel by
//! default).
//!
//! Add a node and you get a typed, `Copy` [`NodeId`]; index the scene with
//! it to read or change the node. Every change is recorded (see
//! [`Scene::version`]), so nothing is redrawn when nothing changed.
//!
//! ```
//! use purple_gfx::prelude::*;
//!
//! let mut scene = Scene::new();
//! let ui = scene.group(scene.root());
//! let button = scene.add(ui, Path::fill(&rounded_rect(10.0, 10.0, 80.0, 30.0, 4.0), Color::rgb(80, 80, 80)));
//!
//! scene[button].paint = Color::BLUE.into();
//! scene[ui].transform = Affine::IDENTITY.translate(0.0, 20.0);
//! scene.remove(button);
//! ```
//!
//! # Immediate layers
//!
//! For content that changes every frame (games), redrawing is simpler than
//! keeping nodes up to date. An immediate [`Layer`] is a group whose
//! children are replaced in bulk: [`Scene::draw`] starts a new build of it,
//! and everything the [`Builder`] emits replaces what was there. A layer
//! that isn't drawn keeps its last build.
//!
//! ```
//! use purple_gfx::prelude::*;
//!
//! #[derive(Hash)]
//! struct Level {
//!     walls: Vec<[i32; 4]>,
//! }
//!
//! fn draw_level(g: &mut Builder, level: &Level) {
//!     for &[x, y, w, h] in &level.walls {
//!         g.fill(&rect(x as f64, y as f64, w as f64, h as f64), Color::rgb(60, 60, 60));
//!     }
//! }
//!
//! let mut scene = Scene::new();
//! let game = scene.immediate(scene.root());
//! let level = Level { walls: vec![[0, 0, 10, 100]] };
//!
//! // Every frame:
//! let mut g = scene.draw(game);
//! g.fill(&circle(50.0, 50.0, 20.0), Color::RED);
//! // Rebuilt only when `level` changes: everything it draws comes through
//! // `deps`, since the function can't capture anything.
//! g.cached(&level, |g, level| draw_level(g, level));
//! ```
//!
//! Retained nodes and immediate layers mix freely: both are nodes of one
//! tree (a retained HUD over an immediate world, say).
//!
//! Shapes are kurbo's types; the functions re-exported here (`rect`,
//! `circle`, …) are short constructors for them.

mod arena;
mod damage;
mod handle;
mod immediate;
mod node;
mod shape;

pub use damage::Region;
pub use handle::NodeId;
pub use immediate::{Builder, Layer};
pub use node::{Geometry, Group, Image, Kind, LayerEffect, Node, Path, PathStyle, Text};
pub use shape::*;
pub use vello_gpu::peniko::{BlendMode, Compose, Mix};

pub(crate) use arena::Entry;
use arena::Arena;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::ops::{Index, IndexMut};
use std::sync::Arc as StdArc;

use vello_gpu::kurbo;

use crate::text::Fonts;
use immediate::LayerState;

/// A tree of nodes to draw. See the [module docs](self).
pub struct Scene {
	arena: Arena,
	/// Bumped by every change; nodes record the version they changed at.
	version: u64,
	/// For text drawn in immediate layers.
	fonts: Option<Fonts>,
	/// Immediate layers' caches, by the slot of the layer's group. Taken out
	/// while a layer is being built.
	layers: HashMap<u32, LayerState>,
	/// Whether changes record damage (see [`Scene::set_damage_tracking`]).
	tracking: bool,
	/// Scene-space bounds of what changes covered *before* they happened
	/// (removed nodes, old positions, immediate layers' changed groups),
	/// with the version of the change and how far effects spread it (device
	/// pixels). New bounds come from the version stamps when damage is
	/// asked for.
	damage_log: VecDeque<(u64, Rect, f64)>,
	/// Damage since a version before this one is unknown (the log was
	/// trimmed, or tracking was off).
	damage_floor: u64,
	/// What [`Scene::invalidate`] marked (scene space), by version, kept
	/// whether or not damage is tracked: cached effect layers need it.
	invalidations: VecDeque<(u64, Rect)>,
	/// Invalidations before this version were dropped.
	invalidations_floor: u64,
	/// Identifies this scene to the canvases that render it (they keep a
	/// `Weak` of it): no global id counter needed.
	token: StdArc<()>,
}

/// Past this many entries the oldest half of the damage log is dropped;
/// a canvas that last rendered before them redraws everything.
const DAMAGE_LOG_MAX: usize = 4096;

/// Past this many, the oldest half of the invalidations are dropped.
const INVALIDATIONS_MAX: usize = 256;

/// The root group is always slot 0, generation 0, and is never removed.
const ROOT: u32 = 0;

impl Default for Scene {
	fn default() -> Self {
		Self::new()
	}
}

impl Scene {
	/// An empty scene: just its root group.
	pub fn new() -> Self {
		let mut arena = Arena::default();
		let (index, _) = arena.insert(Entry {
			node: Node::Group(Group::new()),
			parent: None,
			children: Vec::new(),
			changed: 0,
			subtree: 0,
		});
		debug_assert_eq!(index, ROOT);
		Self {
			arena,
			version: 0,
			fonts: None,
			layers: HashMap::new(),
			tracking: true,
			damage_log: VecDeque::new(),
			damage_floor: 0,
			invalidations: VecDeque::new(),
			invalidations_floor: 0,
			token: StdArc::new(()),
		}
	}

	/// An empty scene whose immediate layers draw text with `fonts` (see
	/// [`Builder::text`]). [`Gpu::create_scene`](crate::gpu::Gpu::create_scene)
	/// gives one with the GPU's fonts.
	pub fn with_fonts(fonts: Fonts) -> Self {
		let mut scene = Self::new();
		scene.fonts = Some(fonts);
		scene
	}

	pub fn set_fonts(&mut self, fonts: Fonts) {
		self.fonts = Some(fonts);
	}

	pub fn fonts(&self) -> Option<&Fonts> {
		self.fonts.as_ref()
	}

	/// The group everything else is in. It can be changed (a transform on
	/// it moves the whole scene) but not removed.
	pub fn root(&self) -> NodeId<Group> {
		NodeId::new(ROOT, 0)
	}

	/// Add `node` as `parent`'s last child (drawn on top of its siblings).
	///
	/// Panics if `parent` was removed.
	pub fn add<K: Kind>(&mut self, parent: NodeId<Group>, node: K) -> NodeId<K> {
		let len = self.group_entry(parent).children.len();
		self.insert(parent, len, node)
	}

	/// Add `node` as `parent`'s child at `index` in drawing order (0 is
	/// drawn first, below the rest).
	///
	/// Panics if `parent` was removed or `index` is past its last child.
	pub fn insert<K: Kind>(&mut self, parent: NodeId<Group>, index: usize, node: K) -> NodeId<K> {
		let parent_index = parent.index;
		assert!(
			index <= self.group_entry(parent).children.len(),
			"Scene::insert: index {index} is past the end of {parent:?}'s children"
		);
		self.version += 1;
		let (slot, generation) = self.arena.insert(Entry {
			node: node.into_node(),
			parent: Some(parent_index),
			children: Vec::new(),
			changed: self.version,
			subtree: self.version,
		});
		self.arena.entry_mut(parent_index).children.insert(index, slot);
		self.touch_ancestors(parent_index);
		NodeId::new(slot, generation)
	}

	/// Add an empty [`Group`] to `parent`. Short for `scene.add(parent, Group::new())`.
	pub fn group(&mut self, parent: NodeId<Group>) -> NodeId<Group> {
		self.add(parent, Group::new())
	}

	/// Remove a node and, if it is a group, everything in it. Returns the
	/// node, or `None` if it was already removed or isn't of kind `K`
	/// (nothing is removed then). Handles to removed nodes stop working.
	///
	/// Panics if `id` is the root.
	pub fn remove<K: Kind>(&mut self, id: NodeId<K>) -> Option<K> {
		assert!(id.index != ROOT, "Scene::remove: the root group can't be removed");
		let entry = self.arena.get(id.index, id.generation)?;
		K::get(&entry.node)?;
		let parent = entry.parent.expect("non-root nodes have a parent");
		self.version += 1;
		self.log_old_bounds(id.index);
		self.arena.entry_mut(parent).children.retain(|&c| c != id.index);
		self.touch_ancestors(parent);
		let node = self.free_subtree(id.index);
		K::from_node(node)
	}

	/// Remove every child of `group` (and everything in them).
	pub fn clear(&mut self, group: NodeId<Group>) {
		if self.group_entry(group).children.is_empty() {
			return;
		}
		self.version += 1;
		let children = self.group_entry(group).children.clone();
		for &child in &children {
			self.log_old_bounds(child);
		}
		self.group_entry_mut(group).children.clear();
		for child in children {
			self.free_subtree(child);
		}
		self.touch_ancestors(group.index);
	}

	/// Move a node (and its subtree) to the end of `parent`'s children.
	/// Moving within the same parent brings it to the top.
	///
	/// Panics if either handle is stale, `id` is the root, or `parent` is
	/// `id` itself or inside it.
	pub fn move_to<K: Kind>(&mut self, id: NodeId<K>, parent: NodeId<Group>) {
		assert!(id.index != ROOT, "Scene::move_to: the root group can't be moved");
		let old_parent = self.entry(id.erase()).parent.expect("non-root nodes have a parent");
		self.group_entry(parent);
		let mut ancestor = Some(parent.index);
		while let Some(a) = ancestor {
			assert!(a != id.index, "Scene::move_to: {parent:?} is inside {id:?}");
			ancestor = self.arena.entry(a).parent;
		}
		self.version += 1;
		self.log_old_bounds(id.index);
		self.arena.entry_mut(old_parent).children.retain(|&c| c != id.index);
		self.arena.entry_mut(parent.index).children.push(id.index);
		let entry = self.arena.entry_mut(id.index);
		entry.parent = Some(parent.index);
		// Its new place is new bounds.
		entry.changed = self.version;
		entry.subtree = self.version;
		self.touch_ancestors(old_parent);
		self.touch_ancestors(parent.index);
	}

	/// The node, or `None` if it was removed or isn't of kind `K`.
	pub fn get<K: Kind>(&self, id: NodeId<K>) -> Option<&K> {
		K::get(&self.arena.get(id.index, id.generation)?.node)
	}

	/// The node, to change it (the change is recorded); `None` if it was
	/// removed or isn't of kind `K`.
	pub fn get_mut<K: Kind>(&mut self, id: NodeId<K>) -> Option<&mut K> {
		let entry = self.arena.get(id.index, id.generation)?;
		K::get(&entry.node)?;
		self.version += 1;
		self.log_old_bounds(id.index);
		let version = self.version;
		let entry = self.arena.entry_mut(id.index);
		entry.changed = version;
		entry.subtree = version;
		if let Some(parent) = entry.parent {
			self.touch_ancestors(parent);
		}
		K::get_mut(&mut self.arena.entry_mut(id.index).node)
	}

	/// Whether the node is still in the scene.
	pub fn contains<K>(&self, id: NodeId<K>) -> bool {
		self.arena.get(id.index, id.generation).is_some()
	}

	/// A group's children, in drawing order (bottom first).
	pub fn children(&self, group: NodeId<Group>) -> impl ExactSizeIterator<Item = NodeId<Node>> + '_ {
		self.group_entry(group)
			.children
			.iter()
			.map(|&c| NodeId::new(c, self.arena.generation(c)))
	}

	/// The group a node is in; `None` for the root or a removed node.
	pub fn parent<K>(&self, id: NodeId<K>) -> Option<NodeId<Group>> {
		let parent = self.arena.get(id.index, id.generation)?.parent?;
		Some(NodeId::new(parent, self.arena.generation(parent)))
	}

	/// Nodes in the scene, the root included.
	pub fn len(&self) -> usize {
		self.arena.len()
	}

	/// Always `false`: the root is always there. (For clippy's `len` rule.)
	pub fn is_empty(&self) -> bool {
		false
	}

	/// Slots the scene has allocated, used or free. Removed nodes' slots
	/// are reused, so this stops growing once the scene stops growing.
	pub fn capacity(&self) -> usize {
		self.arena.capacity()
	}

	/// A number that grows with every change to the scene (adding,
	/// removing, moving or changing a node, or getting one mutably). If it is
	/// the same as at the last render, the scene looks the same.
	pub fn version(&self) -> u64 {
		self.version
	}

	/// Whether anything in `node`'s subtree (itself included) changed
	/// after `version`. `false` for a removed node.
	pub fn changed_since<K>(&self, node: NodeId<K>, version: u64) -> bool {
		self.arena
			.get(node.index, node.generation)
			.is_some_and(|e| e.subtree > version)
	}

	/// Whether changes record damage, so a canvas can redraw only what
	/// changed (on by default). Turn it off for scenes that change all over
	/// every frame (games): changes then cost nothing extra, and every
	/// render redraws everything. Turning it back on makes the next render
	/// of every canvas a full one.
	pub fn set_damage_tracking(&mut self, on: bool) {
		if on && !self.tracking {
			self.damage_floor = self.version;
		}
		if !on {
			self.damage_log.clear();
		}
		self.tracking = on;
	}

	pub fn damage_tracking(&self) -> bool {
		self.tracking
	}

	/// Mark `rect` (scene units) as changed, for changes the scene can't
	/// see: new pixels in a texture an [`Image`] shows, say.
	///
	/// This doesn't know which nodes are there, so it doesn't spread by the
	/// [reach](crate::shader::Reach) of effects around them. For an
	/// [`Image`] inside a group with effects, [`touch`](Self::touch) the node.
	pub fn invalidate(&mut self, rect: Rect) {
		self.version += 1;
		self.log_rect(rect, 0.0);
		if self.invalidations.len() >= INVALIDATIONS_MAX {
			let drop = INVALIDATIONS_MAX / 2;
			self.invalidations_floor = self.invalidations[drop - 1].0;
			self.invalidations.drain(..drop);
		}
		self.invalidations.push_back((self.version, rect));
		self.arena.entry_mut(ROOT).subtree = self.version;
	}

	/// Record a change to `id` without changing it: it is redrawn as if it
	/// had changed. For nodes whose look changed outside the scene, like an
	/// [`Image`] whose texture got new pixels. Does nothing if it was removed.
	pub fn touch<K: Kind>(&mut self, id: NodeId<K>) {
		let _ = self.get_mut(id);
	}

	/// What [`invalidate`](Self::invalidate) marked after `version`, in
	/// scene space; `None` if that's no longer known.
	pub(crate) fn invalidated_since(&self, version: u64) -> Option<impl Iterator<Item = Rect> + '_> {
		if version < self.invalidations_floor {
			return None;
		}
		Some(
			self.invalidations
				.iter()
				.rev()
				.take_while(move |&&(v, _)| v > version)
				.map(|&(_, rect)| rect),
		)
	}

	/// The generation of the node in slot `index`.
	pub(crate) fn generation_at(&self, index: u32) -> u32 {
		self.arena.generation(index)
	}

	/// What changed after `version`, in the device space of a canvas with
	/// `view` (unclipped). `None` if that isn't known: damage tracking is
	/// off, or was off then, or so much changed since that the record was
	/// trimmed. Then everything should be redrawn.
	pub fn damage_since(&self, version: u64, view: crate::math::Affine) -> Option<Region> {
		if !self.tracking || version < self.damage_floor {
			return None;
		}
		let mut rects = Vec::new();
		// Old bounds, logged when the changes happened.
		for &(v, rect, margin) in self.damage_log.iter().rev() {
			if v <= version {
				break;
			}
			rects.push((rect, margin));
		}
		// New bounds, from the version stamps.
		self.collect_new_bounds(ROOT, kurbo::Affine::IDENTITY, 0.0, version, &mut rects);
		let mut region = Region::new();
		for (rect, margin) in rects {
			if !margin.is_finite() {
				// Under a global effect: everything.
				return None;
			}
			// A pixel of slack for antialiasing, plus the effects' reach.
			let pad = 1.0 + margin;
			region.add(view.0.transform_rect_bbox(rect).inflate(pad, pad));
		}
		Some(region)
	}

	/// For canvases: tells this scene apart from others.
	pub(crate) fn token(&self) -> &StdArc<()> {
		&self.token
	}

	/// The scene-space bounds of `index`'s subtree, through `parent`
	/// (its parent's scene transform). `None` if nothing in it draws.
	fn subtree_bounds(&self, index: u32, parent: kurbo::Affine) -> Option<Rect> {
		let entry = self.arena.entry(index);
		let Node::Group(group) = &entry.node else {
			return entry.node.leaf_bounds(parent);
		};
		if !group.visible {
			return None;
		}
		let transform = parent * group.transform.0;
		let bounds = entry
			.children
			.iter()
			.filter_map(|&c| self.subtree_bounds(c, transform))
			.reduce(|a, b| a.union(b))?;
		match &group.clip {
			Some(clip) => {
				let clipped = bounds.intersect(transform.transform_rect_bbox(kurbo::Shape::bounding_box(clip)));
				(clipped.width() > 0.0 && clipped.height() > 0.0).then_some(clipped)
			}
			None => Some(bounds),
		}
	}

	/// The scene transform of `index`'s parent, or `None` if an ancestor
	/// is hidden (nothing under it draws).
	fn parent_transform(&self, index: u32) -> Option<kurbo::Affine> {
		let mut transform = kurbo::Affine::IDENTITY;
		let mut at = self.arena.entry(index).parent;
		while let Some(i) = at {
			let entry = self.arena.entry(i);
			if let Node::Group(group) = &entry.node {
				if !group.visible {
					return None;
				}
				transform = group.transform.0 * transform;
			}
			at = entry.parent;
		}
		Some(transform)
	}

	/// The scene transform of what's drawn inside group `index`.
	pub(crate) fn content_transform(&self, index: u32) -> Option<kurbo::Affine> {
		let Node::Group(group) = &self.arena.entry(index).node else {
			return None;
		};
		if !group.visible {
			return None;
		}
		Some(self.parent_transform(index)? * group.transform.0)
	}

	/// Before `index` changes: log where it was.
	fn log_old_bounds(&mut self, index: u32) {
		if !self.tracking {
			return;
		}
		if let Some(rect) = self.parent_transform(index).and_then(|t| self.subtree_bounds(index, t)) {
			let margin = self.margin_above(index) + self.subtree_margin(index);
			self.log_rect(rect, margin);
		}
	}

	/// How far the effects of `index`'s ancestors spread what it draws,
	/// in device pixels.
	pub(crate) fn margin_above(&self, index: u32) -> f64 {
		let mut margin = 0.0;
		let mut at = self.arena.entry(index).parent;
		while let Some(i) = at {
			let entry = self.arena.entry(i);
			if let Node::Group(group) = &entry.node {
				margin += group.effect_margin();
			}
			at = entry.parent;
		}
		margin
	}

	/// How far effects in `index`'s subtree (its own included) spread what
	/// the subtree draws: the widest chain of nested effect groups.
	pub(crate) fn subtree_margin(&self, index: u32) -> f64 {
		let entry = self.arena.entry(index);
		let Node::Group(group) = &entry.node else {
			return 0.0;
		};
		let inner = entry
			.children
			.iter()
			.map(|&c| self.subtree_margin(c))
			.fold(0.0, f64::max);
		group.effect_margin() + inner
	}

	/// The effect margin of group `index` itself (not its subtree).
	pub(crate) fn subtree_margin_own(&self, index: u32) -> f64 {
		match &self.arena.entry(index).node {
			Node::Group(group) => group.effect_margin(),
			_ => 0.0,
		}
	}

	/// Log `rect` (scene space), spread `margin` device pixels by effects,
	/// as damage at the current version.
	pub(crate) fn log_rect(&mut self, rect: Rect, margin: f64) {
		if !self.tracking {
			return;
		}
		if self.damage_log.len() >= DAMAGE_LOG_MAX {
			let (version, ..) = self.damage_log[DAMAGE_LOG_MAX / 2 - 1];
			self.damage_floor = self.damage_floor.max(version);
			self.damage_log.drain(..DAMAGE_LOG_MAX / 2);
		}
		self.damage_log.push_back((self.version, rect, margin));
	}

	/// Push the current bounds of everything that changed after `version`.
	/// Immediate layers' contents are skipped: their builds log their own
	/// damage.
	/// `margin` is how far the effects of the groups above spread it.
	fn collect_new_bounds(
		&self,
		index: u32,
		parent: kurbo::Affine,
		margin: f64,
		version: u64,
		out: &mut Vec<(Rect, f64)>,
	) {
		let entry = self.arena.entry(index);
		if entry.subtree <= version {
			return;
		}
		if entry.changed > version {
			if let Some(bounds) = self.subtree_bounds(index, parent) {
				out.push((bounds, margin + self.subtree_margin(index)));
			}
			return;
		}
		if self.layers.contains_key(&index) {
			return;
		}
		if let Node::Group(group) = &entry.node {
			if !group.visible {
				return;
			}
			let transform = parent * group.transform.0;
			let margin = margin + group.effect_margin();
			for &child in &entry.children {
				self.collect_new_bounds(child, transform, margin, version, out);
			}
		}
	}

	/// For the renderer: a live entry by index.
	pub(crate) fn entry_at(&self, index: u32) -> &Entry {
		self.arena.entry(index)
	}

	fn entry(&self, id: NodeId<Node>) -> &Entry {
		self.arena
			.get(id.index, id.generation)
			.unwrap_or_else(|| panic!("{id:?} was removed from the scene"))
	}

	fn group_entry(&self, id: NodeId<Group>) -> &Entry {
		let entry = self.entry(id.erase());
		assert!(matches!(entry.node, Node::Group(_)), "{id:?} is no longer a group");
		entry
	}

	fn group_entry_mut(&mut self, id: NodeId<Group>) -> &mut Entry {
		self.group_entry(id);
		self.arena.entry_mut(id.index)
	}

	/// Record a change in `index`'s subtree at the current version, up to the root.
	fn touch_ancestors(&mut self, index: u32) {
		let version = self.version;
		let mut at = Some(index);
		while let Some(i) = at {
			let entry = self.arena.entry_mut(i);
			if entry.subtree == version {
				// Already recorded up from here.
				break;
			}
			entry.subtree = version;
			at = entry.parent;
		}
	}

	/// Free `index` and everything under it; returns `index`'s node. An
	/// immediate layer among them loses its caches.
	fn free_subtree(&mut self, index: u32) -> Node {
		let entry = self.arena.remove(index);
		let has_layers = !self.layers.is_empty();
		if has_layers {
			self.layers.remove(&index);
		}
		let mut stack = entry.children;
		while let Some(i) = stack.pop() {
			if has_layers {
				self.layers.remove(&i);
			}
			stack.extend(self.arena.remove(i).children);
		}
		entry.node
	}

	/// Append a node to `parent`'s children, stamped with the current
	/// version. The caller stamps the ancestors.
	fn push_child(&mut self, parent: u32, node: Node) -> (u32, u32) {
		let version = self.version;
		let (index, generation) = self.arena.insert(Entry {
			node,
			parent: Some(parent),
			children: Vec::new(),
			changed: version,
			subtree: version,
		});
		self.arena.entry_mut(parent).children.push(index);
		(index, generation)
	}
}

impl<K: Kind> Index<NodeId<K>> for Scene {
	type Output = K;

	/// Panics if the node was removed or isn't of kind `K`; see [`Scene::get`].
	fn index(&self, id: NodeId<K>) -> &K {
		self.get(id)
			.unwrap_or_else(|| panic!("{id:?} was removed from the scene or changed kind"))
	}
}

impl<K: Kind> IndexMut<NodeId<K>> for Scene {
	/// Records the change. Panics if the node was removed or isn't of kind
	/// `K`; see [`Scene::get_mut`].
	fn index_mut(&mut self, id: NodeId<K>) -> &mut K {
		match self.get_mut(id) {
			Some(node) => node,
			None => panic!("{id:?} was removed from the scene or changed kind"),
		}
	}
}

impl fmt::Debug for Scene {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Scene")
			.field("nodes", &self.len())
			.field("version", &self.version)
			.field("layers", &self.layers.len())
			.finish_non_exhaustive()
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::color::Color;

	fn dot() -> Path {
		Path::fill(&circle(0.0, 0.0, 1.0), Color::RED)
	}

	#[test]
	fn add_index_remove() {
		let mut scene = Scene::new();
		let a = scene.add(scene.root(), dot());
		scene[a].paint = Color::BLUE.into();
		assert!(matches!(scene[a].paint, crate::color::Paint::Solid(c) if c == Color::BLUE));
		assert!(scene.remove(a).is_some());
		assert!(!scene.contains(a));
		assert!(scene.get(a).is_none());
		assert!(scene.remove(a).is_none());
	}

	#[test]
	fn stale_handles_miss_reused_slots() {
		let mut scene = Scene::new();
		let a = scene.add(scene.root(), dot());
		scene.remove(a);
		let b = scene.add(scene.root(), dot());
		assert_eq!(a.index, b.index, "slot reused");
		assert!(scene.get(a).is_none());
		assert!(scene.get(b).is_some());
	}

	#[test]
	fn wrong_kind_is_none() {
		let mut scene = Scene::new();
		let a = scene.add(scene.root(), dot());
		assert!(scene.get(a.cast::<Group>()).is_none());
		assert!(scene.get(a.erase()).is_some());
	}

	#[test]
	fn removing_a_group_frees_its_subtree() {
		let mut scene = Scene::new();
		let g = scene.group(scene.root());
		let inner = scene.group(g);
		let leaf = scene.add(inner, dot());
		assert_eq!(scene.len(), 4);
		scene.remove(g);
		assert_eq!(scene.len(), 1);
		assert!(!scene.contains(leaf));
		assert_eq!(scene.children(scene.root()).len(), 0);
	}

	#[test]
	fn capacity_stays_flat_when_nodes_come_and_go() {
		let mut scene = Scene::new();
		let g = scene.group(scene.root());
		for _ in 0..100 {
			for _ in 0..10 {
				scene.add(g, dot());
			}
			scene.clear(g);
		}
		assert_eq!(scene.capacity(), 12);
	}

	#[test]
	fn insert_order_and_move() {
		let mut scene = Scene::new();
		let root = scene.root();
		let a = scene.add(root, dot()).erase();
		let b = scene.add(root, dot()).erase();
		let c = scene.insert(root, 0, dot()).erase();
		assert_eq!(scene.children(root).collect::<Vec<_>>(), [c, a, b]);
		let g = scene.group(root);
		scene.move_to(a, g);
		assert_eq!(scene.children(root).collect::<Vec<_>>(), [c, b, g.erase()]);
		assert_eq!(scene.parent(a), Some(g));
	}

	#[test]
	#[should_panic(expected = "is inside")]
	fn moving_into_own_subtree_panics() {
		let mut scene = Scene::new();
		let g = scene.group(scene.root());
		let inner = scene.group(g);
		scene.move_to(g, inner);
	}

	#[test]
	fn changes_are_versioned() {
		let mut scene = Scene::new();
		let left = scene.group(scene.root());
		let right = scene.group(scene.root());
		let dot_id = scene.add(left, dot());
		let v = scene.version();
		assert!(!scene.changed_since(scene.root(), v));

		scene[dot_id].transform = Affine::IDENTITY.translate(1.0, 0.0);
		assert!(scene.changed_since(dot_id, v));
		assert!(scene.changed_since(left, v));
		assert!(scene.changed_since(scene.root(), v));
		assert!(!scene.changed_since(right, v));

		let v = scene.version();
		let _ = &scene[dot_id];
		assert_eq!(scene.version(), v, "reading changes nothing");

		scene.remove(dot_id);
		assert!(scene.changed_since(left, v), "removal is a change of the parent");
	}

	use crate::math::Affine;
}

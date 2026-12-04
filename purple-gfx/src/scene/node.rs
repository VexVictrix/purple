//! What a scene is made of.

use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use vello_gpu::kurbo::{self, BezPath, Join, PathEl, Rect, Shape, Stroke};
use vello_gpu::peniko::BlendMode;

use crate::color::{ImageOptions, Paint};
use crate::gpu::Texture;
use crate::math::Affine;
use crate::shader::{Effect, EffectParams};
use crate::text::{Fonts, TextLayout, TextStyle};

/// Curve flattening tolerance for turning shapes into paths, in scene units.
pub(crate) const TOLERANCE: f64 = 0.1;

/// One node of a [`Scene`](super::Scene).
#[derive(Clone, Debug)]
pub enum Node {
	Group(Group),
	Path(Path),
	Text(Text),
	Image(Image),
}

/// A node with children. Its transform, opacity, clip and blend mode apply
/// to all of them, and an invisible group hides them all.
///
/// A group with full opacity, no clip, a normal blend and no effects costs
/// nothing: its children are drawn straight into its parent. Otherwise its
/// children are drawn together as one layer, then blended into the parent.
///
/// [`effects`](Self::effects) run on that layer in order, after its children
/// are drawn and before opacity, clip and blend: the group is rendered
/// into a texture of its own (as much of it as can be seen, plus each
/// effect's [reach](crate::shader::Reach)), the effects process it, and
/// the result is drawn in its place.
#[derive(Clone, Debug)]
pub struct Group {
	/// Maps the children's coordinates to the parent's.
	pub transform: Affine,
	/// 0.0 (invisible) to 1.0, applied to the children as a whole.
	pub opacity: f32,
	/// Children are only drawn inside this path (in the group's own
	/// coordinates, i.e. after `transform`).
	pub clip: Option<BezPath>,
	/// How the children, as one layer, combine with what's below.
	pub blend: BlendMode,
	/// `false` hides the group and everything in it.
	pub visible: bool,
	/// Run on the group's pixels, in order (see the type docs).
	pub effects: Vec<LayerEffect>,
}

/// An [`Effect`] on a [`Group`], with its parameters.
#[derive(Clone, Debug)]
pub struct LayerEffect {
	pub effect: Effect,
	/// The effect's uniform (see [`Canvas::apply_effect`](crate::canvas::Canvas::apply_effect)).
	pub params: Vec<u8>,
}

impl LayerEffect {
	pub fn new<P: EffectParams + ?Sized>(effect: &Effect, params: &P) -> Self {
		Self {
			effect: effect.clone(),
			params: params.effect_bytes().into_owned(),
		}
	}

	/// Replace the parameters.
	pub fn set_params<P: EffectParams + ?Sized>(&mut self, params: &P) {
		self.params = params.effect_bytes().into_owned();
	}
}

impl Default for Group {
	fn default() -> Self {
		Self {
			transform: Affine::IDENTITY,
			opacity: 1.0,
			clip: None,
			blend: BlendMode::default(),
			visible: true,
			effects: Vec::new(),
		}
	}
}

impl Group {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn with_transform(mut self, transform: Affine) -> Self {
		self.transform = transform;
		self
	}

	pub fn with_opacity(mut self, opacity: f32) -> Self {
		self.opacity = opacity;
		self
	}

	pub fn with_clip(mut self, shape: &impl Shape) -> Self {
		self.clip = Some(shape.to_path(TOLERANCE));
		self
	}

	pub fn with_blend(mut self, blend: impl Into<BlendMode>) -> Self {
		self.blend = blend.into();
		self
	}

	pub fn hidden(mut self) -> Self {
		self.visible = false;
		self
	}

	/// Add an effect to run on the group's pixels, after those already there.
	pub fn with_effect<P: EffectParams + ?Sized>(mut self, effect: &Effect, params: &P) -> Self {
		self.effects.push(LayerEffect::new(effect, params));
		self
	}

	/// Whether the children must be drawn as a layer of their own.
	pub(crate) fn needs_layer(&self) -> bool {
		self.opacity < 1.0 || self.clip.is_some() || self.blend != BlendMode::default()
	}

	/// How far, in pixels, the effects can spread what's drawn: the sum of
	/// their reaches. Infinite if any is global.
	pub(crate) fn effect_margin(&self) -> f64 {
		self.effects.iter().map(|e| e.effect.reach().margin()).sum()
	}
}

/// The outline of a [`Path`] node. Rectangles are kept as rectangles,
/// which draw faster.
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
	Rect(Rect),
	Path(BezPath),
}

impl Geometry {
	pub fn new(shape: &impl Shape) -> Self {
		match shape.as_rect() {
			Some(rect) => Self::Rect(rect),
			None => Self::Path(shape.to_path(TOLERANCE)),
		}
	}
}

/// Whether a [`Path`] node is filled or stroked.
#[derive(Clone, Debug)]
pub enum PathStyle {
	Fill,
	/// Boxed, to keep nodes small (a stroke can carry a dash pattern).
	Stroke(Box<Stroke>),
}

/// A filled or stroked shape.
///
/// ```
/// use purple_gfx::prelude::*;
///
/// let mut scene = Scene::new();
/// let dot = scene.add(scene.root(), Path::fill(&circle(50.0, 50.0, 10.0), Color::RED));
/// scene[dot].paint = Color::BLUE.into();
/// ```
#[derive(Clone, Debug)]
pub struct Path {
	pub geometry: Geometry,
	pub paint: Paint,
	pub style: PathStyle,
	/// Applied to the geometry, after the parent groups' transforms.
	pub transform: Affine,
}

impl Path {
	pub fn fill(shape: &impl Shape, paint: impl Into<Paint>) -> Self {
		Self {
			geometry: Geometry::new(shape),
			paint: paint.into(),
			style: PathStyle::Fill,
			transform: Affine::IDENTITY,
		}
	}

	pub fn stroke(shape: &impl Shape, paint: impl Into<Paint>, stroke: Stroke) -> Self {
		Self {
			geometry: Geometry::new(shape),
			paint: paint.into(),
			style: PathStyle::Stroke(Box::new(stroke)),
			transform: Affine::IDENTITY,
		}
	}

	pub fn with_transform(mut self, transform: Affine) -> Self {
		self.transform = transform;
		self
	}

	/// Replace the outline, keeping the paint and style.
	pub fn set_shape(&mut self, shape: &impl Shape) {
		self.geometry = Geometry::new(shape);
	}
}

/// Laid-out text, with its top-left corner at the transform's origin.
/// Colors come from the layout's style.
#[derive(Clone, Debug)]
pub struct Text {
	pub layout: TextLayout,
	pub transform: Affine,
}

impl Text {
	/// Lay out `text` (see [`TextLayout::new`]).
	pub fn new(fonts: &Fonts, text: &str, style: &TextStyle) -> Self {
		Self::from_layout(TextLayout::new(fonts, text, style))
	}

	pub fn from_layout(layout: TextLayout) -> Self {
		Self {
			layout,
			transform: Affine::IDENTITY,
		}
	}

	pub fn with_transform(mut self, transform: Affine) -> Self {
		self.transform = transform;
		self
	}
}

/// A texture (or a canvas's texture), with its top-left corner at the
/// transform's origin, one scene unit per texel.
///
/// The texture is sampled when the scene is rendered, so it shows the
/// texture's contents at that moment.
#[derive(Clone, Debug)]
pub struct Image {
	pub texture: Texture,
	pub options: ImageOptions,
	pub transform: Affine,
}

impl Image {
	pub fn new(texture: &Texture) -> Self {
		Self {
			texture: texture.clone(),
			options: ImageOptions::default(),
			transform: Affine::IDENTITY,
		}
	}

	pub fn with_options(mut self, options: ImageOptions) -> Self {
		self.options = options;
		self
	}

	pub fn with_transform(mut self, transform: Affine) -> Self {
		self.transform = transform;
		self
	}
}

impl Node {
	/// The leaf's bounding box through `transform` (which maps the node's
	/// parent coordinates to the target space), padded for strokes and
	/// glyph overhang. `None` for groups: their bounds come from their
	/// children.
	pub(crate) fn leaf_bounds(&self, transform: kurbo::Affine) -> Option<Rect> {
		let (local, own) = match self {
			Node::Group(_) => return None,
			Node::Path(path) => {
				let bounds = match &path.geometry {
					Geometry::Rect(rect) => *rect,
					Geometry::Path(p) => p.bounding_box(),
				};
				let pad = match &path.style {
					PathStyle::Fill => 0.0,
					PathStyle::Stroke(stroke) => {
						let miter = if stroke.join == Join::Miter { stroke.miter_limit.max(1.0) } else { 1.0 };
						stroke.width * 0.5 * miter
					}
				};
				(bounds.inflate(pad, pad), path.transform)
			}
			Node::Text(text) => {
				let size = text.layout.size();
				// Glyphs can reach past the layout box (italics, accents).
				let pad = size.height.max(1.0) * 0.25;
				(Rect::new(0.0, 0.0, size.width, size.height).inflate(pad, pad), text.transform)
			}
			Node::Image(image) => (
				Rect::new(0.0, 0.0, image.texture.width() as f64, image.texture.height() as f64),
				image.transform,
			),
		};
		Some((transform * own.0).transform_rect_bbox(local))
	}

	/// Feed what the node draws to `state`, to tell whether an immediate
	/// layer drew the same thing as last build. Text compares by layout
	/// (cached layouts are shared), images by texture, not by pixels.
	pub(crate) fn hash_into(&self, state: &mut impl Hasher) {
		std::mem::discriminant(self).hash(state);
		match self {
			Node::Group(group) => {
				hash_affine(group.transform.0, state);
				group.opacity.to_bits().hash(state);
				group.visible.hash(state);
				hash_debug(&group.blend, state);
				if let Some(clip) = &group.clip {
					hash_path(clip, state);
				}
				for effect in &group.effects {
					effect.effect.id().hash(state);
					effect.params.hash(state);
				}
			}
			Node::Path(path) => {
				hash_affine(path.transform.0, state);
				match &path.geometry {
					Geometry::Rect(r) => [r.x0, r.y0, r.x1, r.y1].map(f64::to_bits).hash(state),
					Geometry::Path(p) => hash_path(p, state),
				}
				match &path.paint {
					Paint::Solid(color) => color.hash(state),
					Paint::Gradient(gradient) => hash_debug(gradient, state),
				}
				match &path.style {
					PathStyle::Fill => 0u8.hash(state),
					PathStyle::Stroke(stroke) => {
						stroke.width.to_bits().hash(state);
						stroke.miter_limit.to_bits().hash(state);
						stroke.dash_offset.to_bits().hash(state);
						for dash in stroke.dash_pattern.iter() {
							dash.to_bits().hash(state);
						}
						hash_debug(&(stroke.join, stroke.start_cap, stroke.end_cap), state);
					}
				}
			}
			Node::Text(text) => {
				hash_affine(text.transform.0, state);
				(std::sync::Arc::as_ptr(&text.layout.layout) as usize).hash(state);
			}
			Node::Image(image) => {
				hash_affine(image.transform.0, state);
				image.texture.id().0.hash(state);
				(image.texture.width(), image.texture.height()).hash(state);
				image.options.alpha.to_bits().hash(state);
				hash_debug(&image.options.quality, state);
			}
		}
	}
}

pub(crate) fn hash_affine(affine: kurbo::Affine, state: &mut impl Hasher) {
	affine.as_coeffs().map(f64::to_bits).hash(state);
}

fn hash_path(path: &BezPath, state: &mut impl Hasher) {
	for el in path.elements() {
		let points: &[kurbo::Point] = match el {
			PathEl::MoveTo(p) | PathEl::LineTo(p) => &[*p],
			PathEl::QuadTo(a, b) => &[*a, *b],
			PathEl::CurveTo(a, b, c) => &[*a, *b, *c],
			PathEl::ClosePath => &[],
		};
		std::mem::discriminant(el).hash(state);
		for p in points {
			(p.x.to_bits(), p.y.to_bits()).hash(state);
		}
	}
}

/// For types without `Hash` (gradients, blend modes): their debug text.
fn hash_debug(value: &impl std::fmt::Debug, state: &mut impl Hasher) {
	struct Feed<'a, H: Hasher>(&'a mut H);
	impl<H: Hasher> std::fmt::Write for Feed<'_, H> {
		fn write_str(&mut self, s: &str) -> std::fmt::Result {
			self.0.write(s.as_bytes());
			Ok(())
		}
	}
	let _ = write!(Feed(state), "{value:?}");
}

/// The kinds a [`NodeId`](super::NodeId) can name: [`Group`], [`Path`],
/// [`Text`], [`Image`], or [`Node`] for any of them.
pub trait Kind: Sized + sealed::Sealed {
	#[doc(hidden)]
	fn get(node: &Node) -> Option<&Self>;
	#[doc(hidden)]
	fn get_mut(node: &mut Node) -> Option<&mut Self>;
	#[doc(hidden)]
	fn into_node(self) -> Node;
	#[doc(hidden)]
	fn from_node(node: Node) -> Option<Self>;
}

mod sealed {
	pub trait Sealed {}
}

impl sealed::Sealed for Node {}

impl Kind for Node {
	fn get(node: &Node) -> Option<&Self> {
		Some(node)
	}

	fn get_mut(node: &mut Node) -> Option<&mut Self> {
		Some(node)
	}

	fn into_node(self) -> Node {
		self
	}

	fn from_node(node: Node) -> Option<Self> {
		Some(node)
	}
}

macro_rules! kinds {
	($($kind:ident),*) => {$(
		impl sealed::Sealed for $kind {}

		impl Kind for $kind {
			fn get(node: &Node) -> Option<&Self> {
				match node {
					Node::$kind(n) => Some(n),
					_ => None,
				}
			}

			fn get_mut(node: &mut Node) -> Option<&mut Self> {
				match node {
					Node::$kind(n) => Some(n),
					_ => None,
				}
			}

			fn into_node(self) -> Node {
				Node::$kind(self)
			}

			fn from_node(node: Node) -> Option<Self> {
				match node {
					Node::$kind(n) => Some(n),
					_ => None,
				}
			}
		}

		impl From<$kind> for Node {
			fn from(node: $kind) -> Self {
				Node::$kind(node)
			}
		}
	)*};
}

kinds!(Group, Path, Text, Image);

#[cfg(test)]
#[test]
fn nodes_stay_small() {
	// Every arena slot is as big as the largest node.
	assert!(std::mem::size_of::<Node>() <= 160, "{}", std::mem::size_of::<Node>());
}

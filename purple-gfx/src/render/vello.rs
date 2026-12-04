//! Recording a scene tree into a vello scene.

use parley::PositionedLayoutItem;
use vello_gpu::kurbo::{self, Affine};
use vello_gpu::peniko::{self, BlendMode, ImageSampler};
use vello_gpu::{Image as VelloImage, ImageSource, Resources, Scene as VelloScene};

use super::layers::Layers;
use crate::gpu::Texture;
use crate::scene::{Geometry, Group, Image, Node, Path, PathStyle, Region, Scene, Text};

/// Record `scene` into `out` (which should be empty), with `view` mapping
/// scene units to canvas pixels and `to_target` canvas pixels to `out`'s
/// (a translation for a tile of a bigger image, otherwise identity).
/// `resources` caches glyphs; it must belong to the render core `out` is
/// rendered with. Groups with effects are drawn as the textures in `layers`
/// (rendered beforehand), or not at all if missing.
///
/// With `only`, drawing is clipped to that region (target pixels) and
/// leaves entirely outside it are skipped.
pub(crate) fn encode(
	scene: &Scene,
	out: &mut VelloScene,
	resources: &mut Resources,
	view: Affine,
	to_target: Affine,
	only: Option<&Region>,
	layers: &Layers,
) {
	if let Some(region) = only {
		let mut clip = kurbo::BezPath::new();
		for rect in region.rects() {
			clip.extend(kurbo::Shape::path_elements(rect, 0.1));
		}
		out.set_transform(Affine::IDENTITY);
		out.push_clip_path(&clip);
	}
	let mut encoder = Encoder {
		scene,
		out,
		resources,
		only,
		layers,
		to_target,
	};
	encoder.entry(0, to_target * view);
	if only.is_some() {
		encoder.out.pop_clip();
	}
}

/// Record the children of effect group `index` into `out`, for its layer
/// texture. `transform` maps the children's coordinates to canvas pixels,
/// and `to_target` canvas pixels to the texture's.
pub(crate) fn encode_layer(
	scene: &Scene,
	out: &mut VelloScene,
	resources: &mut Resources,
	index: u32,
	transform: Affine,
	to_target: Affine,
	layers: &Layers,
) {
	let mut encoder = Encoder {
		scene,
		out,
		resources,
		only: None,
		layers,
		to_target,
	};
	let to_layer = to_target * transform;
	for &child in &scene.entry_at(index).children {
		encoder.entry(child, to_layer);
	}
}

struct Encoder<'a> {
	scene: &'a Scene,
	out: &'a mut VelloScene,
	resources: &'a mut Resources,
	only: Option<&'a Region>,
	layers: &'a Layers,
	/// Canvas pixels to the target's.
	to_target: Affine,
}

impl Encoder<'_> {
	/// `transform` maps the node's parent coordinates to the target's pixels.
	fn entry(&mut self, index: u32, transform: Affine) {
		let entry = self.scene.entry_at(index);
		if let Some(region) = self.only
			&& let Some(bounds) = entry.node.leaf_bounds(transform)
			&& !region.intersects(bounds.inflate(1.0, 1.0))
		{
			return;
		}
		match &entry.node {
			Node::Group(group) if !group.effects.is_empty() => self.effect_group(index, group, transform),
			Node::Group(group) => self.group(group, &entry.children, transform),
			Node::Path(path) => self.path(path, transform),
			Node::Text(text) => self.text(text, transform),
			Node::Image(image) => self.image(image, transform),
		}
	}

	/// Push the vello layer for a group's clip, opacity and blend, if it needs one.
	fn push_group_layer(&mut self, group: &Group, transform: Affine) -> bool {
		if !group.needs_layer() {
			return false;
		}
		// The clip is in the group's own coordinates.
		self.out.set_transform(transform);
		let blend = (group.blend != BlendMode::default()).then_some(group.blend);
		let opacity = (group.opacity < 1.0).then_some(group.opacity.max(0.0));
		self.out.push_layer(group.clip.as_ref(), blend, opacity, None, None);
		true
	}

	fn group(&mut self, group: &Group, children: &[u32], parent: Affine) {
		if !group.visible || children.is_empty() {
			return;
		}
		let transform = parent * group.transform.0;
		let layer = self.push_group_layer(group, transform);
		for &child in children {
			self.entry(child, transform);
		}
		if layer {
			self.out.pop_layer();
		}
	}

	/// A group with effects: its rendered layer, under its clip, opacity and blend.
	fn effect_group(&mut self, index: u32, group: &Group, parent: Affine) {
		if !group.visible {
			return;
		}
		let Some(layer) = self.layers.get(&index) else {
			return; // nothing of it can be seen
		};
		let placed = self.to_target
			* Affine::translate((layer.rect.x0, layer.rect.y0))
			* Affine::scale(1.0 / layer.resolution);
		let target_rect = placed.transform_rect_bbox(kurbo::Rect::new(
			0.0,
			0.0,
			layer.texture.width() as f64,
			layer.texture.height() as f64,
		));
		if let Some(region) = self.only
			&& !region.intersects(target_rect)
		{
			return;
		}
		// Pixel for pixel unless it's scaled.
		let [a, b, c, d, ..] = placed.as_coeffs();
		let quality = if (a, b, c, d) == (1.0, 0.0, 0.0, 1.0) {
			peniko::ImageQuality::Low
		} else {
			peniko::ImageQuality::Medium
		};
		let pushed = self.push_group_layer(group, parent * group.transform.0);
		self.texture(&layer.texture, placed, quality, 1.0);
		if pushed {
			self.out.pop_layer();
		}
	}

	fn texture(&mut self, texture: &Texture, transform: Affine, quality: peniko::ImageQuality, alpha: f32) {
		let source = VelloImage {
			image: ImageSource::external_texture(texture.id(), texture.region(), true),
			sampler: ImageSampler {
				x_extend: peniko::Extend::Pad,
				y_extend: peniko::Extend::Pad,
				quality,
				alpha,
			},
		};
		self.out.set_transform(transform);
		self.out.reset_paint_transform();
		self.out.set_paint(source);
		self.out.fill_rect(&kurbo::Rect::new(
			0.0,
			0.0,
			texture.width() as f64,
			texture.height() as f64,
		));
	}

	fn path(&mut self, path: &Path, parent: Affine) {
		self.out.set_transform(parent * path.transform.0);
		self.out.reset_paint_transform();
		self.out.set_paint(vello_gpu::PaintType::from(path.paint.clone()));
		match (&path.style, &path.geometry) {
			(PathStyle::Fill, Geometry::Rect(rect)) => self.out.fill_rect(rect),
			(PathStyle::Fill, Geometry::Path(p)) => self.out.fill_path(p),
			(PathStyle::Stroke(stroke), geometry) => {
				self.out.set_stroke((**stroke).clone());
				match geometry {
					Geometry::Rect(rect) => self.out.stroke_rect(rect),
					Geometry::Path(p) => self.out.stroke_path(p),
				}
			}
		}
	}

	fn image(&mut self, image: &Image, parent: Affine) {
		self.texture(
			&image.texture,
			parent * image.transform.0,
			image.options.quality,
			image.options.alpha,
		);
	}

	fn text(&mut self, text: &Text, parent: Affine) {
		self.out.set_transform(parent * text.transform.0);
		self.out.reset_paint_transform();
		for line in text.layout.layout.lines() {
			for item in line.items() {
				let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
					continue;
				};
				let style = glyph_run.style();
				let run = glyph_run.run();
				self.out.set_paint(peniko::Color::from(style.brush));
				// Variable-font axis positions (empty for static fonts).
				let coords: Vec<i16> = run.normalized_coords().iter().map(|c| c.to_bits()).collect();
				let mut builder = self
					.out
					.glyph_run(self.resources, run.font())
					.font_size(run.font_size())
					.normalized_coords(&coords)
					.hint(true);
				if run.synthesis().embolden() {
					// Synthetic bold for fonts without a bold face (e.g. the
					// bundled Inter Regular): grow outlines ~1/48 em per side.
					let amount = run.font_size() as f64 / 48.0;
					builder = builder.font_embolden(glifo::FontEmbolden::new(kurbo::Diagonal2::new(amount, amount)));
				}
				if let Some(degrees) = run.synthesis().skew() {
					// Synthetic italic for fonts without an italic face.
					builder = builder.glyph_transform(kurbo::Affine::skew((-degrees as f64).to_radians().tan(), 0.0));
				}
				let glyphs = glyph_run.positioned_glyphs().map(|g| glifo::Glyph {
					id: g.id,
					x: g.x,
					y: g.y,
				});
				// Glyphs a font can't draw are skipped; the rest still render.
				let _ = builder.fill_glyphs(glyphs);

				let metrics = run.font_metrics();
				for (decoration, default_offset, default_size) in [
					(&style.underline, metrics.underline_offset, metrics.underline_size),
					(
						&style.strikethrough,
						metrics.strikethrough_offset,
						metrics.strikethrough_size,
					),
				] {
					let Some(decoration) = decoration else { continue };
					let size = decoration.size.unwrap_or(default_size) as f64;
					let y = (glyph_run.baseline() - decoration.offset.unwrap_or(default_offset)) as f64;
					let x = glyph_run.offset() as f64;
					self.out.set_paint(peniko::Color::from(decoration.brush));
					self.out
						.fill_rect(&kurbo::Rect::new(x, y, x + glyph_run.advance() as f64, y + size));
				}
			}
		}
	}
}

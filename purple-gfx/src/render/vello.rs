//! Recording a scene tree into a vello scene.

use parley::PositionedLayoutItem;
use vello_gpu::kurbo::{self, Affine};
use vello_gpu::peniko::{self, BlendMode, ImageSampler};
use vello_gpu::{Image as VelloImage, ImageSource, Resources, Scene as VelloScene};

use crate::scene::{Entry, Geometry, Group, Image, Node, Path, PathStyle, Region, Scene, Text};

/// Record `scene` into `out` (which should be empty), with `view` mapping
/// scene units to pixels. `resources` caches glyphs; it must belong to the
/// render core `out` is rendered with.
///
/// With `only`, drawing is clipped to that region (device pixels) and
/// leaves entirely outside it are skipped.
pub(crate) fn encode(
	scene: &Scene,
	out: &mut VelloScene,
	resources: &mut Resources,
	view: Affine,
	only: Option<&Region>,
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
	};
	encoder.entry(scene.root_entry(), view);
	if only.is_some() {
		encoder.out.pop_clip();
	}
}

struct Encoder<'a> {
	scene: &'a Scene,
	out: &'a mut VelloScene,
	resources: &'a mut Resources,
	only: Option<&'a Region>,
}

impl Encoder<'_> {
	fn entry(&mut self, entry: &Entry, transform: Affine) {
		if let Some(region) = self.only
			&& let Some(bounds) = entry.node.leaf_bounds(transform)
			&& !region.intersects(bounds.inflate(1.0, 1.0))
		{
			return;
		}
		match &entry.node {
			Node::Group(group) => self.group(group, &entry.children, transform),
			Node::Path(path) => self.path(path, transform),
			Node::Text(text) => self.text(text, transform),
			Node::Image(image) => self.image(image, transform),
		}
	}

	fn group(&mut self, group: &Group, children: &[u32], parent: Affine) {
		if !group.visible || children.is_empty() {
			return;
		}
		let transform = parent * group.transform.0;
		let layer = group.needs_layer();
		if layer {
			// The clip is in the group's own coordinates.
			self.out.set_transform(transform);
			let blend = (group.blend != BlendMode::default()).then_some(group.blend);
			let opacity = (group.opacity < 1.0).then_some(group.opacity.max(0.0));
			self.out.push_layer(group.clip.as_ref(), blend, opacity, None, None);
		}
		for &child in children {
			self.entry(self.scene.entry_at(child), transform);
		}
		if layer {
			self.out.pop_layer();
		}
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
		let texture = &image.texture;
		let source = VelloImage {
			image: ImageSource::external_texture(texture.id(), texture.region(), true),
			sampler: ImageSampler {
				x_extend: peniko::Extend::Pad,
				y_extend: peniko::Extend::Pad,
				quality: image.options.quality,
				alpha: image.options.alpha,
			},
		};
		self.out.set_transform(parent * image.transform.0);
		self.out.reset_paint_transform();
		self.out.set_paint(source);
		self.out.fill_rect(&kurbo::Rect::new(
			0.0,
			0.0,
			texture.width() as f64,
			texture.height() as f64,
		));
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

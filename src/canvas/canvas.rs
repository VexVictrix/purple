use std::sync::{Arc, MutexGuard};

use vello_gpu::kurbo::{self, Shape, Stroke};
use vello_gpu::peniko::{self, ImageSampler};
use vello_gpu::{ClearSettings, Image, ImageSource, RenderOptions, RenderTarget, Scene, TargetInit};

use super::{ImageOptions, Paint, Texture};
use crate::Result;
use crate::gpu::{Gpu, RenderCore, SharedCore};
use crate::prim::{Affine, Color, Dimensions};
use crate::shader::{CustomPass, Effect};
use crate::text::{TextLayout, TextStyle};
use parley::PositionedLayoutItem;

/// Curve flattening tolerance, in pixels.
const TOLERANCE: f64 = 0.1;

/// Canvas textures are allocated in steps of this many pixels, so resizing
/// (e.g. dragging a window edge) rarely needs a new texture.
const SIZE_STEP: u32 = 256;

/// Something you draw into, backed by its own GPU texture.
///
/// Drawing calls only record into a vello scene; [`Canvas::flush`] renders
/// them. Contents persist between flushes: new drawing goes on top of what
/// is already there until you [`clear`](Canvas::clear) it.
///
/// Coordinates are physical pixels, origin top-left.
pub struct Canvas {
	texture: Texture,
	scene: Scene,
	/// What happens to the existing pixels at the next flush.
	clear: Option<Color>,
	dirty: bool,
	/// Textures the pending scene samples; kept alive until it is rendered.
	deps: Vec<Texture>,
	/// Copy of the canvas used by in-place effects; made on first use.
	scratch: Option<Texture>,
	/// The renderer this canvas draws with (that of the thread it was made
	/// on). Text in the scene refers to glyphs cached in it.
	core: SharedCore,
}

impl Canvas {
	pub(crate) fn new(gpu: &Gpu, size: Dimensions<u32>) -> Result<Self> {
		let texture = Texture::new(gpu, size, wgpu::TextureUsages::RENDER_ATTACHMENT)?;
		// wgpu zero-initializes textures, so a new canvas is already transparent.
		Ok(Self {
			scene: Scene::new(size.width as u16, size.height as u16),
			texture,
			clear: None,
			dirty: false,
			deps: Vec::new(),
			scratch: None,
			core: gpu.thread_core(),
		})
	}

	/// Switch to the current thread's renderer, e.g. after moving the
	/// canvas to another thread for good. Pending drawing is discarded
	/// (its text refers to the old renderer's glyph cache); contents stay.
	#[allow(dead_code)] // Only the threaded window module (legacy/window) needs this.
	pub(crate) fn use_thread_core(&mut self) {
		let core = self.texture.gpu().thread_core();
		if Arc::ptr_eq(&core, &self.core) {
			return;
		}
		self.core = core;
		self.scene.reset();
		self.deps.clear();
		self.clear = None;
		self.dirty = false;
	}

	fn lock_core(&self) -> MutexGuard<'_, RenderCore> {
		// A panic while rendering leaves nothing half-written that later
		// renders depend on, so poisoning is ignored.
		self.core.lock().unwrap_or_else(|e| e.into_inner())
	}

	/// Change the size. Contents and pending drawing are discarded and the
	/// canvas becomes transparent. Does nothing if the size is unchanged.
	///
	/// The texture is only reallocated when the new size doesn't fit it, or
	/// fits it with a lot to spare; otherwise the canvas just uses less or
	/// more of it (see [`Texture::extent`]).
	pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
		let size = Dimensions::new(width, height);
		if size == self.size() {
			return Ok(());
		}
		let gpu = self.texture.gpu().clone();
		gpu.check_size(size)?;
		let extent = self.texture.extent();
		let fits = width <= extent.width && height <= extent.height;
		let wasteful = (width as u64 * height as u64) * 4 < extent.width as u64 * extent.height as u64;
		self.texture = if fits && !wasteful {
			self.texture.with_size(size)
		} else {
			let max = gpu.device().limits().max_texture_dimension_2d;
			let step = |v: u32| v.next_multiple_of(SIZE_STEP).min(max);
			let extent = Dimensions::new(step(width), step(height));
			Texture::new(&gpu, extent, wgpu::TextureUsages::RENDER_ATTACHMENT)?.with_size(size)
		};
		self.scene.reset_and_resize(width as u16, height as u16);
		self.deps.clear();
		// The reused part still holds old pixels.
		self.clear = Some(Color::TRANSPARENT);
		self.dirty = true;
		Ok(())
	}

	pub fn size(&self) -> Dimensions<u32> {
		self.texture.size()
	}

	pub fn width(&self) -> u32 {
		self.texture.width()
	}

	pub fn height(&self) -> u32 {
		self.texture.height()
	}

	/// The texture this canvas renders into. Its contents are only up to
	/// date after [`Canvas::flush`].
	pub fn texture(&self) -> &Texture {
		&self.texture
	}

	/// Whether there is drawing waiting for [`Canvas::flush`].
	pub fn is_dirty(&self) -> bool {
		self.dirty
	}

	/// Discard pending drawing and fill the canvas with `color` at the next flush.
	pub fn clear(&mut self, color: impl Into<Color>) {
		self.scene.reset();
		self.deps.clear();
		self.clear = Some(color.into());
		self.dirty = true;
	}

	pub fn fill(&mut self, shape: &impl Shape, paint: impl Into<Paint>, transform: Affine) {
		self.prepare(paint.into().into(), transform);
		match shape.as_rect() {
			Some(rect) => self.scene.fill_rect(&rect),
			None => self.scene.fill_path(&shape.to_path(TOLERANCE)),
		}
	}

	pub fn stroke(&mut self, shape: &impl Shape, paint: impl Into<Paint>, stroke: &Stroke, transform: Affine) {
		self.prepare(paint.into().into(), transform);
		self.scene.set_stroke(stroke.clone());
		match shape.as_rect() {
			Some(rect) => self.scene.stroke_rect(&rect),
			None => self.scene.stroke_path(&shape.to_path(TOLERANCE)),
		}
	}

	/// Draw a texture with its top-left corner at the transform's origin.
	pub fn draw_texture(&mut self, texture: &Texture, transform: Affine) {
		self.draw_texture_with(texture, transform, ImageOptions::default());
	}

	pub fn draw_texture_with(&mut self, texture: &Texture, transform: Affine, options: ImageOptions) {
		let image = Image {
			image: ImageSource::external_texture(texture.id(), texture.region(), true),
			sampler: ImageSampler {
				x_extend: peniko::Extend::Pad,
				y_extend: peniko::Extend::Pad,
				quality: options.quality,
				alpha: options.alpha,
			},
		};
		self.prepare(image.into(), transform);
		self.scene.fill_rect(&kurbo::Rect::new(
			0.0,
			0.0,
			texture.width() as f64,
			texture.height() as f64,
		));
		self.deps.push(texture.clone());
	}

	/// Draw another canvas. Its pending drawing is flushed first, so you get
	/// what it shows right now.
	///
	/// The pixels are sampled when *this* canvas flushes, so changing and
	/// flushing `source` again before that shows the newer contents.
	pub fn draw_canvas(&mut self, source: &mut Canvas, transform: Affine) -> Result<()> {
		source.flush()?;
		self.draw_texture(&source.texture, transform);
		Ok(())
	}

	/// Draw a text layout with its top-left corner at the transform's origin.
	/// Colors come from the layout's style. Returns the layout's size (before
	/// the transform), handy for placing what comes next.
	pub fn draw_text(&mut self, text: &TextLayout, transform: Affine) -> Dimensions<f64> {
		let core = self.core.clone();
		let mut core = core.lock().unwrap_or_else(|e| e.into_inner());
		self.scene.set_transform(transform.0);
		self.scene.reset_paint_transform();
		for line in text.layout.lines() {
			for item in line.items() {
				let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
					continue;
				};
				let style = glyph_run.style();
				let run = glyph_run.run();
				self.scene.set_paint(peniko::Color::from(style.brush));
				// Variable-font axis positions (empty for static fonts).
				let coords: Vec<i16> = run.normalized_coords().iter().map(|c| c.to_bits()).collect();
				let mut builder = self
					.scene
					.glyph_run(&mut core.resources, run.font())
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
					self.scene.set_paint(peniko::Color::from(decoration.brush));
					self.scene
						.fill_rect(&kurbo::Rect::new(x, y, x + glyph_run.advance() as f64, y + size));
				}
			}
		}
		self.dirty = true;
		text.size()
	}

	/// Lay out and draw `text` in one go. Convenient, but it re-shapes the
	/// text every call; keep a [`TextLayout`] for text drawn every frame.
	/// Returns the text's size, like [`Canvas::draw_text`].
	pub fn text(&mut self, text: &str, style: &TextStyle, transform: Affine) -> Dimensions<f64> {
		let layout = TextLayout::new(self.texture.gpu().fonts(), text, style);
		self.draw_text(&layout, transform)
	}

	/// Clip everything drawn until the matching [`Canvas::pop`] to `shape`.
	pub fn push_clip(&mut self, shape: &impl Shape, transform: Affine) {
		self.scene.set_transform(transform.0);
		self.scene.push_clip_layer(&shape.to_path(TOLERANCE));
		self.dirty = true;
	}

	/// Draw everything until the matching [`Canvas::pop`] at `opacity`, as one group.
	pub fn push_opacity(&mut self, opacity: f32) {
		self.scene.push_opacity_layer(opacity);
		self.dirty = true;
	}

	/// End the most recent `push_*` layer.
	pub fn pop(&mut self) {
		self.scene.pop_layer();
	}

	/// Render pending drawing into the texture. Does nothing if nothing changed.
	pub fn flush(&mut self) -> Result<()> {
		if !self.dirty {
			return Ok(());
		}
		self.flush_then(|_| {})
	}

	/// Flush, recording `then` into the same command buffer after the
	/// canvas render, so both go to the GPU in one submit. `then` is
	/// submitted even if nothing was pending.
	pub(crate) fn flush_then(&mut self, then: impl FnOnce(&mut wgpu::CommandEncoder)) -> Result<()> {
		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple canvas"),
		});
		if !self.dirty {
			then(&mut encoder);
			gpu.submit([encoder.finish()]);
			return Ok(());
		}
		let mut options = RenderOptions::default();
		options.target_init = match self.clear {
			Some(color) => TargetInit::Clear(ClearSettings::Viewport { color: color.into() }),
			None => TargetInit::SrcOver,
		};
		{
			let mut core = self.lock_core();
			let core = &mut *core;
			let bindings = gpu.read_bindings();
			core.renderer.render(
				&self.scene,
				&mut core.resources,
				&mut encoder,
				RenderTarget {
					view: self.texture.view(),
					depth_view: None,
				},
				&bindings,
				options,
			)?;
			drop(bindings);
			then(&mut encoder);
			// vello requires the encoder be submitted before the next render.
			gpu.submit([encoder.finish()]);
		}
		// Only now (lock released) may dependency textures be dropped.
		self.deps.clear();
		self.scene.reset();
		self.clear = None;
		self.dirty = false;
		Ok(())
	}

	/// Run `effect` over this canvas in place: it reads the current
	/// contents and replaces them. Pending drawing is flushed first.
	///
	/// `params` fills the effect's `@group(1) @binding(0)` uniform (padded
	/// to 16 bytes); pass `&[]` if it has none. Byte layout must match WGSL
	/// uniform rules, e.g. use `[f32; 4]` chunks.
	pub fn apply_effect(&mut self, effect: &Effect, params: &[u8]) -> Result<()> {
		self.flush()?;
		let size = self.size();
		let extent = self.texture.extent();
		if self.scratch.as_ref().is_none_or(|s| s.extent() != extent) {
			self.scratch = Some(Texture::new(self.texture.gpu(), extent, wgpu::TextureUsages::empty())?);
		}
		let scratch = self.scratch.as_ref().unwrap().with_size(size);
		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple effect"),
		});
		encoder.copy_texture_to_texture(
			self.texture.wgpu_texture().as_image_copy(),
			scratch.wgpu_texture().as_image_copy(),
			wgpu::Extent3d {
				width: size.width,
				height: size.height,
				depth_or_array_layers: 1,
			},
		);
		effect.encode(&mut encoder, &scratch, &self.texture, params);
		gpu.submit([encoder.finish()]);
		Ok(())
	}

	/// Run `effect` reading `source` (any size; `uv` spans it) and replace
	/// this canvas's contents with the result. Pending drawing is flushed
	/// first. If `source` belongs to another canvas, flush that canvas first.
	pub fn draw_effect(&mut self, effect: &Effect, source: &Texture, params: &[u8]) -> Result<()> {
		if source.id() == self.texture.id() {
			return self.apply_effect(effect, params);
		}
		self.flush()?;
		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple effect"),
		});
		effect.encode(&mut encoder, source, &self.texture, params);
		gpu.submit([encoder.finish()]);
		Ok(())
	}

	/// Record your own wgpu commands into this canvas's texture, in order
	/// with the rest of its drawing (pending drawing is flushed first).
	pub fn custom_pass(&mut self, f: impl FnOnce(&mut CustomPass)) -> Result<()> {
		self.flush()?;
		let gpu = self.texture.gpu().clone();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple custom pass"),
		});
		f(&mut CustomPass {
			gpu: &gpu,
			encoder: &mut encoder,
			target: self.texture.view(),
			size: self.size(),
		});
		gpu.submit([encoder.finish()]);
		Ok(())
	}

	/// Flush, then copy the pixels back to the CPU. Slow; for screenshots and tests.
	pub async fn read_pixels(&mut self) -> Result<super::PixelBuffer> {
		self.flush()?;
		self.texture.read_pixels().await
	}

	/// The underlying vello scene, for drawing purple doesn't wrap yet.
	/// Call [`Canvas::mark_dirty`] if you draw through it.
	pub fn scene_mut(&mut self) -> &mut Scene {
		&mut self.scene
	}

	pub fn mark_dirty(&mut self) {
		self.dirty = true;
	}

	fn prepare(&mut self, paint: vello_gpu::PaintType, transform: Affine) {
		self.scene.set_transform(transform.0);
		self.scene.reset_paint_transform();
		self.scene.set_paint(paint);
		self.dirty = true;
	}
}

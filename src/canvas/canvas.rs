use vello_gpu::kurbo::{self, Shape, Stroke};
use vello_gpu::peniko::{self, ImageSampler};
use vello_gpu::{ClearSettings, Image, ImageSource, RenderOptions, RenderTarget, Scene, TargetInit, TextureRegion};

use super::{ImageOptions, Paint, Texture};
use crate::Result;
use crate::gpu::Gpu;
use crate::prim::{Affine, Color, Dimensions};

/// Curve flattening tolerance, in pixels.
const TOLERANCE: f64 = 0.1;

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
		})
	}

	/// Change the size. Contents and pending drawing are discarded and the
	/// canvas becomes transparent. Does nothing if the size is unchanged.
	pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
		let size = Dimensions::new(width, height);
		if size == self.size() {
			return Ok(());
		}
		let texture = Texture::new(self.texture.gpu(), size, wgpu::TextureUsages::RENDER_ATTACHMENT)?;
		self.texture = texture;
		self.scene.reset_and_resize(width as u16, height as u16);
		self.deps.clear();
		self.clear = None;
		self.dirty = false;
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
			image: ImageSource::external_texture(texture.id(), TextureRegion::Full, true),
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
		let mut options = RenderOptions::default();
		options.target_init = match self.clear {
			Some(color) => TargetInit::Clear(ClearSettings::Viewport { color: color.into() }),
			None => TargetInit::SrcOver,
		};

		let gpu = self.texture.gpu();
		let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
			label: Some("purple canvas"),
		});
		{
			let mut core = gpu.lock_render();
			let core = &mut *core;
			core.renderer.render(
				&self.scene,
				&mut core.resources,
				&mut encoder,
				RenderTarget {
					view: self.texture.view(),
					depth_view: None,
				},
				&core.bindings,
				options,
			)?;
			// vello requires the encoder be submitted before the next render.
			gpu.queue().submit([encoder.finish()]);
		}
		// Only now (lock released) may dependency textures be dropped.
		self.deps.clear();
		self.scene.reset();
		self.clear = None;
		self.dirty = false;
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

use std::sync::Arc;

use vello_gpu::{RectU16, TextureId, TextureRegion};

use crate::canvas::pixels::{AsPixels, PixelBuffer};
use crate::gpu::{CANVAS_FORMAT, Gpu};
use crate::math::{BoundingBox, Dimensions};
use crate::{Error, Result};

/// A GPU texture that any [`Canvas`](crate::canvas::Canvas) can draw.
///
/// Cheap to clone (it's an `Arc`). It stays registered with the renderer
/// until the last clone is dropped. Contents are premultiplied RGBA8.
///
/// A canvas's texture may be allocated larger than the canvas (so resizing
/// rarely reallocates): [`Texture::size`] is the part in use, at the
/// top-left of the [`wgpu_texture`](Texture::wgpu_texture).
#[derive(Clone)]
pub struct Texture {
	inner: Arc<TextureInner>,
	size: Dimensions<u32>,
}

impl std::fmt::Debug for Texture {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_struct("Texture")
			.field("id", &self.inner.id)
			.field("size", &self.size)
			.finish()
	}
}

struct TextureInner {
	gpu: Gpu,
	id: TextureId,
	texture: wgpu::Texture,
	view: wgpu::TextureView,
	/// The allocated size.
	extent: Dimensions<u32>,
}

impl Drop for TextureInner {
	fn drop(&mut self) {
		// Never drop a Texture while rendering (see Canvas::render): that
		// holds the bindings read lock.
		self.gpu.write_bindings().remove(self.id);
	}
}

impl Texture {
	pub(crate) fn new(gpu: &Gpu, size: Dimensions<u32>, extra_usage: wgpu::TextureUsages) -> Result<Self> {
		gpu.check_size(size)?;
		let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
			label: Some("purple texture"),
			size: wgpu::Extent3d {
				width: size.width,
				height: size.height,
				depth_or_array_layers: 1,
			},
			mip_level_count: 1,
			sample_count: 1,
			dimension: wgpu::TextureDimension::D2,
			format: CANVAS_FORMAT,
			usage: wgpu::TextureUsages::TEXTURE_BINDING
				| wgpu::TextureUsages::COPY_DST
				| wgpu::TextureUsages::COPY_SRC
				| extra_usage,
			view_formats: &[],
		});
		let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
		let id = gpu.next_texture_id();
		gpu.write_bindings().insert(id, view.clone());
		Ok(Self {
			inner: Arc::new(TextureInner {
				gpu: gpu.clone(),
				id,
				texture,
				view,
				extent: size,
			}),
			size,
		})
	}

	/// The same texture, using only its top-left `size` (at most the extent).
	pub(crate) fn with_size(&self, size: Dimensions<u32>) -> Self {
		debug_assert!(size.width <= self.extent().width && size.height <= self.extent().height);
		Self {
			inner: self.inner.clone(),
			size,
		}
	}

	/// The allocated size, at least [`Texture::size`].
	pub fn extent(&self) -> Dimensions<u32> {
		self.inner.extent
	}

	/// The part vello should sample.
	pub(crate) fn region(&self) -> TextureRegion {
		if self.size == self.extent() {
			TextureRegion::Full
		} else {
			TextureRegion::Rect(RectU16 {
				x0: 0,
				y0: 0,
				x1: self.size.width as u16,
				y1: self.size.height as u16,
			})
		}
	}

	/// Create a texture holding a copy of `pixels`.
	pub fn from_pixels(gpu: &Gpu, pixels: &impl AsPixels) -> Result<Self> {
		let texture = Self::new(gpu, pixels.size(), wgpu::TextureUsages::empty())?;
		texture.upload(pixels)?;
		Ok(texture)
	}

	/// Replace the whole texture. `pixels` must be the same size.
	pub fn upload(&self, pixels: &impl AsPixels) -> Result<()> {
		self.upload_region(pixels, BoundingBox::new(0, 0, self.width(), self.height()))
	}

	/// Copy one rectangle of `pixels` into the same place in the texture.
	pub fn upload_region(&self, pixels: &impl AsPixels, rect: BoundingBox<u32>) -> Result<()> {
		let size = pixels.size();
		if size != self.size() {
			return Err(Error::SizeMismatch {
				expected: self.size(),
				actual: size,
			});
		}
		let expected = size.width as usize * size.height as usize * 4;
		if pixels.pixels().len() != expected {
			return Err(Error::InvalidPixelData {
				expected,
				actual: pixels.pixels().len(),
			});
		}
		let Some(rect) = rect.intersect(&BoundingBox::new(0, 0, size.width, size.height)) else {
			return Ok(());
		};
		let row_bytes = size.width * 4;
		self.inner.gpu.queue().write_texture(
			wgpu::TexelCopyTextureInfo {
				texture: &self.inner.texture,
				mip_level: 0,
				origin: wgpu::Origin3d {
					x: rect.x,
					y: rect.y,
					z: 0,
				},
				aspect: wgpu::TextureAspect::All,
			},
			pixels.pixels(),
			wgpu::TexelCopyBufferLayout {
				offset: (rect.y as u64 * row_bytes as u64) + rect.x as u64 * 4,
				bytes_per_row: Some(row_bytes),
				rows_per_image: Some(size.height),
			},
			wgpu::Extent3d {
				width: rect.width,
				height: rect.height,
				depth_or_array_layers: 1,
			},
		);
		Ok(())
	}

	/// Upload only what changed in `buffer` since the last upload, then clear its dirty region.
	pub fn upload_dirty(&self, buffer: &mut PixelBuffer) -> Result<()> {
		if let Some(rect) = buffer.dirty() {
			self.upload_region(buffer, rect)?;
			buffer.clear_dirty();
		}
		Ok(())
	}

	/// Copy the texture back to the CPU. Slow; for screenshots and tests.
	pub async fn read_pixels(&self) -> Result<PixelBuffer> {
		crate::gpu::readback::read_texture(&self.inner.gpu, &self.inner.texture, self.size()).await
	}

	/// The size in use (see [`Texture::extent`] for the allocated size).
	pub fn size(&self) -> Dimensions<u32> {
		self.size
	}

	pub fn width(&self) -> u32 {
		self.size.width
	}

	pub fn height(&self) -> u32 {
		self.size.height
	}

	/// The id vello uses to sample this texture in image paints.
	pub fn id(&self) -> TextureId {
		self.inner.id
	}

	/// The underlying wgpu texture, for custom passes.
	pub fn wgpu_texture(&self) -> &wgpu::Texture {
		&self.inner.texture
	}

	/// A view of the whole allocated texture, for custom passes (only the
	/// top-left [`Texture::size`] is in use).
	pub fn view(&self) -> &wgpu::TextureView {
		&self.inner.view
	}

	pub(crate) fn gpu(&self) -> &Gpu {
		&self.inner.gpu
	}
}

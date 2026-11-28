use crate::prim::{BoundingBox, Color, Dimensions};
use crate::{Error, Result};

/// Anything that can hand purple a block of pixels to upload.
///
/// This is the plug-in point for CPU renderers: implement it for
/// tiny-skia's `Pixmap`, vello_cpu's `Pixmap`, your own buffer, etc.
///
/// The layout is fixed: tightly packed rows, top row first, 4 bytes per
/// pixel in RGBA order, **premultiplied alpha** (what tiny-skia and
/// vello_cpu already store). `pixels().len()` must equal
/// `width * height * 4`.
pub trait AsPixels {
	fn size(&self) -> Dimensions<u32>;
	fn pixels(&self) -> &[u8];
}

/// Mutable access in the same layout as [`AsPixels`].
pub trait AsPixelsMut: AsPixels {
	fn pixels_mut(&mut self) -> &mut [u8];
}

/// A plain CPU pixel buffer: set pixels in a `Vec`, then upload it to a
/// [`Texture`](super::Texture).
///
/// It remembers the rectangle you changed since the last upload, so
/// [`Texture::upload_dirty`](super::Texture::upload_dirty) only sends those rows.
#[derive(Clone, Debug)]
pub struct PixelBuffer {
	size: Dimensions<u32>,
	data: Vec<u8>,
	dirty: Option<BoundingBox<u32>>,
}

impl PixelBuffer {
	/// A transparent buffer. The whole buffer starts out dirty.
	pub fn new(width: u32, height: u32) -> Self {
		let size = Dimensions::new(width, height);
		Self {
			size,
			data: vec![0; byte_len(size)],
			dirty: full_rect(size),
		}
	}

	/// Wrap existing premultiplied RGBA8 data. The whole buffer starts out dirty.
	pub fn from_vec(width: u32, height: u32, data: Vec<u8>) -> Result<Self> {
		let size = Dimensions::new(width, height);
		if data.len() != byte_len(size) {
			return Err(Error::InvalidPixelData {
				expected: byte_len(size),
				actual: data.len(),
			});
		}
		Ok(Self {
			size,
			data,
			dirty: full_rect(size),
		})
	}

	/// Decode a PNG, JPEG, etc. and premultiply it.
	#[cfg(feature = "image")]
	pub fn decode(bytes: &[u8]) -> Result<Self> {
		let rgba = image::load_from_memory(bytes)?.into_rgba8();
		let (width, height) = rgba.dimensions();
		let mut data = rgba.into_raw();
		for px in data.chunks_exact_mut(4) {
			px.copy_from_slice(&Color::new(px[0], px[1], px[2], px[3]).premultiplied());
		}
		Self::from_vec(width, height, data)
	}

	pub fn width(&self) -> u32 {
		self.size.width
	}

	pub fn height(&self) -> u32 {
		self.size.height
	}

	/// The raw premultiplied RGBA8 pixel at (x, y), or `None` when out of bounds.
	pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
		let i = self.index(x, y)?;
		Some(self.data[i..i + 4].try_into().unwrap())
	}

	/// Set a pixel from a straight-alpha color. Out-of-bounds writes are ignored.
	pub fn set_pixel(&mut self, x: u32, y: u32, color: impl Into<Color>) {
		self.set_pixel_raw(x, y, color.into().premultiplied());
	}

	/// Set a pixel from raw premultiplied RGBA8. Out-of-bounds writes are ignored.
	pub fn set_pixel_raw(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
		if let Some(i) = self.index(x, y) {
			self.data[i..i + 4].copy_from_slice(&rgba);
			self.mark_dirty(BoundingBox::new(x, y, 1, 1));
		}
	}

	/// Fill the whole buffer with one color.
	pub fn fill(&mut self, color: impl Into<Color>) {
		let rgba = color.into().premultiplied();
		for px in self.data.as_chunks_mut::<4>().0 {
			px.copy_from_slice(&rgba);
		}
		self.dirty = full_rect(self.size);
	}

	/// One row of raw pixels.
	pub fn row(&self, y: u32) -> &[u8] {
		let stride = self.size.width as usize * 4;
		&self.data[y as usize * stride..][..stride]
	}

	/// Mark a region as changed, e.g. after writing through [`AsPixelsMut::pixels_mut`]
	/// yourself and calling [`PixelBuffer::clear_dirty`]. Clipped to the buffer.
	pub fn mark_dirty(&mut self, rect: BoundingBox<u32>) {
		let Some(rect) = rect.intersect(&BoundingBox::new(0, 0, self.size.width, self.size.height)) else {
			return;
		};
		self.dirty = Some(match self.dirty {
			Some(d) => d.union(&rect),
			None => rect,
		});
	}

	/// The region changed since the last upload, if any.
	pub fn dirty(&self) -> Option<BoundingBox<u32>> {
		self.dirty
	}

	pub fn clear_dirty(&mut self) {
		self.dirty = None;
	}

	pub fn into_vec(self) -> Vec<u8> {
		self.data
	}

	fn index(&self, x: u32, y: u32) -> Option<usize> {
		(x < self.size.width && y < self.size.height).then(|| (y as usize * self.size.width as usize + x as usize) * 4)
	}
}

impl AsPixels for PixelBuffer {
	fn size(&self) -> Dimensions<u32> {
		self.size
	}
	fn pixels(&self) -> &[u8] {
		&self.data
	}
}

impl AsPixelsMut for PixelBuffer {
	/// Raw access. Marks the whole buffer dirty; narrow it with
	/// [`PixelBuffer::clear_dirty`] + [`PixelBuffer::mark_dirty`] if you know better.
	fn pixels_mut(&mut self) -> &mut [u8] {
		self.dirty = full_rect(self.size);
		&mut self.data
	}
}

fn byte_len(size: Dimensions<u32>) -> usize {
	size.width as usize * size.height as usize * 4
}

fn full_rect(size: Dimensions<u32>) -> Option<BoundingBox<u32>> {
	(size.width > 0 && size.height > 0).then(|| BoundingBox::new(0, 0, size.width, size.height))
}

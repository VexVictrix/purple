//! Scratch textures for effect layers, reused from render to render.

use super::{Gpu, Texture};
use crate::Result;
use crate::math::Dimensions;

/// Pool textures are allocated in steps of this many pixels, so layers of
/// slightly different sizes share them.
const STEP: u32 = 128;

/// A texture not used for this many renders is dropped.
const IDLE_RENDERS: u64 = 120;

/// Textures for one canvas's effect layers. Everything taken during a
/// render goes back with [`finish`](Self::finish) once the render is
/// submitted; the GPU runs submits in order, so reusing them in the next
/// render is safe.
#[derive(Default)]
pub(crate) struct TexturePool {
	free: Vec<(Texture, u64)>,
	taken: Vec<Texture>,
	renders: u64,
}

impl TexturePool {
	/// A render-target texture of exactly `size` (its allocation may be
	/// larger, see [`Texture::extent`]).
	pub(crate) fn take(&mut self, gpu: &Gpu, size: Dimensions<u32>) -> Result<Texture> {
		let area = |d: Dimensions<u32>| d.width as u64 * d.height as u64;
		// The smallest free texture it fits in, if it isn't wastefully big.
		let best = self
			.free
			.iter()
			.enumerate()
			.filter(|(_, (t, _))| {
				let extent = t.extent();
				extent.width >= size.width && extent.height >= size.height && area(extent) <= area(size) * 4 + (STEP * STEP) as u64
			})
			.min_by_key(|(_, (t, _))| area(t.extent()))
			.map(|(i, _)| i);
		let texture = match best {
			Some(i) => self.free.swap_remove(i).0.with_size(size),
			None => {
				gpu.check_size(size)?;
				let max = gpu.device().limits().max_texture_dimension_2d;
				let step = |v: u32| v.next_multiple_of(STEP).min(max);
				let extent = Dimensions::new(step(size.width), step(size.height));
				Texture::new(gpu, extent, wgpu::TextureUsages::RENDER_ATTACHMENT)?.with_size(size)
			}
		};
		self.taken.push(texture.clone());
		Ok(texture)
	}

	/// Keep `texture` (taken this render) out of the pool, until it's
	/// [given back](Self::give_back).
	pub(crate) fn keep(&mut self, texture: &Texture) {
		self.taken.retain(|t| t.id() != texture.id());
	}

	/// Return a texture [kept](Self::keep) earlier. It's reused from the
	/// next render on, once this one is submitted.
	pub(crate) fn give_back(&mut self, texture: Texture) {
		self.taken.push(texture);
	}

	/// Return everything taken, and drop textures idle for a while. Call
	/// it outside of rendering (dropping a texture takes the bindings lock).
	pub(crate) fn finish(&mut self) {
		self.renders += 1;
		let now = self.renders;
		self.free.extend(self.taken.drain(..).map(|t| (t, now)));
		self.free.retain(|(_, used)| now - used <= IDLE_RENDERS);
	}
}

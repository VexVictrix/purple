//! Custom shaders: [`Effect`]s (a fragment shader over a canvas), and
//! [`CustomPass`] for raw wgpu access to a canvas texture.

pub mod effect;
pub mod params;

pub use effect::{EFFECT_API, Effect, Filter, Reach};
pub(crate) use effect::EffectPlace;
#[cfg(feature = "wesl")]
pub use effect::{WESL_PACKAGE, wesl_compiler};
pub use params::{EffectParams, ShaderField, ShaderParams};

use crate::gpu::Gpu;
use crate::math::Dimensions;

/// What [`Canvas::custom_pass`](crate::canvas::Canvas::custom_pass) hands you:
/// record any wgpu commands that write `target`.
pub struct CustomPass<'a> {
	pub gpu: &'a Gpu,
	pub encoder: &'a mut wgpu::CommandEncoder,
	/// The canvas texture (format [`CANVAS_FORMAT`](crate::gpu::CANVAS_FORMAT)).
	/// Its current contents are kept unless you clear them. It may be
	/// allocated larger than the canvas: only the top-left `size` is shown,
	/// so set your render pass's viewport to it (see [`CustomPass::viewport`]).
	pub target: &'a wgpu::TextureView,
	/// The canvas size, in pixels.
	pub size: Dimensions<u32>,
}

impl CustomPass<'_> {
	/// Limit `pass` to the canvas: viewport and scissor at its size, so a
	/// full-screen triangle covers exactly the canvas.
	pub fn viewport(&self, pass: &mut wgpu::RenderPass<'_>) {
		let (width, height) = (self.size.width, self.size.height);
		pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
		pass.set_scissor_rect(0, 0, width, height);
	}
}

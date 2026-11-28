//! Custom shaders: [`Effect`]s (a fragment shader over a canvas), and
//! [`CustomPass`] for raw wgpu access to a canvas texture.

pub mod effect;

pub use effect::{EFFECT_API, Effect, Filter};
#[cfg(feature = "wesl")]
pub use effect::{WESL_PACKAGE, wesl_compiler};

use crate::gpu::Gpu;
use crate::prim::Dimensions;

/// What [`Canvas::custom_pass`](crate::canvas::Canvas::custom_pass) hands you:
/// record any wgpu commands that write `target`.
pub struct CustomPass<'a> {
	pub gpu: &'a Gpu,
	pub encoder: &'a mut wgpu::CommandEncoder,
	/// The canvas texture (format [`CANVAS_FORMAT`](crate::gpu::CANVAS_FORMAT)).
	/// Its current contents are kept unless you clear them.
	pub target: &'a wgpu::TextureView,
	pub size: Dimensions<u32>,
}

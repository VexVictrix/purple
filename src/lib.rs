//! purple: a graphics library on wgpu + vello_gpu.
//!
//! The core is headless: create a [`Gpu`](gpu::Gpu), make
//! [`Canvas`](canvas::Canvas)es and [`Texture`](canvas::Texture)s, draw,
//! [`flush`](canvas::Canvas::flush). Windowing (winit) builds on top of this.
//! All sizes and coordinates are physical pixels.

pub use crosslog;

pub mod canvas;
mod error;
pub mod gpu;
pub mod prim;
pub mod shapes;

pub use error::{Error, Result};

pub mod prelude {
	pub use crate::canvas::*;
	pub use crate::gpu::Gpu;
	pub use crate::prim::*;
	pub use crate::shapes::*;
	pub use crate::{Error, Result};
}

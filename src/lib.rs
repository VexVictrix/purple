//! purple: a graphics library on wgpu + vello_gpu.
//!
//! The core is headless: create a [`Gpu`](gpu::Gpu), make
//! [`Canvas`](canvas::Canvas)es and [`Texture`](canvas::Texture)s, draw,
//! [`flush`](canvas::Canvas::flush). Windowing (the `window` feature, on by
//! default) builds on top of this: see [`window::Purple`].
//! All sizes and coordinates are physical pixels.

// On the web wgpu types are single-threaded, so `Arc` there is only for cheap clones.
#![cfg_attr(
	all(target_family = "wasm", target_os = "unknown"),
	allow(clippy::arc_with_non_send_sync)
)]

pub use crosslog;
/// The wgpu purple is built on, for custom passes and pipelines.
pub use wgpu;

pub mod canvas;
mod error;
pub mod gpu;
pub mod prim;
pub mod shader;
pub mod shapes;
pub mod text;
#[cfg(feature = "window")]
pub mod window;

pub use error::{Error, Result};

/// Procedural macros (the `macros` feature, on by default).
///
/// `#[purple::window]` lets a window initializer's listeners share plain
/// `let mut` locals. (The attribute and the `window` module share a name;
/// Rust keeps macros and modules apart.)
#[cfg(feature = "macros")]
pub use purple_macros::window;

pub mod prelude {
	pub use crate::canvas::*;
	pub use crate::gpu::{Gpu, GpuOptions, RenderCore};
	pub use crate::prim::*;
	pub use crate::shader::{CustomPass, Effect, Filter as EffectFilter};
	pub use crate::shapes::*;
	pub use crate::text::*;
	#[cfg(feature = "window")]
	pub use crate::window::*;
	pub use crate::{Error, Result};
}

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

#[cfg(all(feature = "macros", feature = "window"))]
#[doc(hidden)]
#[path = "macro_support.rs"]
pub mod __private;

pub use error::{Error, Result};

/// Procedural macros (the `macros` feature, on by default).
///
/// - `#[purple::window]` lets a window initializer's listeners share plain
///   `let mut` locals.
/// - `#[purple::main]` turns a function taking `&AppContext` into the app's
///   entry point, on native and the web.
/// - `#[purple::application(title = "…", …)]` makes a window initializer the
///   whole app: one window, opened directly.
/// - `#[derive(ShaderParams)]` lays a struct out by WGSL's uniform rules,
///   for effect parameters (see [`shader::ShaderParams`]).
///
/// (The `window` attribute and the `window` module share a name; Rust keeps
/// macros and modules apart.)
#[cfg(feature = "macros")]
pub use purple_macros::{ShaderParams, application, main, window};

pub mod prelude {
	pub use crate::canvas::*;
	pub use crate::gpu::{Gpu, GpuOptions, RenderCore};
	pub use crate::prim::*;
	pub use crate::shader::{CustomPass, Effect, Filter as EffectFilter, ShaderParams};
	pub use crate::shapes::*;
	pub use crate::text::*;
	#[cfg(feature = "window")]
	pub use crate::window::*;
	pub use crate::{Error, Result};
	#[cfg(feature = "macros")]
	pub use purple_macros::ShaderParams;
}

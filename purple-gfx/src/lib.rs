//! purple-gfx: 2D graphics on [wgpu](https://wgpu.rs) and vello, with no
//! windowing. Windows live in `purple-app`, which re-exports this crate.
//!
//! Create a [`Gpu`](gpu::Gpu), make [`Canvas`](canvas::Canvas)es and
//! [`Texture`](gpu::Texture)s, draw shapes, text and images, run
//! [effects](shader::Effect), [`flush`](canvas::Canvas::flush).
//!
//! All sizes and coordinates are physical pixels.
//!
//! ```no_run
//! use purple_gfx::prelude::*;
//!
//! # fn main() -> purple_gfx::Result<()> {
//! let gpu = Gpu::new_blocking()?;
//! let mut canvas = gpu.create_canvas(256, 256)?;
//! canvas.clear(Color::WHITE);
//! canvas.fill(&circle(128.0, 128.0, 64.0), Color::RED, Affine::IDENTITY);
//! canvas.flush()?;
//! # Ok(())
//! # }
//! ```

// On the web wgpu types are single-threaded, so `Arc` there is only for cheap clones.
#![cfg_attr(
	all(target_family = "wasm", target_os = "unknown"),
	allow(clippy::arc_with_non_send_sync)
)]

extern crate self as purple_gfx;

pub use crosslog;
/// The wgpu purple is built on, for custom passes and pipelines.
pub use wgpu;

pub mod canvas;
pub mod color;
mod error;
pub mod gpu;
pub mod math;
pub mod prelude;
pub mod scene;
pub mod shader;
pub mod text;

pub use error::{Error, Result};

/// `#[derive(ShaderParams)]` lays a struct out by WGSL's uniform rules, for
/// effect parameters (see [`shader::ShaderParams`]). The `macros` feature,
/// on by default.
#[cfg(feature = "macros")]
pub use purple_macros::ShaderParams;

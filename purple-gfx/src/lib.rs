//! purple-gfx: 2D graphics on [wgpu](https://wgpu.rs) and vello, with no
//! windowing. Windows live in `purple-app`, which re-exports this crate.
//!
//! Create a [`Gpu`](gpu::Gpu), describe what to draw in a
//! [`Scene`](scene::Scene) (shapes, text, images, in groups), render it
//! into a [`Canvas`](canvas::Canvas), run [effects](shader::Effect) on the
//! pixels.
//!
//! Canvas and texture sizes are physical pixels; scene coordinates are
//! scene units, mapped to pixels by the canvas's view.
//!
//! ```no_run
//! use purple_gfx::prelude::*;
//!
//! # fn main() -> purple_gfx::Result<()> {
//! let gpu = Gpu::new_blocking()?;
//! let mut scene = Scene::new();
//! scene.add(scene.root(), Path::fill(&circle(128.0, 128.0, 64.0), Color::RED));
//!
//! let mut canvas = gpu.create_canvas(256, 256)?;
//! canvas.set_background(Color::WHITE);
//! canvas.render(&scene)?;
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
mod render;
pub mod scene;
pub mod shader;
pub mod text;

pub use error::{Error, Result};

/// `#[derive(ShaderParams)]` lays a struct out by WGSL's uniform rules, for
/// effect parameters (see [`shader::ShaderParams`]). The `macros` feature,
/// on by default.
#[cfg(feature = "macros")]
pub use purple_macros::ShaderParams;

//! purple: 2D graphics on [wgpu](https://wgpu.rs) and vello, with windows that
//! run natively and in the browser.
//!
//! - **Headless core:** create a [`Gpu`](gpu::Gpu), make
//!   [`Canvas`](canvas::Canvas)es and [`Texture`](canvas::Texture)s, draw shapes,
//!   text and images, run [effects](shader::Effect), [`flush`](canvas::Canvas::flush).
//! - **Windows** (the `window` feature, on by default): any number of windows, each
//!   set up by an initializer that adds event listeners and owns its data. See
//!   [`mod@window`].
//! - **Macros** (the `macros` feature, on by default): [`macro@application`],
//!   [`macro@main`], [`macro@window`] and [`derive@ShaderParams`].
//!
//! All sizes and coordinates are physical pixels.
//!
//! ```no_run
//! use purple::prelude::*;
//!
//! fn window_conf() -> WindowConfig {
//!     WindowConfig::new().with_title("Hello purple").with_size(800, 600)
//! }
//!
//! // The whole app: one window whose listeners share plain `let mut` locals.
//! #[purple::application(window_conf)]
//! fn hello(w: &mut WindowSetup) {
//!     let mut clicks = 0;
//!     w.on.mouse_down += |ctx, _button| clicks += 1;
//!     w.on.frame += |ctx| {
//!         ctx.canvas.clear(Color::rgb(24, 16, 36));
//!         ctx.canvas.text(
//!             &format!("{clicks} clicks"),
//!             &TextStyle::new(32.0, Color::WHITE),
//!             Affine::IDENTITY.translate(24, 24),
//!         );
//!     };
//! }
//! ```
//!
//! Without a window:
//!
//! ```no_run
//! use purple::prelude::*;
//!
//! # fn main() -> purple::Result<()> {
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

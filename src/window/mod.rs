//! Windows through winit (`window` feature).
//!
//! Deliberately minimal and single-threaded: one winit event loop on the
//! main thread drives every window. A resize reconfigures the surface and
//! resizes the canvas right away; frames are drawn on `RedrawRequested`.
//! The previous, threaded implementation lives in `legacy/window`.

pub mod app;
pub mod config;
pub mod context;
pub mod input;
mod present;
#[cfg(target_arch = "wasm32")]
mod web;
mod state;

pub use app::Purple;
pub use config::WindowConfig;
pub use context::{AppContext, WindowContext, WindowHandler};
pub use input::{ButtonState, Input, KeyCode, MouseButton};

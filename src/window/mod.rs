//! Windows through winit (`window` feature). Every window is equal: each
//! has its own canvas, input and handler, and none is the "main" one.

pub mod app;
pub mod config;
pub mod context;
pub mod input;
mod present;

pub use app::Purple;
pub use config::WindowConfig;
pub use context::{AppContext, WindowContext, WindowHandler};
pub use input::{ButtonState, Input, KeyCode, MouseButton};

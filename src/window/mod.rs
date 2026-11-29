//! Windows through winit (`window` feature).
//!
//! Deliberately minimal and single-threaded: one winit event loop on the
//! main thread drives every window. A resize reconfigures the surface and
//! resizes the canvas right away; frames are drawn on `RedrawRequested`,
//! paced by each window's [`Redraw`] mode.

pub mod app;
pub mod config;
pub mod context;
mod convert;
pub mod event;
pub mod input;
mod keys;
pub mod listeners;
pub mod on;
mod pacing;
mod present;
pub mod shared;
mod state;
pub mod vars;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod web;

pub use app::Purple;
pub use config::WindowConfig;
pub use context::{AppContext, MaybeSend, WindowContext, WindowId, WindowRef, WindowSetup};
pub use event::{Key, KeyEvent, LogicalKey, Modifiers, MouseButton, NamedKey, ScrollDelta};
pub use input::{ButtonState, Input};
pub use listeners::{Event, IntoListen, Listen, Subscription};
pub use on::{MessageEvent, MessageListener, WindowEvents};
pub use pacing::Redraw;
pub use shared::Shared;
pub use vars::{Var, Vars};

//! Windows through winit (the `window` feature).
//!
//! Every window is equal (none is the "main" one) and is set up by an
//! **initializer**: a closure or function that runs once the window and its
//! canvas exist. It creates the window's data and adds **event listeners**.
//!
//! ```no_run
//! use purple::prelude::*;
//!
//! #[purple::main]
//! fn main(app: &AppContext) -> purple::Result<()> {
//!     app.create_window(WindowConfig::new().with_title("Explicit"), |w| {
//!         // Window variables: values the window owns, shared by its listeners.
//!         let clicks = w.var(0u32);
//!
//!         w.on.mouse_down += move |ctx, _button| ctx[clicks] += 1;
//!         w.on.key_down += |ctx, key| {
//!             if key.key == Key::Escape {
//!                 ctx.close();
//!             }
//!         };
//!         w.on.frame += move |ctx| {
//!             let label = format!("{} clicks", ctx[clicks]);
//!             ctx.canvas.clear(Color::BLACK);
//!             ctx.canvas.text(&label, &TextStyle::new(24.0, Color::WHITE), Affine::IDENTITY);
//!         };
//!     })?;
//!     Ok(())
//! }
//! ```
//!
//! - **Events** ([`WindowEvents`], `w.on` / `ctx.on`): `+=` adds a listener for
//!   good; `.add(…)` returns a [`Subscription`] that removes it when dropped; a
//!   listener removes itself by returning [`Listen::Stop`]. Input can also be
//!   polled any time through `ctx.input` ([`Input`]): by position
//!   (`key(Key::KeyW)`) or by meaning in the user's layout (`char('z')`).
//! - **Window variables** ([`Var`]): `w.var(value)` returns a `Copy` handle; read
//!   and write it with `ctx[var]`. [`macro@crate::window`] turns plain `let mut`
//!   locals into these for you.
//! - **The context** ([`WindowContext`]): `ctx.canvas`, `ctx.input`, `ctx.vars` and
//!   `ctx.on` are fields, so they can be used together; `ctx.window()` changes the
//!   window ([`WindowRef`]), `ctx.app()` reaches the app ([`AppContext`]).
//! - **Between windows:** [`Shared`] for data several windows read and write;
//!   typed messages (`app.window(id).send(value)`, received with
//!   `w.on.message::<T>()`) for notifications.
//! - **Pacing** ([`Redraw`]): continuous, on demand, or a target frame rate.
//!
//! One winit event loop on the main thread drives every window (windows on
//! their own threads come later). A resize reconfigures the surface and resizes
//! the canvas right away; frames are drawn on `RedrawRequested`.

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

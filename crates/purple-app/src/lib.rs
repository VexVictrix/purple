//! purple-app: windows that run natively and in the browser, on top of
//! [`purple_gfx`]. Everything from purple-gfx is re-exported here, so an app
//! needs only this crate.
//!
//! - **Windows:** each window has fresh state shared by its listeners. Use
//!   [`AppContext::create_window`] for handwritten state or
//!   [`AppContext::create_window_inferred`] for a macro-defined window.
//! - **App state:** [`Purple::run_with_state`] owns one value you can read
//!   through [`AppContext::state`] from any callback.
//!
//! Windows draw [scenes](scene): each has one (`w.scene`, `ctx.scene`) that
//! is rendered whenever it changes. All sizes and coordinates are physical
//! pixels. Depending on it as
//! `purple = { package = "purple-app", … }` works too: the macros find the
//! crate under whatever name it has.
//!
//! ```no_run
//! # #[cfg(feature = "macros")]
//! # mod example {
//! use purple_app::prelude::*;
//!
//! #[purple_app::window]
//! fn hello(w: &mut WindowSetup) {
//!     #[state]
//!     let mut clicks = 0u32;
//!     #[state]
//!     let style = TextStyle::new(32.0, Color::WHITE);
//!     #[state]
//!     let label = w.scene.add(
//!         w.scene.root(),
//!         Text::new(w.gpu().fonts(), "0 clicks", &style).with_transform(Affine::IDENTITY.translate(24, 24)),
//!     );
//!     w.canvas.set_background(Color::rgb(24, 16, 36));
//!
//!     w.on.mouse_down += |ctx, _button| {
//!         clicks += 1;
//!         let text = format!("{clicks} clicks");
//!         ctx.scene[label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &style);
//!     };
//!     w.on.key_down += |ctx, key| {
//!         if key.key == Key::Escape {
//!             clicks = 0;
//!             ctx.scene[label].layout = TextLayout::new(ctx.gpu().fonts(), "0 clicks", &style);
//!         }
//!     };
//! }
//!
//! #[purple_app::main]
//! fn main(app: &AppContext) -> purple_app::Result<()> {
//!     let config = WindowConfig::new().with_title("Hello purple").with_size(800, 600);
//!     app.create_window_inferred(config, hello)?;
//!     Ok(())
//! }
//! # }
//! ```

// On the web wgpu types are single-threaded, so `Arc` there is only for cheap clones.
#![cfg_attr(
	all(target_family = "wasm", target_os = "unknown"),
	allow(clippy::arc_with_non_send_sync)
)]

extern crate self as purple_app;

pub use purple_gfx;
pub use purple_gfx::{Error, Result, canvas, color, crosslog, gpu, math, scene, shader, text, wgpu};

mod app;
pub mod events;
pub mod input;
mod messenger;
mod pacing;
mod runner;
pub mod shared;
mod state;
pub mod window;

pub use app::{AppContext, AppData, MaybeSend, Purple};
pub use events::{Event, IntoListen, Listen, MessageEvent, MessageListener, Subscription, WindowEvents};
pub use input::{ButtonState, Input, Key, KeyEvent, LogicalKey, Modifiers, MouseButton, NamedKey, ScrollDelta};
pub use messenger::Messenger;
pub use pacing::Redraw;
pub use shared::Shared;
pub use window::{
	Anchor, ExclusiveZone, KeyboardMode, LayerShell, ShellLayer, WindowConfig, WindowContext, WindowId, WindowRef,
	WindowSetup,
};

#[cfg(feature = "macros")]
#[doc(hidden)]
pub mod __private;

/// Procedural macros (the `macros` feature, on by default).
///
/// - `#[purple_app::main]` turns a function taking `&AppContext` into the app's
///   entry point, on native and the web.
/// - `#[purple_app::application(config_fn)]` makes a window initializer the
///   whole app: one window, opened directly.
/// - `#[purple_app::window]` infers window state from marked `#[state] let` bindings.
/// - `#[derive(ShaderParams)]` lays a struct out by WGSL's uniform rules,
///   for effect parameters (see [`shader::ShaderParams`]).
#[cfg(feature = "macros")]
pub use purple_macros::{ShaderParams, application, main, window};

pub mod prelude {
	pub use crate::{
		Anchor, AppContext, AppData, ButtonState, Event, ExclusiveZone, Input, IntoListen, Key, KeyEvent, KeyboardMode,
		LayerShell, Listen, LogicalKey, MaybeSend, MessageEvent, MessageListener, Messenger, Modifiers, MouseButton,
		NamedKey, Purple, Redraw, ScrollDelta, Shared, ShellLayer, Subscription, WindowConfig, WindowContext,
		WindowEvents, WindowId, WindowRef, WindowSetup,
	};
	pub use purple_gfx::prelude::*;
}

//! purple-app: windows that run natively and in the browser, on top of
//! [`purple_gfx`]. Everything from purple-gfx is re-exported here, so an app
//! needs only this crate.
//!
//! - **Windows:** any number of windows, each set up by an initializer that
//!   adds event listeners and returns the window's state, which every
//!   listener gets. See [`Purple`], [`AppContext`] and [`WindowSetup`].
//! - **Macros** (the `macros` feature, on by default): [`macro@application`],
//!   [`macro@main`] and [`derive@ShaderParams`].
//!
//! Windows draw [scenes](scene): each has one (`w.scene`, `ctx.scene`) that
//! is rendered whenever it changes. All sizes and coordinates are physical
//! pixels. Depending on it as
//! `purple = { package = "purple-app", … }` works too: the macros find the
//! crate under whatever name it has.
//!
//! ```no_run
//! use purple_app::prelude::*;
//!
//! fn window_conf() -> WindowConfig {
//!     WindowConfig::new().with_title("Hello purple").with_size(800, 600)
//! }
//!
//! /// What the window's listeners share.
//! struct Hello {
//!     clicks: u32,
//!     label: NodeId<Text>,
//!     style: TextStyle,
//! }
//!
//! // The whole app: one window.
//! #[purple_app::application(window_conf)]
//! fn hello(w: &mut WindowSetup<Hello>) -> Hello {
//!     let style = TextStyle::new(32.0, Color::WHITE);
//!     let label = w.scene.add(
//!         w.scene.root(),
//!         Text::new(w.gpu().fonts(), "0 clicks", &style).with_transform(Affine::IDENTITY.translate(24, 24)),
//!     );
//!     w.canvas.set_background(Color::rgb(24, 16, 36));
//!     w.on.mouse_down += |s, ctx, _button| {
//!         s.clicks += 1;
//!         let text = format!("{} clicks", s.clicks);
//!         ctx.scene[s.label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.style);
//!     };
//!     Hello { clicks: 0, label, style }
//! }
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
mod pacing;
mod runner;
pub mod shared;
mod state;
pub mod window;

pub use app::{AppContext, MaybeSend, Purple};
pub use events::{Event, IntoListen, Listen, MessageEvent, MessageListener, Subscription, WindowEvents};
pub use input::{ButtonState, Input, Key, KeyEvent, LogicalKey, Modifiers, MouseButton, NamedKey, ScrollDelta};
pub use pacing::Redraw;
pub use shared::Shared;
pub use window::{WindowConfig, WindowContext, WindowId, WindowRef, WindowSetup};

#[cfg(feature = "macros")]
#[doc(hidden)]
pub mod __private;

/// Procedural macros (the `macros` feature, on by default).
///
/// - `#[purple_app::main]` turns a function taking `&AppContext` into the app's
///   entry point, on native and the web.
/// - `#[purple_app::application(config_fn)]` makes a window initializer the
///   whole app: one window, opened directly.
/// - `#[derive(ShaderParams)]` lays a struct out by WGSL's uniform rules,
///   for effect parameters (see [`shader::ShaderParams`]).
#[cfg(feature = "macros")]
pub use purple_macros::{ShaderParams, application, main};

pub mod prelude {
	pub use crate::{
		AppContext, ButtonState, Event, Input, IntoListen, Key, KeyEvent, Listen, LogicalKey, MaybeSend, MessageEvent,
		MessageListener, Modifiers, MouseButton, NamedKey, Purple, Redraw, ScrollDelta, Shared, Subscription,
		WindowConfig, WindowContext, WindowEvents, WindowId, WindowRef, WindowSetup,
	};
	pub use purple_gfx::prelude::*;
}

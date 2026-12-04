//! Layer surfaces: windows that are part of the desktop rather than apps.
//!
//! On Wayland, a panel, a dock, a wallpaper, a launcher or an on-screen
//! overlay isn't a normal window. It is a *layer surface* (protocol
//! `zwlr_layer_shell_v1`): it belongs to a monitor, is attached to some of
//! its edges, and sits on one of four layers, back to front:
//!
//! `Background` → `Bottom` → normal windows → `Top` → `Overlay`
//!
//! A panel can also reserve a strip of the monitor (its *exclusive zone*),
//! which maximized windows then stay out of.
//!
//! Open one like any window, with [`WindowConfig::with_layer_shell`]. Its
//! size is the size asked for: 0 on an axis stretches it between the two
//! anchors on that axis. Everything else (scenes, events, input, redraws)
//! works as in a normal window.
//!
//! ```no_run
//! # use purple_app::prelude::*;
//! // A 32-pixel bar across the top of the screen.
//! let config = WindowConfig::new().with_size(0, 32).with_layer_shell(
//!     LayerShell::new("panel")
//!         .with_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT)
//!         .with_exclusive_zone(ExclusiveZone::Auto),
//! );
//! ```
//!
//! Layer surfaces need a Wayland compositor that has the layer shell
//! (wlroots-based ones, KDE, Waycore; not GNOME). Opening one anywhere else
//! fails with [`Error::Window`](crate::Error::Window). All sizes are physical
//! pixels, like everywhere in purple.
//!
//! [`WindowConfig::with_layer_shell`]: super::WindowConfig::with_layer_shell

use std::ops::{BitOr, BitOrAssign};

/// How a layer surface is placed. See the [module docs](self).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerShell {
	/// Which layer it lives on. Default: [`ShellLayer::Top`].
	pub layer: ShellLayer,
	/// The monitor edges it is attached to. Default: none (centred).
	pub anchor: Anchor,
	/// How much of the monitor it keeps windows out of. Default: none.
	pub exclusive_zone: ExclusiveZone,
	/// Distance from the anchored edges in physical pixels: top, right,
	/// bottom, left.
	pub margin: [i32; 4],
	/// Whether it gets keyboard input. Default: [`KeyboardMode::None`].
	pub keyboard: KeyboardMode,
	/// What kind of surface it is ("panel", "wallpaper", ...), for the
	/// compositor's rules. Set when the window opens; changing it later
	/// does nothing.
	pub namespace: String,
}

impl LayerShell {
	pub fn new(namespace: impl Into<String>) -> Self {
		Self {
			layer: ShellLayer::Top,
			anchor: Anchor::NONE,
			exclusive_zone: ExclusiveZone::None,
			margin: [0; 4],
			keyboard: KeyboardMode::None,
			namespace: namespace.into(),
		}
	}

	pub fn with_layer(mut self, layer: ShellLayer) -> Self {
		self.layer = layer;
		self
	}

	pub fn with_anchor(mut self, anchor: Anchor) -> Self {
		self.anchor = anchor;
		self
	}

	pub fn with_exclusive_zone(mut self, zone: ExclusiveZone) -> Self {
		self.exclusive_zone = zone;
		self
	}

	/// Distance from the anchored edges, in physical pixels.
	pub fn with_margin(mut self, top: i32, right: i32, bottom: i32, left: i32) -> Self {
		self.margin = [top, right, bottom, left];
		self
	}

	pub fn with_keyboard(mut self, keyboard: KeyboardMode) -> Self {
		self.keyboard = keyboard;
		self
	}
}

/// The layers, back to front. Normal windows go between [`Bottom`](Self::Bottom)
/// and [`Top`](Self::Top).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ShellLayer {
	/// Wallpapers.
	Background,
	/// Below windows: desktop widgets.
	Bottom,
	/// Above windows: panels, docks, launchers.
	#[default]
	Top,
	/// Above everything, fullscreen windows too: notifications, overlays,
	/// lock screens.
	Overlay,
}

/// Monitor edges a layer surface is attached to. Combine with `|`:
/// `Anchor::TOP | Anchor::LEFT | Anchor::RIGHT` is a bar along the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Anchor(u8);

impl Anchor {
	pub const NONE: Self = Self(0);
	pub const TOP: Self = Self(1);
	pub const BOTTOM: Self = Self(2);
	pub const LEFT: Self = Self(4);
	pub const RIGHT: Self = Self(8);
	/// All four edges: the whole monitor (a wallpaper).
	pub const ALL: Self = Self(15);

	/// Whether every edge in `other` is in `self`.
	pub const fn contains(self, other: Self) -> bool {
		self.0 & other.0 == other.0
	}

	pub(crate) const fn bits(self) -> u32 {
		self.0 as u32
	}
}

impl BitOr for Anchor {
	type Output = Self;

	fn bitor(self, other: Self) -> Self {
		Self(self.0 | other.0)
	}
}

impl BitOrAssign for Anchor {
	fn bitor_assign(&mut self, other: Self) {
		self.0 |= other.0;
	}
}

/// How much of the monitor a layer surface reserves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ExclusiveZone {
	/// Its own thickness, when it is anchored along one edge (a bar);
	/// otherwise nothing. Follows the surface's size.
	Auto,
	/// This many physical pixels from the anchored edge.
	Exact(u32),
	/// Nothing reserved, but kept out of other surfaces' zones.
	#[default]
	None,
	/// Nothing reserved, and placed over other surfaces' zones too (a
	/// wallpaper covering the whole monitor).
	Ignore,
}

/// Keyboard input for a layer surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum KeyboardMode {
	/// Never gets keys.
	#[default]
	None,
	/// Gets every key while it is shown on the top or overlay layer (a
	/// launcher, a lock screen).
	Exclusive,
	/// Focused when clicked, like a window.
	OnDemand,
}

/// The same settings in winit's types (purple-winit's patch).
#[cfg(free_unix)]
pub(crate) fn to_winit(shell: &LayerShell) -> winit::platform::wayland::LayerShellAttributes {
	use winit::platform::wayland as w;
	w::LayerShellAttributes {
		layer: match shell.layer {
			ShellLayer::Background => w::Layer::Background,
			ShellLayer::Bottom => w::Layer::Bottom,
			ShellLayer::Top => w::Layer::Top,
			ShellLayer::Overlay => w::Layer::Overlay,
		},
		anchor: w::Anchor::from_bits_truncate(shell.anchor.bits()),
		exclusive_zone: match shell.exclusive_zone {
			ExclusiveZone::Auto => w::ExclusiveZone::Auto,
			ExclusiveZone::Exact(px) => w::ExclusiveZone::Exact(px),
			ExclusiveZone::None => w::ExclusiveZone::None,
			ExclusiveZone::Ignore => w::ExclusiveZone::Ignore,
		},
		margin: shell.margin,
		keyboard_interactivity: match shell.keyboard {
			KeyboardMode::None => w::KeyboardInteractivity::None,
			KeyboardMode::Exclusive => w::KeyboardInteractivity::Exclusive,
			KeyboardMode::OnDemand => w::KeyboardInteractivity::OnDemand,
		},
		namespace: shell.namespace.clone(),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn anchors_combine() {
		let bar = Anchor::TOP | Anchor::LEFT | Anchor::RIGHT;
		assert!(bar.contains(Anchor::TOP | Anchor::LEFT));
		assert!(!bar.contains(Anchor::BOTTOM));
		assert!(Anchor::ALL.contains(bar));
		assert!(bar.contains(Anchor::NONE));
	}
}

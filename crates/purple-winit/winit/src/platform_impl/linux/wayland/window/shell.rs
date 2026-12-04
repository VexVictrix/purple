//! purple-winit: the role of a window's surface, an xdg toplevel (a normal
//! window) or a wlr layer surface (a panel, wallpaper, launcher or overlay).
//!
//! The window code was written for xdg toplevels. [`ShellSurface`] has the
//! same methods as sctk's `Window`; on a layer surface the ones that only mean
//! something for a toplevel (title, maximize, interactive move, ...) do
//! nothing.

use std::num::NonZeroU32;

use sctk::reexports::client::protocol::wl_output::WlOutput;
use sctk::reexports::client::protocol::wl_seat::WlSeat;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::Proxy;
use sctk::reexports::protocols::xdg::shell::client::xdg_toplevel::{ResizeEdge, XdgToplevel};
use sctk::shell::wlr_layer::{
    Anchor as SctkAnchor, KeyboardInteractivity as SctkKeyboard, Layer as SctkLayer, LayerSurface,
    SurfaceKind,
};
use sctk::shell::xdg::window::{DecorationMode, Window};
use sctk::shell::xdg::XdgSurface;
use sctk::shell::WaylandSurface;

use crate::dpi::{LogicalSize, PhysicalSize};
use crate::platform::wayland::{
    Anchor, ExclusiveZone, KeyboardInteractivity, Layer, LayerShellAttributes,
};

#[derive(Debug, Clone)]
pub enum ShellSurface {
    Xdg(Window),
    Layer(LayerSurface),
}

impl ShellSurface {
    pub fn wl_surface(&self) -> &WlSurface {
        match self {
            Self::Xdg(window) => window.wl_surface(),
            Self::Layer(layer) => layer.wl_surface(),
        }
    }

    pub fn xdg(&self) -> Option<&Window> {
        match self {
            Self::Xdg(window) => Some(window),
            Self::Layer(_) => None,
        }
    }

    pub fn layer(&self) -> Option<&LayerSurface> {
        match self {
            Self::Xdg(_) => None,
            Self::Layer(layer) => Some(layer),
        }
    }

    pub fn xdg_toplevel(&self) -> Option<&XdgToplevel> {
        self.xdg().map(|window| window.xdg_toplevel())
    }

    pub fn ack_configure(&self, serial: u32) {
        match self {
            Self::Xdg(window) => window.xdg_surface().ack_configure(serial),
            Self::Layer(layer) => layer.ack_configure(serial),
        }
    }

    pub fn commit(&self) {
        self.wl_surface().commit();
    }

    pub fn set_buffer_scale(&self, scale: u32) -> Result<(), sctk::shell::Unsupported> {
        match self {
            Self::Xdg(window) => window.set_buffer_scale(scale),
            Self::Layer(layer) => layer.set_buffer_scale(scale),
        }
    }

    pub fn set_window_geometry(&self, x: i32, y: i32, width: i32, height: i32) {
        if let Some(window) = self.xdg() {
            window.xdg_surface().set_window_geometry(x, y, width, height);
        }
    }

    pub fn set_title(&self, title: impl Into<String>) {
        if let Some(window) = self.xdg() {
            window.set_title(title);
        }
    }

    pub fn set_app_id(&self, app_id: impl Into<String>) {
        if let Some(window) = self.xdg() {
            window.set_app_id(app_id);
        }
    }

    pub fn set_min_size(&self, size: Option<(u32, u32)>) {
        if let Some(window) = self.xdg() {
            window.set_min_size(size);
        }
    }

    pub fn set_max_size(&self, size: Option<(u32, u32)>) {
        if let Some(window) = self.xdg() {
            window.set_max_size(size);
        }
    }

    pub fn set_minimized(&self) {
        if let Some(window) = self.xdg() {
            window.set_minimized();
        }
    }

    pub fn set_maximized(&self) {
        if let Some(window) = self.xdg() {
            window.set_maximized();
        }
    }

    pub fn unset_maximized(&self) {
        if let Some(window) = self.xdg() {
            window.unset_maximized();
        }
    }

    pub fn set_fullscreen(&self, output: Option<&WlOutput>) {
        if let Some(window) = self.xdg() {
            window.set_fullscreen(output);
        }
    }

    pub fn unset_fullscreen(&self) {
        if let Some(window) = self.xdg() {
            window.unset_fullscreen();
        }
    }

    pub fn request_decoration_mode(&self, mode: Option<DecorationMode>) {
        if let Some(window) = self.xdg() {
            window.request_decoration_mode(mode);
        }
    }

    pub fn resize(&self, seat: &WlSeat, serial: u32, edge: ResizeEdge) {
        if let Some(window) = self.xdg() {
            window.resize(seat, serial, edge);
        }
    }

    pub fn move_(&self, seat: &WlSeat, serial: u32) {
        if let Some(window) = self.xdg() {
            window.move_(seat, serial);
        }
    }

    pub fn show_window_menu(&self, seat: &WlSeat, serial: u32, position: (i32, i32)) {
        if let Some(window) = self.xdg() {
            window.show_window_menu(seat, serial, position);
        }
    }
}

/// A layer surface's settings, kept so they can be sent again in logical
/// pixels when the scale factor changes.
#[derive(Debug, Clone)]
pub struct LayerState {
    pub attributes: LayerShellAttributes,
    /// The size asked for, in physical pixels; 0 lets the compositor pick
    /// (stretched between opposite anchors).
    pub requested_size: PhysicalSize<u32>,
}

impl LayerState {
    /// Sends every setting to the compositor, converted to logical pixels.
    /// Like all layer-surface state it applies with the next commit.
    pub fn apply(&self, layer: &LayerSurface, scale: f64, size: LogicalSize<u32>) {
        let a = &self.attributes;
        let logical = |px: i32| (px as f64 / scale).round() as i32;
        let version = match layer.kind() {
            SurfaceKind::Wlr(wlr) => wlr.version(),
            _ => 1,
        };
        // Changing the layer needs version 2; before that it is fixed at creation.
        if version >= 2 {
            layer.set_layer(sctk_layer(a.layer));
        }
        layer.set_anchor(SctkAnchor::from_bits_truncate(a.anchor.bits()));
        let requested = self.requested_size;
        layer.set_size(
            logical(requested.width as i32) as u32,
            logical(requested.height as i32) as u32,
        );
        let [top, right, bottom, left] = a.margin;
        layer.set_margin(logical(top), logical(right), logical(bottom), logical(left));
        layer.set_keyboard_interactivity(match a.keyboard_interactivity {
            KeyboardInteractivity::None => SctkKeyboard::None,
            KeyboardInteractivity::Exclusive => SctkKeyboard::Exclusive,
            // `on_demand` is new in version 4.
            KeyboardInteractivity::OnDemand if version >= 4 => SctkKeyboard::OnDemand,
            KeyboardInteractivity::OnDemand => SctkKeyboard::None,
        });
        layer.set_exclusive_zone(match a.exclusive_zone {
            ExclusiveZone::Auto => auto_exclusive_zone(a.anchor, size),
            ExclusiveZone::Exact(px) => logical(px as i32).max(0),
            ExclusiveZone::None => 0,
            ExclusiveZone::Ignore => -1,
        });
    }
}

pub fn sctk_layer(layer: Layer) -> SctkLayer {
    match layer {
        Layer::Background => SctkLayer::Background,
        Layer::Bottom => SctkLayer::Bottom,
        Layer::Top => SctkLayer::Top,
        Layer::Overlay => SctkLayer::Overlay,
    }
}

/// The exclusive zone a bar along one edge needs: its thickness. Anchored to
/// one edge (alone or with both of its neighbours) the surface reserves its
/// size across that edge; anchored any other way, nothing.
fn auto_exclusive_zone(anchor: Anchor, size: LogicalSize<u32>) -> i32 {
    let vertical = anchor.contains(Anchor::TOP) != anchor.contains(Anchor::BOTTOM);
    let horizontal = anchor.contains(Anchor::LEFT) != anchor.contains(Anchor::RIGHT);
    match (vertical, horizontal) {
        (true, false) => size.height as i32,
        (false, true) => size.width as i32,
        _ => 0,
    }
}

/// A layer configure as a window configure: 0 means "pick your own size".
pub fn layer_configure_size(width: u32, height: u32) -> (Option<NonZeroU32>, Option<NonZeroU32>) {
    (NonZeroU32::new(width), NonZeroU32::new(height))
}

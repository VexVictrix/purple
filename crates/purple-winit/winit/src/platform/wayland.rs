//! # Wayland
//!
//! **Note:** Windows don't appear on Wayland until you draw/present to them.
//!
//! By default, Winit loads system libraries using `dlopen`. This can be
//! disabled by disabling the `"wayland-dlopen"` cargo feature.
//!
//! ## Client-side decorations
//!
//! Winit provides client-side decorations by default, but the behaviour can
//! be controlled with the following feature flags:
//!
//! * `wayland-csd-adwaita` (default).
//! * `wayland-csd-adwaita-crossfont`.
//! * `wayland-csd-adwaita-notitle`.

use std::ffi::c_void;
use std::ptr::NonNull;

use crate::dpi::PhysicalSize;
use crate::event_loop::{ActiveEventLoop, EventLoop, EventLoopBuilder};
use crate::monitor::MonitorHandle;
use crate::window::{Window, WindowAttributes};

pub use crate::window::Theme;

/// Additional methods on [`ActiveEventLoop`] that are specific to Wayland.
pub trait ActiveEventLoopExtWayland {
    /// True if the [`ActiveEventLoop`] uses Wayland.
    fn is_wayland(&self) -> bool;
}

impl ActiveEventLoopExtWayland for ActiveEventLoop {
    #[inline]
    fn is_wayland(&self) -> bool {
        self.p.is_wayland()
    }
}

/// Additional methods on [`EventLoop`] that are specific to Wayland.
pub trait EventLoopExtWayland {
    /// True if the [`EventLoop`] uses Wayland.
    fn is_wayland(&self) -> bool;
}

impl<T: 'static> EventLoopExtWayland for EventLoop<T> {
    #[inline]
    fn is_wayland(&self) -> bool {
        self.event_loop.is_wayland()
    }
}

/// Additional methods on [`EventLoopBuilder`] that are specific to Wayland.
pub trait EventLoopBuilderExtWayland {
    /// Force using Wayland.
    fn with_wayland(&mut self) -> &mut Self;

    /// Whether to allow the event loop to be created off of the main thread.
    ///
    /// By default, the window is only allowed to be created on the main
    /// thread, to make platform compatibility easier.
    fn with_any_thread(&mut self, any_thread: bool) -> &mut Self;
}

impl<T> EventLoopBuilderExtWayland for EventLoopBuilder<T> {
    #[inline]
    fn with_wayland(&mut self) -> &mut Self {
        self.platform_specific.forced_backend = Some(crate::platform_impl::Backend::Wayland);
        self
    }

    #[inline]
    fn with_any_thread(&mut self, any_thread: bool) -> &mut Self {
        self.platform_specific.any_thread = any_thread;
        self
    }
}

/// Additional methods on [`Window`] that are specific to Wayland.
///
/// [`Window`]: crate::window::Window
pub trait WindowExtWayland {
    /// Returns `xdg_toplevel` of the window or [`None`] if the window is X11 window.
    fn xdg_toplevel(&self) -> Option<NonNull<c_void>>;

    /// purple-winit: acknowledge each resize together with the first buffer drawn
    /// at the new size, instead of as soon as the compositor proposes it. The
    /// compositor then never shows a buffer at a size it wasn't drawn for, and
    /// (with most compositors) paces an interactive resize to the app's frames.
    ///
    /// When on, call [`pre_present_notify_for_size`](Self::pre_present_notify_for_size)
    /// before every present instead of [`Window::pre_present_notify`], or resizes are
    /// never acknowledged. [`Window::inner_size`] and `Resized` still report a new size
    /// right away. Off by default; does nothing on X11.
    fn set_synchronized_resize(&self, synchronized: bool);

    /// purple-winit: like [`Window::pre_present_notify`], for a buffer of `size`
    /// physical pixels. If that is the window's current size, a pending resize is
    /// acknowledged with it (see [`set_synchronized_resize`](Self::set_synchronized_resize)).
    /// Call it right before presenting. On X11 it is `pre_present_notify`.
    fn pre_present_notify_for_size(&self, size: PhysicalSize<u32>);

    /// purple-winit: change a layer surface's settings (see
    /// [`WindowAttributesExtWayland::with_layer_shell`]). They apply with the next
    /// frame. Does nothing on a normal window or on X11.
    fn set_layer_shell(&self, attributes: LayerShellAttributes);
}

impl WindowExtWayland for Window {
    #[inline]
    fn xdg_toplevel(&self) -> Option<NonNull<c_void>> {
        #[allow(clippy::single_match)]
        match &self.window {
            #[cfg(x11_platform)]
            crate::platform_impl::Window::X(_) => None,
            #[cfg(wayland_platform)]
            crate::platform_impl::Window::Wayland(window) => window.xdg_toplevel(),
        }
    }

    #[inline]
    fn set_synchronized_resize(&self, synchronized: bool) {
        match &self.window {
            #[cfg(x11_platform)]
            crate::platform_impl::Window::X(_) => {},
            #[cfg(wayland_platform)]
            crate::platform_impl::Window::Wayland(window) => {
                window.set_synchronized_resize(synchronized)
            },
        }
    }

    #[inline]
    fn pre_present_notify_for_size(&self, size: PhysicalSize<u32>) {
        match &self.window {
            #[cfg(x11_platform)]
            crate::platform_impl::Window::X(_) => self.pre_present_notify(),
            #[cfg(wayland_platform)]
            crate::platform_impl::Window::Wayland(window) => {
                window.pre_present_notify_for_size(size)
            },
        }
    }

    #[inline]
    fn set_layer_shell(&self, attributes: LayerShellAttributes) {
        match &self.window {
            #[cfg(x11_platform)]
            crate::platform_impl::Window::X(_) => {},
            #[cfg(wayland_platform)]
            crate::platform_impl::Window::Wayland(window) => window.set_layer_shell(attributes),
        }
    }
}

/// Additional methods on [`WindowAttributes`] that are specific to Wayland.
pub trait WindowAttributesExtWayland {
    /// Build window with the given name.
    ///
    /// The `general` name sets an application ID, which should match the `.desktop`
    /// file distributed with your program. The `instance` is a `no-op`.
    ///
    /// For details about application ID conventions, see the
    /// [Desktop Entry Spec](https://specifications.freedesktop.org/desktop-entry-spec/desktop-entry-spec-latest.html#desktop-file-id)
    fn with_name(self, general: impl Into<String>, instance: impl Into<String>) -> Self;

    /// purple-winit: make the window a *layer surface* (protocol
    /// `zwlr_layer_shell_v1`) instead of a normal window: a panel, wallpaper,
    /// launcher or overlay that belongs to a monitor, anchored to its edges.
    ///
    /// The inner size is the size asked for; 0 on an axis stretches the surface
    /// between the two anchors on that axis (a bar anchored left and right with
    /// width 0 spans the screen). The compositor sends the actual size as a
    /// normal resize. Title, decorations, min/max size, maximize and fullscreen
    /// don't apply to a layer surface and are ignored.
    ///
    /// Creating the window fails if the compositor has no layer shell (GNOME,
    /// for one). Ignored on X11.
    fn with_layer_shell(self, attributes: LayerShellAttributes) -> Self;
}

impl WindowAttributesExtWayland for WindowAttributes {
    #[inline]
    fn with_name(mut self, general: impl Into<String>, instance: impl Into<String>) -> Self {
        self.platform_specific.name =
            Some(crate::platform_impl::ApplicationName::new(general.into(), instance.into()));
        self
    }

    #[inline]
    fn with_layer_shell(mut self, attributes: LayerShellAttributes) -> Self {
        self.platform_specific.layer_shell = Some(attributes);
        self
    }
}

/// purple-winit: how a layer surface is placed (see
/// [`WindowAttributesExtWayland::with_layer_shell`]). Sizes are physical pixels;
/// winit converts them with the window's scale factor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerShellAttributes {
    /// Which layer it lives on.
    pub layer: Layer,
    /// The monitor edges it is attached to. None: centred.
    pub anchor: Anchor,
    /// How much of the screen it keeps windows out of.
    pub exclusive_zone: ExclusiveZone,
    /// Distance from the anchored edges: top, right, bottom, left.
    pub margin: [i32; 4],
    /// Whether and how it gets keyboard input.
    pub keyboard_interactivity: KeyboardInteractivity,
    /// What kind of surface it is ("panel", "wallpaper", ...), for the
    /// compositor's rules. Can't be changed after creation.
    pub namespace: String,
}

impl Default for LayerShellAttributes {
    fn default() -> Self {
        Self {
            layer: Layer::Top,
            anchor: Anchor::empty(),
            exclusive_zone: ExclusiveZone::None,
            margin: [0; 4],
            keyboard_interactivity: KeyboardInteractivity::None,
            namespace: String::new(),
        }
    }
}

/// purple-winit: the layers, back to front. Normal windows go between
/// `Bottom` and `Top`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Layer {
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

bitflags::bitflags! {
    /// purple-winit: monitor edges a layer surface is attached to.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Anchor: u32 {
        const TOP = 1;
        const BOTTOM = 2;
        const LEFT = 4;
        const RIGHT = 8;
    }
}

/// purple-winit: how much of the monitor a layer surface reserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExclusiveZone {
    /// Its own thickness, when it is anchored along one edge (a bar);
    /// otherwise nothing. Follows the surface's size.
    Auto,
    /// This many physical pixels from the anchored edge.
    Exact(u32),
    /// Nothing reserved, but moved out of other surfaces' zones.
    #[default]
    None,
    /// Nothing reserved, and placed over other surfaces' zones too (a
    /// wallpaper covering the whole monitor).
    Ignore,
}

/// purple-winit: keyboard input for a layer surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KeyboardInteractivity {
    /// Never gets keys.
    #[default]
    None,
    /// Gets every key while it is shown on the top or overlay layer (a
    /// launcher, a lock screen).
    Exclusive,
    /// Focused when clicked, like a window.
    OnDemand,
}

/// Additional methods on `MonitorHandle` that are specific to Wayland.
pub trait MonitorHandleExtWayland {
    /// Returns the inner identifier of the monitor.
    fn native_id(&self) -> u32;
}

impl MonitorHandleExtWayland for MonitorHandle {
    #[inline]
    fn native_id(&self) -> u32 {
        self.inner.native_identifier()
    }
}

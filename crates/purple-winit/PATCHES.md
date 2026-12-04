# purple-winit

Patched copies of two crates, used by the whole workspace through
`[patch.crates-io]` in the root `Cargo.toml`:

| Crate | Version | Patch |
|---|---|---|
| `winit` | 0.30.13 | [`patches/winit-0.30.13.patch`](patches/winit-0.30.13.patch) |
| `smithay-client-toolkit` | 0.19.2 | [`patches/smithay-client-toolkit-0.19.2.patch`](patches/smithay-client-toolkit-0.19.2.patch) |

They do two things: [synchronized resize](#what-it-fixes-synchronized-resize-on-wayland)
and [layer surfaces](#what-it-adds-layer-surfaces-on-wayland).

Each directory is the crate as published on crates.io (minus `Cargo.lock` and
the `.cargo_*` files) with its patch applied. Every changed line is marked
`purple-winit`.

`[patch]` only applies inside this workspace. A crate that depends on
`purple-app` from crates.io gets stock winit, and windows on Wayland then
behave as they did before these patches: they work, but a resize is shown one
frame late and slightly stretched. To get the fix there too, that crate needs
the same `[patch.crates-io]` lines.

## What it fixes: synchronized resize on Wayland

On Wayland the compositor proposes a size (`xdg_surface.configure`) and the
client agrees to it (`ack_configure`). The compositor applies the new size with
the first buffer committed after the ack. Stock winit 0.30 does two things that
make that buffer the wrong one:

1. sctk acks every configure as soon as it arrives, before winit or the app
   have seen it. The next commit is a frame drawn for the *old* size, and the
   compositor treats it as the answer to the new one.
2. winit then sends the new window geometry and `wp_viewport.set_destination`
   right away, so that old-size frame is scaled to the new size: squashed or
   stretched.

The fix is to send the ack, geometry, viewport and decorations together with
the first buffer drawn at the new size. The window follows the mouse with
each frame. When frames are slow it moves in steps, but every step is a frame
drawn for that size, placed where the pointer is now. Nothing is shown late or
stretched.

## smithay-client-toolkit

- `src/shell/xdg/window/inner.rs`: removed the `ack_configure` call in the
  xdg_surface configure handler. The serial is already passed to
  `WindowHandler::configure`, and the handler (winit) now acks it.
- `src/lib.rs`: `#![allow(unused_parens, mismatched_lifetime_syntaxes)]`.
  Path dependencies don't get Cargo's lint cap, so new rustc lints in this
  older code would fail `-D warnings` builds.

Every sctk user must now ack configures itself. In this workspace the only
user is winit.

## winit

- `platform_impl/linux/wayland/state.rs`: passes the configure serial on to
  `WindowState::configure`.
- `platform_impl/linux/wayland/window/state.rs`:
  - With synchronized resizing, each new size waits in a short queue
    (`pending_sizes`), with the serial of the configure that asked for it.
    Configures that don't change the size join the queue while it is not
    empty; otherwise they are acked right away. So is the first configure,
    because the protocol requires the ack before any buffer is attached.
  - `resize` is split. Setting the size stays in `resize`. Decorations, window
    geometry and viewport move to `apply_surface_state(size)`, which waits
    for the buffer.
  - New `set_synchronized_resize(bool)`. It is off by default, which gives
    stock behaviour. Turning it off sends anything still waiting.
  - New `pre_present_notify_for_size(size)`. It requests a frame callback, as
    `pre_present_notify` does. If `size` is in the queue, it acks the newest
    configure for that size, sends geometry, viewport and decorations for it,
    and drops it and everything older. A size that isn't in the queue sends
    nothing.
    It also draws the client-side decorations (sctk-adwaita on GNOME) right
    away. Their subsurfaces are synchronized, so their buffers only apply with
    the parent's next commit; drawn later by the event loop, as stock winit
    does, the title bar and shadow trail the content by one frame.
  - Past 1024 queued sizes (no frames drawn, a hidden window say), the oldest
    are dropped without being sent. Acking a newer configure answers them
    anyway. An earlier version flushed the whole queue at 64, which during a
    slow drag (GNOME sends a size about every millisecond) set the newest
    size's viewport just before an older frame and stretched it.

  It matches against the queue and not only the newest size because during a
  drag the compositor keeps sending sizes while a frame is drawn. The frame
  being presented is nearly always for the size *before* the newest. An
  earlier version of this patch only accepted the newest size, so nothing was
  acked until the mouse stopped, and the stale viewport stretched every frame.

- `platform_impl/linux/wayland/window/mod.rs` forwards both methods.
- `platform/wayland.rs`: `WindowExtWayland::set_synchronized_resize` and
  `WindowExtWayland::pre_present_notify_for_size`. On an X11 window they are a
  no-op and `pre_present_notify` respectively.

## What it adds: layer surfaces on Wayland

A *layer surface* (protocol `zwlr_layer_shell_v1`) is a surface that belongs
to a monitor instead of being a window: a panel, dock, wallpaper, launcher or
overlay. It is anchored to monitor edges, lives on one of four layers
(background, bottom, top, overlay) and can reserve part of the screen (its
exclusive zone). Stock winit only makes xdg toplevels (normal windows). The
patch lets a winit window have the layer-surface role instead, so everything
else winit and purple do with a window (input, scale, frame callbacks,
synchronized resize) works unchanged.

### smithay-client-toolkit

- `src/shell/wlr_layer/dispatch.rs`: removed the `ack_configure` call in the
  layer surface's configure handler, as for xdg windows above. winit acks it.
- `src/shell/wlr_layer/mod.rs`: new `LayerSurface::ack_configure`.
- `src/shell/xdg/window/mod.rs`: new `WindowConfigure::from_size`, so winit
  can turn a layer configure (only a size) into the window configure its
  resize code expects. `WindowConfigure` is `#[non_exhaustive]`, so it can't
  be built outside sctk otherwise.

### winit

- `platform/wayland.rs`: the API.
  - `WindowAttributesExtWayland::with_layer_shell(LayerShellAttributes)`
    opens the window as a layer surface.
  - `WindowExtWayland::set_layer_shell` changes its settings later.
  - New types `LayerShellAttributes`, `Layer`, `Anchor`, `ExclusiveZone`,
    `KeyboardInteractivity`.

  Sizes, margins and exclusive zones are physical pixels, like purple's.
  The protocol wants logical pixels, so winit converts them with the
  window's scale factor and sends them again when it changes.
  `ExclusiveZone::Auto` reserves the surface's thickness when it is anchored
  along one edge, and follows its size.
- `platform_impl/linux/mod.rs`: `PlatformSpecificWindowAttributes::layer_shell`.
- `platform_impl/linux/wayland/window/shell.rs` (new): `ShellSurface`, an
  xdg window or a layer surface. It has the methods of sctk's `Window` that
  winit calls; on a layer surface those that only make sense for a toplevel
  (title, app id, min/max size, maximize, fullscreen, decorations,
  interactive move and resize, window menu) do nothing. Also `LayerState`,
  the settings kept for sending again.
- `platform_impl/linux/wayland/window/mod.rs`: `Window::new` creates a layer
  surface when the attributes ask for one, and fails if the compositor has no
  layer shell (GNOME). The settings are sent before the initial commit.
- `platform_impl/linux/wayland/window/state.rs`: the window's `window` field
  is a `ShellSurface`. Acks go through `ShellSurface::ack_configure`; window
  geometry and decorations are skipped for layer surfaces;
  `request_inner_size` on a layer surface asks the compositor (`set_size`)
  and waits for its configure.
- `platform_impl/linux/wayland/state.rs`: binds the layer shell if the
  compositor has it, and implements `LayerShellHandler`: a configure goes
  through the same code as a window's (`configure_window`), `closed` becomes
  a close request.

Not done yet: choosing the output (layer surfaces go where the compositor
puts them) and popups (menus) from a layer surface.

## How purple uses it

- `crates/purple-app/src/window/native.rs`: turns on synchronized resize when it opens
  each window, behind the `free_unix` cfg (Linux and the BSDs) set by
  `crates/purple-app/build.rs`.
- `present_notify` in the same file calls `pre_present_notify_for_size` with the
  surface's size right before `present`.
- `crates/purple-app/src/window/layer.rs`: purple's layer-surface types
  (`LayerShell`, `ShellLayer`, `Anchor`, `ExclusiveZone`, `KeyboardMode`),
  turned into winit's by `to_winit`. `WindowConfig::with_layer_shell` passes
  them to `with_layer_shell` in `native.rs`; `WindowRef::set_layer_shell`
  reaches `set_layer_shell` through `window/size.rs`.

Edge cases:

- An occluded window, or a frame with no surface texture, sends no ack. The
  compositor keeps the old size until the next frame is drawn, which happens
  on every resize because winit requests a redraw for it.
- The frame size must match winit's own rounding
  (`logical_to_physical_rounded`). purple's size of record comes from
  `inner_size`, which uses the same rounding.

## Updating

1. Copy the new crate versions from `~/.cargo/registry/src/*/` into this
   directory.
2. Apply each patch with `patch -p1` inside its crate directory.
3. Fix any rejects, then regenerate the patch files with `diff -u` against the
   pristine copy.

The patches can go once upstream winit lets the app acknowledge a resize with
its frame. Check this whenever purple moves to a new winit.

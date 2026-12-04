# Window checklist

What has to hold for windows, and how each item is checked. Most of it is
automated; the rest needs a person at the screen. Rows marked *(threads)* come
back when windows get their own threads (plan Phase 7).

## Automated

Run on every change (CI's `gpu-and-windows` job runs the window checks under
Xvfb with software Vulkan):

```bash
cargo run --example smoke
```

```bash
PURPLE_EXIT_AFTER_FRAMES=300 cargo run --example resize -- --auto
```

| Behaviour | Checked by |
|---|---|
| Resizing: the canvas matches the window every frame, including sizes set with `set_size` (no `Resized` event on Wayland) | `smoke`, `resize --auto` (also with `--on-demand`, `--fps 30`) |
| A panicking listener closes only its window | `smoke` |
| A panicking initializer makes `create_window` return an error | `smoke` |
| A window that closes itself is gone; the others keep running | `smoke` |
| A window opened from inside a listener runs | `smoke` |
| A message is delivered and its reply comes back | `smoke` |
| `Redraw::TargetFps` is throttled; `Redraw::OnDemand` draws only when asked | `smoke` |
| The app exits when the last window closes / on `exit()` | every example (they exit by themselves under `PURPLE_EXIT_AFTER_FRAMES`) |
| Input: press + release in one frame, repeats, focus loss releases keys, physical vs. layout keys | unit tests (`src/window/input.rs`) |
| Frame pacing decisions | unit tests (`src/window/pacing.rs`) |
| Event lists, vars, `Shared` | unit tests |
| `#[purple::window]` rewrite rules; macro-written code fits the real API | `purple-macros` tests, `crates/purple-app/tests/window_state.rs` |
| `#[derive(ShaderParams)]` layout matches WGSL | `tests/shader_params.rs`, `tests/effects.rs` (on the GPU) |

## By hand

Native, on Wayland and on X11 where possible.

| | Behaviour | How | Expected |
|---|---|---|---|
| [ ] | Live resize by dragging | `cargo run --example resize`, drag a corner around quickly | no squished or stretched frames, no lag behind the mouse, the on-screen text keeps reading "mismatched frames 0" |
| [ ] | Keyboard layouts | `cargo run --example windows` with an AZERTY (or other) layout; N and Space work by meaning, WASD-style checks by position | `char('z')` follows the layout, `key(Key::KeyW)` the position |
| [ ] | Dead keys and text | type `´` then `e` in a window that listens to `text` | `é` arrives once |
| [ ] | Alt-tab while holding a key | hold a key in a window, alt-tab away, release, come back | the key isn't stuck down |
| [ ] | Minimised / hidden window | minimise a continuous window (e.g. `effects`), watch CPU use | CPU drops to near idle while hidden |
| [ ] | Vsync off | `cargo run --example resize -- --no-vsync` | frame rate above the display's refresh rate; still idle when minimised |
| [ ] | Close button | click a window's close button in `windows` | that window closes; the app ends with the last one |
| [ ] | Mouse buttons, scroll | click, drag and scroll in `windows` / `application` | listeners and polling both see them |
| [ ] *(threads)* | Windows on monitors with different refresh rates | move two continuous windows to a 60 Hz and a 144 Hz monitor | each runs at its own monitor's rate |
| [ ] *(threads)* | Live resize doesn't stall other windows | resize one window while others animate | the others keep animating smoothly |

## Web (by hand)

Build and serve the web example (`examples/web`), then open it in a browser.

| | Behaviour | How | Expected |
|---|---|---|---|
| [ ] | WebGPU | open the page in a browser with WebGPU | both canvases animate; console says "using WebGPU" |
| [ ] | WebGL2 fallback | add `?webgl` to the URL | the main canvas animates; the console says the second canvas stays empty (WebGL2 shows one) |
| [ ] | Errors and panics | break something on purpose (e.g. a bad shader) | the error appears in the browser console |
| [ ] | Resize | resize the browser window if the canvas follows it | no stretched frames |

# Purple

A 2D graphics and windowing library for Rust, built on
[wgpu](https://wgpu.rs), [vello_gpu](https://github.com/linebender/vello) and
[winit](https://github.com/rust-windowing/winit). It runs natively and in the
browser.

> **Status:** early and experimental. The API will change.

## Features

- **Canvases.** Draw shapes, text, textures and other canvases into
  GPU-backed canvases that keep their contents until cleared.
- **Shapes.** Rectangles, rounded rectangles, circles and circle segments,
  ellipses and ellipse segments, lines, and quadratic and cubic Béziers, with
  fills, strokes, gradients, clipping and opacity layers.
- **Text.** Shaping and line breaking by [parley](https://github.com/linebender/parley):
  wrapping, alignment, weight, italics, underline and strikethrough. A default
  font (Inter) is bundled so text looks the same everywhere.
- **CPU pixels.** Fill a `PixelBuffer` and upload only the changed region.
  Other CPU renderers (tiny-skia, vello_cpu, …) plug in through the `AsPixels`
  trait.
- **Shaders.** Write post-processing effects as a single WGSL or
  [WESL](https://wesl-lang.dev) function, or record raw wgpu passes into any
  canvas.
- **Windows.** Any number of windows with no "main" one, all driven from the
  main thread.
- **Web.** Uses WebGPU when available and falls back to WebGL2.
- **Headless.** Everything except windows works without winit, including
  rendering to an image.
- **Physical pixels.** Sizes and coordinates are in physical pixels throughout.

## Installation

Purple isn't on crates.io yet. Add it from Git:

```toml
[dependencies]
purple = { git = "https://github.com/VexVictrix/purple", branch = "develop" }
```

## Quick start

```rust
use purple::prelude::*;

fn main() {
    Purple::run(|app| {
        app.create_window(
            WindowConfig::new().with_title("Hello purple").with_size(800, 600),
            |w| {
                // Window variables: values the window owns, shared by its listeners.
                let clicks = w.var(0u32);

                w.on.mouse_down += move |ctx, _button| ctx[clicks] += 1;

                w.on.frame += move |ctx| {
                    let size = ctx.size().to_f64();
                    let label = format!("Hello, purple ({} clicks)", ctx[clicks]);
                    ctx.canvas.clear(Color::rgb(24, 16, 36));
                    ctx.canvas.fill(
                        &circle(size.width / 2.0, size.height / 2.0, 80.0),
                        Color::rgb(200, 120, 255),
                        Affine::IDENTITY,
                    );
                    ctx.canvas.text(
                        &label,
                        &TextStyle::new(32.0, Color::WHITE).bold(),
                        Affine::IDENTITY.translate(24, 24),
                    );
                };
            },
        )
        .expect("could not open the window");
    })
    .unwrap();
}
```

Or, with the macros (the `macros` feature, on by default), the whole app is one
function whose listeners share plain `let mut` locals:

```rust
use purple::prelude::*;

fn window_conf() -> WindowConfig {
    WindowConfig::new().with_title("Hello purple").with_size(800, 600)
}

#[purple::application(window_conf)]
fn hello(w: &mut WindowSetup) {
    let mut clicks = 0;
    w.on.mouse_down += |ctx, _button| clicks += 1;
    w.on.frame += |ctx| {
        ctx.canvas.clear(Color::rgb(24, 16, 36));
        ctx.canvas.text(
            &format!("Hello, purple ({clicks} clicks)"),
            &TextStyle::new(32.0, Color::WHITE).bold(),
            Affine::IDENTITY.translate(24, 24),
        );
    };
}
```

`create_window` opens the window right away, runs the initializer (`|w| …`) to
set it up, and returns its `WindowId`, or the error if it couldn't be opened.

- **Events:** `w.on.<event> += |ctx, …| …` adds a listener for good;
  `w.on.<event>.add(…)` returns a `Subscription` that removes it when dropped, and a
  listener can remove itself by returning `Listen::Stop`. Input can also be polled
  any time through `ctx.input`.
- **Window variables:** `w.var(value)` returns a `Copy` handle; read and write it
  with `ctx[var]`. `ctx.canvas`, `ctx.input` and `ctx.vars` are fields, so they can
  be used together (`for p in &ctx.vars[points] { ctx.canvas.fill(…) }`).
- **Changing windows:** `ctx.window().set_title("Paused").set_size(640, 480);` or
  `app.window(id)` for any window.
- **`#[purple::window]`** (the `macros` feature, on by default): put it on an
  initializer function and its listeners can share plain `let mut` locals, which
  the macro turns into window variables:
  ```rust
  #[purple::window]
  fn game(w: &mut WindowSetup) {
      let mut clicks = 0;
      w.on.mouse_down += |ctx, _| clicks += 1;
      w.on.frame += |ctx| println!("{clicks} clicks");
  }
  ```
- **`#[purple::main]`** turns `fn main(app: &AppContext) -> purple::Result<()>` into
  the app's entry point on native and the web: errors are printed (exit code 1) or
  logged to the browser console, and logging is set up. **`#[purple::application]`**
  does that plus `#[purple::window]` for a single window. Its argument is a function
  returning the `WindowConfig` (`#[purple::application(window_conf)]`, like
  macroquad), a title string, or nothing for the defaults.
- **`#[derive(ShaderParams)]`** lays a struct out by WGSL's uniform rules for effect
  parameters: `canvas.apply_effect(&effect, &Ripple { time, strength, center })`, and
  `Ripple::wgsl()` gives the matching WGSL `struct` declaration for the shader.
- **Between windows:** `Shared<T>` for data several windows read and write
  (`score.with(|s| *s += 1)`), and typed messages for notifications:
  `app.window(id).send(Pulse)`, received with `*w.on.message::<Pulse>() += |ctx, pulse| …`.

Without a window:

```rust
use purple::prelude::*;

let gpu = Gpu::new_blocking()?;
let mut canvas = gpu.create_canvas(256, 256)?;
canvas.clear(Color::WHITE);
canvas.fill(&rect(64.0, 64.0, 128.0, 128.0), Color::RED, Affine::IDENTITY);
let pixels = pollster::block_on(canvas.read_pixels())?;
```

## Examples

| Example | Shows | Run |
|---|---|---|
| `application` | The shortest app: `#[purple::application]` and shared `let mut` locals | `cargo run --example application` |
| `windows` | Several windows sharing data and sending messages | `cargo run --example windows` |
| `resize` | Resize test bed, written with `#[purple::window]` | `cargo run --example resize -- --auto` |
| `smoke` | Automated window checks: PASS/FAIL per behaviour, exit code 1 on failure | `cargo run --example smoke` |
| `effects` | A WESL ripple effect and a WGSL greyscale effect | `cargo run --example effects --features wesl` |
| `headless` | Drawing without a window and saving a PNG | `cargo run --example headless --features image -- out.png` |
| `examples/web` | Purple in the browser, WebGPU or WebGL2 | see [Running on the web](#running-on-the-web) |

## Testing

- `cargo test` runs the unit tests, the macro tests and the GPU tests (these need
  a GPU adapter).
- `cargo run --example smoke` checks window behaviour in real windows: resizing,
  panics, closing, messages, frame pacing.
- [docs/manual-checklist.md](docs/manual-checklist.md) lists what is checked how,
  and what still needs a person at the screen (keyboard layouts, minimising, the web).

## Cargo features

| Feature | Default | Description |
|---|---|---|
| `window` | yes | Windows through winit (`Purple::run`). Without it, purple is headless. |
| `threads` | yes | Currently ignored: windows run on the main thread while the window module is being rewritten. |
| `macros` | yes | Procedural macros: `#[purple::application]`, `#[purple::main]`, `#[purple::window]`, `#[derive(ShaderParams)]`. |
| `default-font` | yes | Bundle the Inter font (about 300 KB) as the default font. |
| `wesl` | no | Purple's effect API as a WESL package, plus `shader::wesl_compiler`. |
| `image` | no | Decode PNG, JPEG and other formats into a `PixelBuffer`. |

## Platform support

| Platform | Backend | Notes |
|---|---|---|
| Linux | Vulkan, OpenGL | Tested |
| Windows | DX12, Vulkan | Untested |
| macOS | Metal | Untested |
| Web | WebGPU, WebGL2 | WebGL2 can show only one window (canvas) |

## Running on the web

Build the web example with [wasm-pack](https://rustwasm.github.io/wasm-pack/)
and serve its folder:

```bash
wasm-pack build examples/web --target web
python3 -m http.server 8000 --directory examples/web
```

Then open <http://localhost:8000>, or <http://localhost:8000/?webgl> to force
the WebGL2 fallback.

In your own page, give a window a `<canvas>` to use with
`WindowConfig::with_canvas_id("my-canvas")`. Without one, purple adds a canvas
to the page.

## Testing

The tests render on the GPU and read the pixels back, so they need a GPU
adapter. A software one such as llvmpipe works.

```bash
cargo test --all-features
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE.txt](LICENSE-APACHE.txt))
- MIT License ([LICENSE-MIT.txt](LICENSE-MIT.txt))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

The bundled Inter font (`assets/fonts/Inter-Regular.ttf`, used by the
`default-font` feature) is licensed separately under the SIL Open Font License
1.1; see [assets/fonts/Inter-LICENSE.txt](assets/fonts/Inter-LICENSE.txt).

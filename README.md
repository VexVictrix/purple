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
            |ctx: &mut WindowContext| {
                let size = ctx.size().to_f64();
                let canvas = ctx.canvas();
                canvas.clear(Color::rgb(24, 16, 36));
                canvas.fill(
                    &circle(size.width / 2.0, size.height / 2.0, 80.0),
                    Color::rgb(200, 120, 255),
                    Affine::IDENTITY,
                );
                canvas.text(
                    "Hello, purple",
                    &TextStyle::new(32.0, Color::WHITE).bold(),
                    Affine::IDENTITY.translate(24, 24),
                );
            },
        )
        .expect("could not open the window");
    })
    .unwrap();
}
```

`create_window` opens the window right away and returns its `WindowId`, or the
error if it couldn't be opened. Use the id to change or close the window later:
`app.window(id).set_title("Paused").set_size(640, 480);`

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
| `windows` | Two windows: animated shapes and text, and CPU-drawn pixels | `cargo run --example windows` |
| `effects` | A WESL ripple effect and a WGSL greyscale effect | `cargo run --example effects --features wesl` |
| `headless` | Drawing without a window and saving a PNG | `cargo run --example headless --features image -- out.png` |
| `examples/web` | Purple in the browser, WebGPU or WebGL2 | see [Running on the web](#running-on-the-web) |

## Cargo features

| Feature | Default | Description |
|---|---|---|
| `window` | yes | Windows through winit (`Purple::run`). Without it, purple is headless. |
| `threads` | yes | Currently ignored: windows run on the main thread while the window module is being rewritten. |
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

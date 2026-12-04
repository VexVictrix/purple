# Purple

A 2D graphics and windowing library for Rust, built on
[wgpu](https://wgpu.rs), [vello_gpu](https://github.com/linebender/vello) and
[winit](https://github.com/rust-windowing/winit). It runs natively and in the
browser.

> **Status:** early and experimental. The API will change.

## Features

- **Scenes.** What you draw is a scene: a tree of groups, paths, text and
  images. Change it two ways, mixed freely in one tree:
  - **retained** nodes that stay put and change one at a time, through `Copy`
    handles (`scene[button].paint = BLUE.into()`), for UIs;
  - **immediate** layers that are rebuilt from your state whenever you draw
    them, with `cached` and `keyed` memos so unchanged parts are reused, for games.
- **Damage tracking.** A canvas redraws only what changed since it last
  rendered a scene, and keeps every other pixel. A frame where nothing changed
  costs nothing.
- **Shapes.** Rectangles, rounded rectangles, circles and segments, ellipses,
  lines, Béziers and any kurbo path, with fills, strokes, gradients, clips,
  opacity and blend modes.
- **Text.** Shaping and line breaking by [parley](https://github.com/linebender/parley):
  wrapping, alignment, weight, italics, underline and strikethrough. A default
  font (Inter) is bundled so text looks the same everywhere.
- **Effects.** Write an effect as a single WGSL or [WESL](https://wesl-lang.dev)
  function and run it on a whole canvas or on one group of a scene (blur a
  panel, grey out a paused game). Group effects are kept between renders while
  nothing in the group changes.
- **CPU pixels.** Fill a `PixelBuffer` and upload only the changed region.
  Other CPU renderers (tiny-skia, vello_cpu, …) plug in through the `AsPixels`
  trait.
- **Windows.** Any number of windows with no "main" one, each on its own thread
  (natively). Each window's listeners share a plain struct, its **state**.
- **Web.** Uses WebGPU when available and falls back to WebGL2.
- **Headless.** `purple-gfx` is everything but windows, without winit:
  render to a texture or an image, of any size (`Canvas::export` renders in tiles).
- **Physical pixels.** Sizes and coordinates are in physical pixels throughout.

## Crates

| Crate | What |
|---|---|
| `purple-app` | Windows (winit), plus everything from `purple-gfx`. Apps depend on this one. |
| `purple-gfx` | Scenes, canvases, text, effects, textures. No windowing. |
| `purple-macros` | `#[purple_app::main]`, `#[purple_app::application]`, `#[derive(ShaderParams)]` (re-exported). |

## Installation

Purple isn't on crates.io yet. Add it from Git:

```toml
[dependencies]
purple = { git = "https://github.com/VexVictrix/purple", branch = "develop", package = "purple-app" }
```

(`package = "purple-app"` lets you write `purple::…`; the macros find the crate
under whatever name it has.)

## Quick start

```rust
use purple::prelude::*;

fn window_conf() -> WindowConfig {
    WindowConfig::new().with_title("Hello purple").with_size(800, 600)
}

/// What the window's listeners share.
struct Hello {
    clicks: u32,
    label: NodeId<Text>,
    style: TextStyle,
}

// The whole app: one window. Its initializer adds listeners and returns
// the window's state; every listener gets it first, as `s`.
#[purple::application(window_conf)]
fn hello(w: &mut WindowSetup<Hello>) -> Hello {
    let style = TextStyle::new(32.0, Color::WHITE);
    let label = w.scene.add(
        w.scene.root(),
        Text::new(w.gpu().fonts(), "0 clicks", &style).with_transform(Affine::IDENTITY.translate(24, 24)),
    );
    w.canvas.set_background(Color::rgb(24, 16, 36));
    w.on.mouse_down += |s, ctx, _button| {
        s.clicks += 1;
        let text = format!("{} clicks", s.clicks);
        ctx.scene[s.label].layout = TextLayout::new(ctx.gpu().fonts(), &text, &s.style);
    };
    Hello { clicks: 0, label, style }
}
```

After the `frame` listeners run, a window renders its scene (`ctx.scene`) into
its canvas, redrawing only what changed, and shows it.

### Windows

- **Initializers** set a window up: `app.create_window(config, init)` opens it
  right away, runs `init`, and returns its `WindowId` (or the error). `init`
  returns the window's state, an `S`. Name `S` in the signature, as a function
  (`fn game(w: &mut WindowSetup<Game>) -> Game`) or a closure
  (`|w: &mut WindowSetup<Game>| …`). A window without state needs no annotation:
  `|w| { … }` is a `WindowSetup` with state `()`.
- **Events:** `w.on.<event> += |s, ctx, …| …` adds a listener for good;
  `w.on.<event>.add(…)` returns a `Subscription` that removes it when dropped, and
  a listener can remove itself by returning `Listen::Stop`. Listeners get the
  state (`s: &mut S`) and the context (`ctx`) separately, so both can be borrowed
  at once. Input can also be polled any time through `ctx.input`.
- **The context:** `ctx.scene`, `ctx.canvas`, `ctx.input` and `ctx.on` are fields;
  `ctx.window().set_title("Paused").set_size(640, 480)` changes the window, and
  `ctx.app()` reaches the app (`app.window(id)` for any window, `app.exit()`).
- **Pacing:** `Redraw::Continuous` (games), `Redraw::OnDemand` (draw only after
  input or `ctx.request_redraw()`, for UIs) or `Redraw::TargetFps(n)`.
- **Between windows:** `Shared<T>` for data several windows read and write
  (`score.with(|s| *s += 1)`), and typed messages for notifications:
  `app.window(id).send(Pulse)`, received with `*w.on.message::<Pulse>() += |s, ctx, pulse| …`.

### Drawing

Retained nodes, changed through handles:

```rust
let button = scene.add(scene.root(), Path::fill(&rounded_rect(0.0, 0.0, 120.0, 40.0, 8.0), GREY));
scene[button].paint = BLUE.into(); // this button's area is redrawn
scene.remove(button);
```

An immediate layer, rebuilt from the game's state:

```rust
let world = scene.immediate(scene.root());
// …every frame:
let mut g = scene.draw(world);                        // replaces the layer's contents
g.cached(&(width, height), draw_stars);               // a fn pointer: drawn once per size
for comet in &comets {
    g.keyed(comet.id, |g| g.fill(&circle(comet.x, comet.y, comet.r), ROCK));
}
```

Effects on a group: `Group::new().with_effect(&blur, &params)`, with
`Effect::with_reach(Reach::Local(px))` for effects that read around each pixel.

Without a window:

```rust
use purple_gfx::prelude::*;

let gpu = Gpu::new_blocking()?;
let mut canvas = gpu.create_canvas(256, 256)?;
let mut scene = Scene::new();
scene.add(scene.root(), Path::fill(&rect(64.0, 64.0, 128.0, 128.0), Color::RED));
canvas.set_background(Color::WHITE);
canvas.render(&scene)?;
let pixels = pollster::block_on(canvas.read_pixels())?;
// Or any size, rendered tile by tile:
let poster = pollster::block_on(canvas.export(&scene, 20_000, 12_000))?;
```

## Examples

| Example | Shows | Run |
|---|---|---|
| `application` | The shortest app: `#[purple_app::application]` and window state | `cargo run -p purple-app --example application` |
| `game` | A game drawn with an immediate layer: `cached`/`keyed` memos, a pause effect, a retained HUD | `cargo run -p purple-app --example game` |
| `ui` | A UI of retained nodes under `Redraw::OnDemand`: hover and clicks redraw only what changed | `cargo run -p purple-app --example ui` |
| `windows` | Several windows sharing data and sending messages | `cargo run -p purple-app --example windows` |
| `effects` | A WESL ripple on the canvas and a WGSL greyscale on a group | `cargo run -p purple-app --example effects --features wesl` |
| `resize` | Resize test bed | `cargo run -p purple-app --example resize -- --auto` |
| `smoke` | Automated window checks: PASS/FAIL per behaviour, exit code 1 on failure | `cargo run -p purple-app --example smoke` |
| `headless` | Drawing without a window and saving a PNG | `cargo run -p purple-gfx --example headless --features image -- out.png` |
| `purple-app/examples/web` | Purple in the browser, WebGPU or WebGL2 | see [Running on the web](#running-on-the-web) |

## Cargo features

`purple-app`:

| Feature | Default | Description |
|---|---|---|
| `threads` | yes | Each window runs on its own thread (native only). Window initializers must then be `Send`; their state needn't be. |
| `macros` | yes | `#[purple_app::main]`, `#[purple_app::application]`, `#[derive(ShaderParams)]`. |
| `default-font` | yes | Bundle the Inter font (about 300 KB) as the default font. |
| `wesl` | no | Purple's effect API as a WESL package, plus `shader::wesl_compiler`. |
| `image` | no | Decode PNG, JPEG and other formats into a `PixelBuffer`. |

`purple-gfx` has `macros`, `default-font`, `wesl` and `image`.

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
wasm-pack build purple-app/examples/web --target web
python3 -m http.server 8000 --directory purple-app/examples/web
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
cargo test --workspace --exclude purple-web-example --all-features
cargo run -p purple-app --example smoke
```

`smoke` checks window behaviour in real windows: resizing, panics, closing,
messages and frame pacing.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE.txt](LICENSE-APACHE.txt))
- MIT License ([LICENSE-MIT.txt](LICENSE-MIT.txt))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

The bundled Inter font (`purple-gfx/assets/fonts/Inter-Regular.ttf`, used by the
`default-font` feature) is licensed separately under the SIL Open Font License
1.1; see [purple-gfx/assets/fonts/Inter-LICENSE.txt](purple-gfx/assets/fonts/Inter-LICENSE.txt).

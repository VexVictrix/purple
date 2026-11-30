# Procedural macros: design

Status: all four **implemented** (M1–M4). Builds on the window API in
[window-api-design.md](window-api-design.md). Order of work:
`#[purple::window]`, then `#[purple::application]` with `#[purple::main]`, then
`#[derive(ShaderParams)]`.

## Principles

- **Macros are shorthand for the explicit API.** Everything they generate is
  ordinary purple code you could write by hand, and the explicit forms (`w.var`,
  `ctx[var]`, `Purple::run`, `create_window`) stay available.
- **Inputs are valid Rust.** Attribute macros on ordinary functions, so rustfmt
  formats the code and rust-analyzer completes it. No custom syntax inside
  `name! { … }` blocks for the core macros.
- **No type is ever written by the macro** unless the user wrote it: generated
  code leaves types to inference.
- **Clear errors** for what a macro can't handle, pointing at the user's code.

## Crate layout

- `purple-macros`: a `proc-macro = true` crate in the workspace (`syn` with the
  `full` and `visit-mut` features, `quote`, `proc-macro2`).
- `purple` re-exports it behind a default `macros` feature: `purple::window`,
  `purple::application`, `purple::main`, `purple::ShaderParams`.
- Generated code refers to purple through `::purple::…` paths.

## `#[purple::window]`: shared `let mut` locals

```rust
#[purple::window]
fn game(w: &mut WindowSetup) {
    let mut pos = Point::ZERO;
    let mut hits = 0;
    let mut trail = Vec::new();
    let ball = w.gpu().create_texture(64, 64).unwrap(); // not `mut`: moved as usual

    w.on.mouse_down += |ctx, _| {
        hits += 1u32;
        trail.push(pos);
        if hits > 10 {
            ctx.app().exit();
        }
    };
    w.on.frame += |ctx| {
        for p in &trail {
            ctx.canvas.fill(&circle(p.x, p.y, 3.0), Color::WHITE, AFFINE);
        }
        ctx.canvas.draw_texture(&ball, Affine::IDENTITY.translate(pos.x, pos.y));
    };
}
```

### What becomes window state
- Only **top-level `let mut` bindings of a single name** in the function body,
  and only if a **listener closure** uses them. Other locals are untouched:
  non-`mut` ones are captured by the closures as usual (moved in).
- A **listener closure** is a closure written directly as:
  - the right side of `+=` whose left side is `w.on.<event>`, `ctx.on.<event>` or
    `*w.on.message::<T>()` (with `w` being the function's first parameter); or
  - the argument of `.add(…)` on one of those.

  A closure passed anywhere else (e.g. to a helper function) isn't recognised;
  if it uses a state local, the macro reports an error saying so.
- Explicit `w.var(…)` / `ctx[var]` can be mixed in freely.

### Expansion
Each shared `let mut` becomes its own window var, and each use goes through it:

```text
let mut hits = 0;                     let hits = w.var(0);
let mut pos: Point = Point::ZERO;     let pos = w.var::<Point>(Point::ZERO);
hits += 10;                    =>     w.vars[hits] += 10;
w.on.frame += |ctx| hits += 1;        w.on.frame += move |ctx| ctx.vars[hits] += 1;
```

- The local's name becomes the `Var` handle; types are inferred as usual (an
  annotation becomes `w.var::<Type>(…)`).
- In the initializer, uses become `w.vars[name]` (`w` = the function's first
  parameter); in listeners, `ctx.vars[name]` (`ctx` = the listener's first
  parameter, whatever it is named). Every listener becomes `move` (listeners must be `'static`, so a borrowing one could
  never compile).
- **Per-use access**, not one destructure per listener: destructuring would keep
  `ctx.vars` borrowed for the whole body. Per use, `ctx.canvas`, `ctx.input` and the
  app (`ctx.app()`, `ctx.window()`, which take `&self`) stay usable alongside state.
  Cost: one var check (~2–5 ns) per use; for hot loops, borrow once by hand.
- (An earlier draft packed all state into one hidden generic struct. With per-use
  access that buys nothing, so each local is its own var.)

### Rules the macro must get right
- **Shadowing:** a `let pos` (or a closure/match parameter named `pos`) inside a
  listener hides the state local from that point in that scope.
- **Nested closures** inside a listener that use state: rewritten the same way,
  borrowing through the listener's `ctx`. A nested closure that outlives the
  call (e.g. registered as another listener via `ctx.on…`) is itself a listener
  and uses its own `ctx` parameter.
- **Macros inside listener bodies:** arguments of macros that parse as
  comma-separated expressions are rewritten. In the standard formatting macros
  (`println!`, `format!`, `write!`, `panic!`, `assert!`, log macros, …), implicit
  captures like `"{hits}"` or `"{:width$}"` become explicit named arguments
  (`hits = ctx.vars[hits]`). Other macros purple can't look into: using state there
  is an error suggesting a local copy.
- **References that escape:** `let r = &mut hits;` inside a listener is fine
  (borrows `ctx.vars` for `r`'s lifetime), same rules as normal Rust.
- `let mut` with patterns (`let (mut a, mut b) = …`) or without an initializer
  isn't turned into state; it behaves like normal Rust (so sharing it between
  listeners is a normal borrow error).

## `#[purple::main]`

```rust
#[purple::main]
fn main(app: &mut AppContext) -> purple::Result<()> {
    app.create_window(config, game)?;
    Ok(())
}
```
- Native: expands to a real `fn main()` that runs `Purple::run`, returns the
  error from the body (or from startup) as a failure exit code with the message.
- Web: a panic hook that logs to the console. A function named `main` (a binary,
  e.g. built with trunk) needs nothing else; under any other name (e.g. `start` in a
  library built with wasm-pack) it gets `#[wasm_bindgen(start)]`, through purple's
  re-export, so the app needn't depend on `wasm-bindgen` itself.
- Expands to an inner function with the user's signature, called by
  `purple::__private::run` (hidden; returns `()` or `Result<(), impl Display>`).
- Sets up logging (warnings and errors; `RUST_LOG` overrides it on native) so
  purple's `crosslog` messages are visible by default.
- Arguments: `gpu = expr` for `GpuOptions` (e.g. `force_webgl`).
- The body may return `()` or a `Result`.

## `#[purple::application]`: one window, directly

```rust
fn window_conf() -> WindowConfig {
    WindowConfig::new().with_title("Game").with_size(800, 600)
}

#[purple::application(window_conf)]
fn game(w: &mut WindowSetup) {
    let mut hits = 0;
    w.on.mouse_down += |ctx, _| hits += 1;
    w.on.frame += |ctx| { /* … */ };
}
```
- `#[purple::main]` + `#[purple::window]`: `game` gets the window rewrite and
  stays an ordinary initializer (reusable elsewhere), and a `fn main()` is
  generated that opens one window with it.
- The argument says how the window is configured, like macroquad's
  `#[macroquad::main(window_conf)]`: a **function returning a `WindowConfig`**
  (any path), a **title string** (`#[purple::application("Game")]`), or **nothing**
  for the defaults. (An earlier version took `title = …, size = …` arguments; a
  plain function is ordinary Rust, so the editor helps with it.)
- GPU options aren't part of `WindowConfig`: apps that need them write the `main`
  with `#[purple::main(gpu = …)]`.
- Nothing is lost: more windows via `w.app().create_window(…)`; the app still
  exits when the last window closes. Apps that start from several equal windows
  or shared setup use `#[purple::main]` instead.

## `#[derive(ShaderParams)]`

```rust
#[derive(ShaderParams)]
struct Ripple { time: f32, strength: f32, center: Vec2 }

let effect = Effect::new(gpu, &format!("{}{SOURCE}", Ripple::wgsl()))?;
ctx.canvas.apply_effect(&effect, &Ripple { time, strength: 1.0, center })?;
```
- Implements `purple::shader::ShaderField` and `ShaderParams` for the struct.
  `to_bytes()` lays it out by WGSL's **uniform** rules; `wgsl()` returns the matching
  WGSL `struct` declarations, nested structs first, each declared once. (A function,
  not the `const WGSL: &str` first planned: consts can't concatenate the nested
  declarations.)
- Offsets are computed by the compiler from each field's `ShaderField::ALIGN` /
  `SIZE` consts, not by the macro.
- Nested structs: in a uniform a struct member must be 16-aligned and take a multiple
  of 16 bytes, and WGSL doesn't pad for you, it rejects the shader. So the generated
  WGSL puts `@align(16)` / `@size(N)` on such members, and purple lays the bytes out
  the same way.
- Field types: `f32`, `i32`, `u32`, `bool` (as `u32`), `[f32/i32/u32; 2..=4]` (as
  `vec2f`…`vec4u`), `Vec2` and `Point` (`vec2f`), `Color` (`vec4f`, components 0–1 as
  stored), and other derived structs. An unsupported field type is an error at that
  field.
- `apply_effect` / `draw_effect` take `&impl EffectParams`: a derived struct, raw
  bytes (`&[u8]`, `&Vec<u8>`, `&[u8; N]`), or `&[]` for none.
- Checked on the GPU: a shader built from the generated declaration reads every field
  back as a pixel (`tests/effects.rs`).
- Not yet: WGSL arrays (uniform arrays need a 16-byte element stride; a
  `#[shader_params(...)]` option could add them), and storage-buffer layout.

## Open
1. Whether `#[purple::window]` should also work on a closure passed to
   `create_window` (`create_window(config, #[purple::window] |w| …)`): attributes
   on closure expressions aren't stable Rust yet, so functions only for now.
2. `syn` 3 is out; the macros use `syn` 2 for now.

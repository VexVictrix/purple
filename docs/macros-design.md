# Procedural macros: design

Purple re-exports four macros from `purple-macros` through its default
`macros` feature. The current state API is described in
[Typed application state and inferred window state](state-plan.md).

## Principles

- **Macros are shorthand for the explicit API.** Everything they generate is
  ordinary purple code, and `Purple::run` and `create_window` remain available
  for handwritten initializers.
- **Inputs are valid Rust.** Attribute macros on ordinary functions, so rustfmt
  formats the code and rust-analyzer completes it. No custom syntax inside
  `name! { … }` blocks for the core macros.
- **Field types are inferred.** A marked binding can use a Rust type
  annotation to guide inference.
- **Clear errors** for what a macro can't handle, pointing at the user's code.

## Crate layout

- `purple-macros`: a `proc-macro = true` crate in the workspace (`syn` with the
  `full`, `visit`, and `visit-mut` features, `quote`, `proc-macro2`).
- `purple` re-exports it behind a default `macros` feature: `purple::window`,
  `purple::application`, `purple::main`, `purple::ShaderParams`.
- Generated code resolves the dependency name, including renamed dependencies.

## `#[purple::window]`

```rust
#[purple::window]
fn counter(w: &mut WindowSetup) {
    #[state]
    let mut hits = 0u32;
    #[state]
    let style = TextStyle::new(20.0, Color::WHITE);

    w.on.mouse_down += |ctx, _| {
        hits += 1;
        ctx.set_title(&format!("{hits} clicks"));
    };
    w.on.frame += |ctx| {
        // Read either state binding here, too.
    };
}
```

Open the function with `app.create_window_inferred(config, counter)`. The
first argument in each listener is its context, followed by the event
arguments. The macro recognizes closures written directly on the right of
`+=` and in `.add(…)` for `w.on.<event>`, `ctx.on.<event>`, and typed message
events such as `*w.on.message::<T>()`. Registered nested listeners receive
their own state access.

- Mark a top-level `let name = value;` or `let mut name: Type = value;` with
  `#[state]`. Initializers run once in source order each time the window opens.
  The name keeps its usual binding and shadowing rules. Unmarked locals can
  be moved into a listener with `move`.
- Fields can have types inferred from the initializer, including closure types.
  Immutable bindings allow shared access. Mutable bindings allow assignment
  and mutable borrows within a callback.
- Expression arguments in macros such as `assert_eq!` and `vec!` can refer to
  state. Standard formatting macros also support captures such as `"{hits}"`.
  For macros with custom input syntax, bind the needed value to an ordinary
  local before calling the macro.
- For an app that owns an `A`, declare `w: &mut WindowSetup<(), A>` and read it
  through `w.app().state()` or `ctx.app().state()`.

The generated initializer puts the values into a private struct with one
inferred type parameter per field. Each listener's state access compiles to a
field access on that struct. Purple pairs it with its typed listeners before
passing the initialized window to the same dispatch code used for handwritten
state.

## `#[purple::main]`

```rust
#[purple::main]
fn main(app: &AppContext) -> purple::Result<()> {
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
fn game(w: &mut WindowSetup<u32>) -> u32 {
    w.on.mouse_down += |hits, _ctx, _button| *hits += 1;
    0
}
```
- `game` stays an ordinary initializer, reusable elsewhere. The generated
  `fn main()` opens one window with it.
- The argument says how the window is configured, like macroquad's
  `#[macroquad::main(window_conf)]`: a **function returning a `WindowConfig`**
  (any path), a **title string** (`#[purple::application("Game")]`), or **nothing**
  for the defaults. (An earlier version took `title = …, size = …` arguments; a
  plain function is ordinary Rust, so the editor helps with it.)
- GPU options aren't part of `WindowConfig`: apps that need them write the `main`
  with `#[purple::main(gpu = …)]`.
- An initializer can open more windows through `w.app()`. The app exits when
  the last window closes. To start from multiple windows, use `#[purple::main]`
  or `Purple::run_with_state`.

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

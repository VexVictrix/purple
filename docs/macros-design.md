# Procedural macros: design

Status: **agreed direction, not implemented yet.** Builds on the window API in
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
1. One hidden generic struct holds all state locals, one type parameter per
   field, so every type is inferred (an annotation like `let mut hits: u32 = 0`
   becomes that field's concrete type):
   ```rust
   struct __WindowState<A, B, C> { pos: A, hits: B, trail: C }
   ```
2. Right before the **first listener that uses state**, the locals move into one
   window var:
   ```rust
   let __state = w.var(__WindowState { pos, hits, trail });
   ```
   Before that point they are ordinary locals (the initializer can still adjust
   them). After it, uses in the initializer body become `w.vars[__state].pos`.
3. Inside listeners, closures become `move`, and **each use** of a state local
   becomes a field access through the window's vars:
   `hits` → `ctx.vars[__state].hits`, where `ctx` is the closure's first parameter
   (whatever it is named).

**Why per use, not one destructure per listener:** destructuring at the top of a
listener would keep `ctx.vars` borrowed for the whole body, so `ctx.app()` or
`ctx.window()` (which borrow all of `ctx`) couldn't be called in it. Per-use access
borrows only for the expression, and `ctx.vars` vs `ctx.canvas` / `ctx.input` are
separate fields, so drawing while reading state still works.
Cost: one var check (~2–5 ns) per use. For hot loops, borrow once by hand
(`let trail = &mut ctx.vars[…]`) or keep that data in an explicit var.

### Rules the macro must get right
- **Shadowing:** a `let pos` (or a closure/match parameter named `pos`) inside a
  listener hides the state local from that point in that scope.
- **Nested closures** inside a listener that use state: rewritten the same way,
  borrowing through the listener's `ctx`. A nested closure that outlives the
  call (e.g. registered as another listener via `ctx.on…`) is itself a listener
  and uses its own `ctx` parameter.
- **Macros inside listener bodies** (`println!("{hits}")`, `format!`): their
  arguments are parsed and rewritten where they are expressions; implicit format
  captures (`"{hits}"`) need rewriting the format string or an error suggesting
  `"{}", hits`. To decide during implementation.
- **References that escape:** `let r = &mut hits;` inside a listener is fine
  (borrows `ctx.vars` for `r`'s lifetime), same rules as normal Rust.
- `let mut` with patterns (`let mut (a, b) = …`) or without an initializer:
  not supported; clear error.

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
- Web: adds `#[wasm_bindgen(start)]` and a panic hook that logs to the console.
- Sets up logging so purple's `crosslog` messages are visible by default.
- Arguments: `gpu = expr` for `GpuOptions` (e.g. `force_webgl`).
- The body may return `()` or a `Result`.

## `#[purple::application]`: one window, directly

```rust
#[purple::application(title = "Game", size = (800, 600))]
fn game(w: &mut WindowSetup) {
    let mut hits = 0;
    w.on.mouse_down += |ctx, _| hits += 1;
    w.on.frame += |ctx| { /* … */ };
}
```
- `#[purple::main]` + `#[purple::window]`: `game` gets the window rewrite and
  stays an ordinary initializer (reusable elsewhere), and a `fn main()` is
  generated that opens one window with it.
- Arguments cover every `WindowConfig` option (`title`, `size`, `min_size`,
  `fullscreen`, `decorations`, `resizable`, `vsync`, `redraw`, `canvas_id`), plus
  `config = expr` as an escape hatch and `gpu = expr`.
- Nothing is lost: more windows via `w.app().create_window(…)`; the app still
  exits when the last window closes. Apps that start from several equal windows
  or shared setup use `#[purple::main]` instead.

## `#[derive(ShaderParams)]`

```rust
#[derive(ShaderParams)]
struct Ripple { time: f32, strength: f32, center: Vec2 }

ctx.canvas.apply_effect(&ripple, &Ripple { time, strength: 1.0, center });
```
- Lays the struct out by WGSL's **uniform** rules (alignment, `vec3` padding,
  16-byte struct/array alignment) and writes it as bytes.
- Generates `const WGSL: &str`: the matching WGSL `struct` declaration, so shaders
  include it instead of a hand-written copy.
- `apply_effect` / `draw_effect` accept `&impl ShaderParams` (with `&[u8]` still
  accepted, or an `.as_bytes()` path).
- Supported field types: `f32`, `i32`, `u32`, `bool` (as `u32`), purple's `Vec2`
  and `Color` (as `vec4f`), arrays of those, nested `ShaderParams` structs.
- `#[shader_params(storage)]` later, for storage-buffer layout.

## Open
1. Implicit format-string captures (`"{hits}"`) inside listeners: rewrite them,
   or error with a suggestion?
2. Whether `#[purple::window]` should also work on a closure passed to
   `create_window` (`create_window(config, #[purple::window] |w| …)`): attributes
   on closure expressions aren't stable Rust yet, so functions only for now.

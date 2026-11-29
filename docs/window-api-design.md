# Window API design: conclusions so far

Status: **agreed direction, not implemented yet.** Covers how windows hold
data, react to events and talk to each other. It replaces Phase 5 of
[window-implementation-plan.md](window-implementation-plan.md) and the
open event-model question in Phase 4. Code below is a sketch: names may
still change.

## Principles

- **Closures, not trait impls.** No `impl WindowHandler for MyStruct`. Data
  and behaviour are set up in closures, with no per-handler struct boilerplate.
- **The initializer hands data to the event loop.** Whatever a window's
  initializer creates becomes that window's data, owned by the event loop.
- **Personal flavor is welcome** (e.g. `+=` for listeners), as long as the
  design stays sound.
- **No mutable globals.** Everything is owned by the app, a window or a handle.
- **The web is single-threaded; native defaults to a thread per window.** Both run
  the same code: threading changes where listeners run, not the API.

## The shape of a window

```rust
Purple::run(|app| {
    app.create_window(config, |w| {
        let pos = w.var(Point::ZERO);
        let hits = w.var(0u32);
        let trail = w.var(Vec::<Point>::new());

        w.on.frame += move |ctx| {
            for p in &ctx.vars[trail] {
                ctx.canvas.fill(&circle(p.x, p.y, 3.0), Color::WHITE, AFFINE);
            }
            let p = ctx[pos];
            ctx.canvas.fill(&circle(p.x, p.y, 20.0), Color::WHITE, AFFINE);
        };

        w.on.mouse_down += move |ctx, _button| {
            if let Some(m) = ctx.input.mouse() {
                ctx[pos] = m;
                ctx.vars[trail].push(m);
            }
            ctx[hits] += 1;
        };
    })
    .expect("could not open the window");
})
```

### The initializer
- `create_window(config, |w| …)` runs the initializer **on the thread the window
  will live on**, after the window and its canvas exist. Single-threaded that's
  the main thread. With thread-per-window (later) it's the window's thread, so
  nothing created in it needs to be `Send`; only what the initializer captures
  does.
- `w` is a setup handle: it creates vars (`w.var`), registers listeners (`w.on`),
  and gives access to the GPU, config and size.
- Window creation stays synchronous: `create_window` returns `Result<WindowId>`.
- `AppContext` is a shared view (`&AppContext`): its methods take `&self` (queues use
  interior mutability), so `ctx.app()` and `ctx.window()` don't borrow the whole
  context and can appear in an expression that reads `ctx[var]`.

## Window variables (`Var<T>`)

Data shared by a window's listeners, without a struct, `Rc`, `RefCell` or locks.

- `w.var(value) -> Var<T>`: the window stores `value`. `Var<T>` is a small typed
  index, **always `Copy`** (implemented by hand, so it doesn't require
  `T: Copy`), and any number of closures can capture it.
- `T` only needs `'static`, i.e. owned data. It does **not** need `Copy`, `Clone`
  or `Send`. Textures, `Vec`s and non-`Clone` types are fine.
- Access is by reference:
  - `ctx[var]`: short form through `Index`/`IndexMut`. `ctx[hits] += 1`,
    `ctx[names].push(..)`, `let p = ctx[pos];` (copying out needs `T: Copy`;
    otherwise `.clone()` or `std::mem::take(&mut ctx[var])`).
  - `ctx.vars[var]`: the same storage as a field, for when you also need the
    canvas or input in the same expression (see below).
- Values are dropped when the window closes, in creation order.
- A `Var` used on a window that didn't create it panics with a clear message
  (plus a non-panicking `ctx.vars.get(var) -> Option<&T>`).
- Using two vars mutably at once: `let (a, b) = ctx.vars.get2_mut(pos, trail);`.
- Each access does a cheap type check at runtime.
- Not a global: each window owns its own storage.

### Context fields instead of methods
Rust lets two **fields** be borrowed at once, but not two method calls on the same
value. So `WindowContext` exposes its parts as public fields:

| Field | Was | Why |
|---|---|---|
| `ctx.canvas` | `ctx.canvas()` | draw while reading a var: `for p in &ctx.vars[trail] { ctx.canvas.fill(..) }` |
| `ctx.input` | `ctx.input()` | read input while writing a var |
| `ctx.vars` | (new) | the window's variables |

Other things (size, delta, fps, app access, window changes) stay methods.

### `var!` macro (proposed)
A shorthand for `ctx.vars[name]`. One catch: `macro_rules!` macros are hygienic
for local variables, so a macro can't silently use the caller's `ctx`. The
closest forms are:

- `var!(ctx, trail)` → `ctx.vars[trail]`, which works with any context name; or
- a macro that only works if the context is literally called `ctx`. That isn't
  possible with `macro_rules!` alone, and would need a procedural macro.

To decide: whether `var!(ctx, trail)` is still worth it over `ctx.vars[trail]`, or
whether a different shape (e.g. `vars!(ctx; trail, pos => { … })` binding several
vars as `&mut` locals at once) is the real win.

## Events (`w.on.<event> += …`)

- Every event is an `Event<Args>` field of `w.on` (and of `ctx.on`, to add
  listeners later). `+=` adds a listener for good:
  ```rust
  w.on.key_down += move |ctx, key| { … };
  ```
- Each event has its own arguments: `frame(ctx)`, `resized(ctx)`,
  `key_down(ctx, &KeyEvent)`, `mouse_down(ctx, MouseButton)`, `close_requested(ctx)`
  and so on. Closure types are inferred, so users never write them.
- Events with no listeners cost nothing (an empty `Vec` doesn't allocate).
- A listener may add or remove listeners while its event is firing. `Event`
  handles that internally by taking the list out during dispatch and merging the
  changes after.
- **Polling stays.** `ctx.input.key(Key::KeyW)` and friends remain the simple path
  for games. Events are for what polling handles badly: text editing, clicks at a
  position, one-shot reactions.

### Removing listeners: both ways
1. **A listener removes itself** by its return value. Return nothing (`()`) to
   keep listening, or `Listen::Stop` to be removed after this call. A small trait
   accepts both, so ordinary closures need no `return`:
   ```rust
   w.on.mouse_down += |ctx, _| { start_drag(ctx); Listen::Stop };   // one-shot
   ```
2. **Removal from outside** via a handle: `let sub = w.on.key_down.add(f);` returns a
   `Subscription` that removes the listener when dropped or on `sub.cancel()`.
   (Rust closures have no identity, so C#-style `-=` can't work.)

Plus the default: everything a window registered is dropped when it closes.

### `WindowHandler` trait
Removed, along with the old `create_window(config, |ctx| …)` frame-closure shorthand:
`create_window(config, |w| …)` is the only form. An initializer can be a plain
function (`fn shapes(w: &mut WindowSetup)`), so `ctx.create_window(config, shapes)`
opens more of the same window.

## Between windows

Both are used:

- **`Shared<T>`** for data several windows read and write (settings, game state).
  - Cheap-to-clone handle; `Arc<Mutex<T>>` inside, in every mode (so code doesn't
    change when threads are switched on). `T: Send`.
  - Scoped access only: `shared.with(|t| t.score += 1)`, so a lock can't be held
    across frames or forgotten.
  - An initializer captures its own clone (`let game = game.clone(); move |w| …`).
  - Risk: deadlocks if code locks two `Shared`s in different orders across threads.
    The scoped API makes this harder, but not impossible.
- **Messages** for notifications: `app.window(id).send(ScoreChanged(10))` (or
  `ctx.window().send(..)` for itself), received after the current callback as an event
  on the target window's thread. **One event per message type:**
  `*w.on.message::<ScoreChanged>() += |ctx, msg| …` (the `*` is needed because
  `message` is a method; `.add(..)` works without it). Messages to a closed window,
  or of a type nobody listens to, are dropped. Message types are `MaybeSend`.
  No locks, clear ownership, and the same model can later reach web workers
  without shared memory (with serialization added then).

### `state!` macro (optional)
An inline struct with inferred field types, for when a value with named fields is
handier than several vars, e.g. `Shared::new(state! { score: 0u32, paused: false })`.
It expands to a hidden generic struct (one type parameter per field), so you write
only values. Caveats: unannotated integers default to `i32`, error messages show
the hidden type, and it can't have methods.

## Threads and the web

| | Web: single-threaded (primary) | Native: thread per window (default) | Web workers (later, maybe) |
|---|---|---|---|
| Initializer | no bounds | `MaybeSend` (= `Send` here) | made in the worker |
| Vars | no bounds | no `Send` needed (made on the window's thread) | made in the worker |
| Listeners | no bounds | no `Send` needed (registered on the window's thread) | registered in the worker |
| `Shared<T>` | works | works (`T: Send`) | only with SharedArrayBuffer |
| Messages | work | work (channel to the window's thread) | work (serialized without SharedArrayBuffer) |

Native can also run single-threaded (with the `threads` feature off), with the
same code and the web's bounds.

### Native threading: one thread per window
Native defaults to a thread per window; **window events stay thread-local**: each
window's vars, listeners and canvas live on its own thread and are only touched
there, so `ctx.vars` needs no locks.

1. **The event loop stays on the main thread** (winit requires it; the OS delivers
   window events there).
2. **`create_window`** creates the OS window and surface on the main thread, so it
   stays synchronous (`Result<WindowId>`). Called from a window thread, it asks the
   main thread and blocks on the answer. That can't deadlock, because the main thread
   never waits on window threads.
3. **The window's thread** makes its canvas with its own render core
   (`gpu.create_render_core()`), then runs the initializer. Vars and listeners are
   created there and never leave it.
4. **Events:** the main thread forwards each window's events through a channel; the
   window thread fires its listeners.
5. **Resizing keeps the rules that fixed it:** the window thread handles `Resized`
   right away and checks `inner_size()` before every frame (`winit::Window` can be
   used from any thread on native). No size slot, no stale-frame dropping.
6. **Pacing:** the same `next_frame` function; the window thread waits on its channel
   with a timeout instead of `ControlFlow::WaitUntil`.
7. **Between windows:** a message is a channel send to the target window's thread,
   delivered there as an event. `Shared<T>` is `Arc<Mutex<T>>` already.
8. **A panic** ends only that window's thread: it closes, the others keep running.

**The initializer is `MaybeSend`:** `Send` on native with threads, no bound on the
web (wgpu's types are `!Send` on wasm, so requiring `Send` there would stop you
capturing a `Texture` or `Gpu`). Only the closure, i.e. what it captures, carries
the bound: anything created *inside* the initializer needs none. The API is
identical everywhere; the catch is that web code capturing an `Rc` won't compile
on native until it uses an `Arc` or creates the value inside the initializer.

**Rules this implies:**
- The main thread must never block on a window thread. On macOS, some winit calls
  made from other threads run on the main thread while the caller waits; if the main
  thread were waiting on that window, both would hang. Shutdown signals windows to
  stop, then joins them.
- Nothing app-level lives only on the main thread for windows to read: use
  `Shared<T>` (so there are no app-level vars).

- The **web stays single-threaded by default**: no special HTTP headers, runs on
  any host. **Multi-window on the web** (several canvases) is a goal once the
  API's ergonomics are settled.
- **SharedArrayBuffer** gives real wasm threads but needs COOP/COEP headers (which
  many simple hosts, e.g. GitHub Pages, can't set), has needed nightly Rust with
  `build-std` (check the current status), and doesn't help the GPU: a `GPUDevice`
  can't be shared between workers, and wgpu's types are `!Send` on wasm. Worth it
  later as an opt-in for CPU parallelism (text shaping, scene encoding, pixel work),
  not for a worker per window. All canvases on a page refresh at the same rate, so
  the native reason for thread-per-window (independent vsync per monitor) mostly
  doesn't apply.

## Decided against

- `impl WindowHandler for MyStruct` as the way to write windows.
- Requiring `Rc<RefCell<…>>` to share data between a window's listeners.
- C#-style `-=` removal (closures have no identity).
- Several typed states picked by argument type (Bevy-style): rough error messages,
  argument types must be written out.
- A worker per window on the web.
- App-level vars: they would live on the main thread, out of reach of window
  threads. `Shared<T>` covers it.

## Still open

1. **Nicer `+=` for messages?** `*w.on.message::<T>() += …` needs the `*`. A
   field-style alternative (e.g. `w.on.message(|ctx, msg: &T| …)`, with `T` from the
   closure's annotation) would avoid it, at the cost of a second way to add listeners.
2. **`var!` shape:** `var!(ctx, name)`, a multi-var binding form, or drop it (see above).
3. **A catch-all event** (`w.on.any += |ctx, event| match event { … }`) for people
   who prefer one closure per window, which lets plain local variables be shared
   without vars?
4. **Lifecycle events:** `closed`, `suspended`/`resumed` (the latter only if mobile
   or browser tab hiding is in scope).

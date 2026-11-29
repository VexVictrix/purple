# Removing hidden global state (fonts, render cores)

Two places outside `src/window` pick state by "which thread am I on":

- `src/text/fonts.rs`: `thread_local! CONTEXTS` holds one parley `FontContext` +
  `LayoutContext` per (thread, `Fonts`).
- `src/gpu/context.rs`: `GpuInner::cores` maps `ThreadId` → vello renderer;
  `Canvas::new` calls `gpu.thread_core()`. `Canvas::use_thread_core` only exists for
  `legacy/window` (not compiled).

Goal: no thread-locals, no thread-id lookups, same behaviour, and nothing that blocks a
later thread-per-window or web-worker mode (where each worker has its own `Gpu`).

## 1. Font/layout contexts

| Option | Public API | Parallel shaping | Notes |
|---|---|---|---|
| **A. Pool owned by `Fonts`** (recommended) | none | yes | `Fonts` keeps a `Mutex<Vec<Contexts>>`. `TextLayout::new` pops one (or clones the template if the pool is empty), shapes with no lock held, and pushes it back. The pool grows to the most threads that ever shaped at once. |
| B. One context inside `Fonts`, locked while shaping | none | no | Simplest, but threads would wait on each other again, which undoes the "parallelize text across window threads" commit. |
| C. Explicit `TextShaper` passed in | `TextLayout::new(&mut shaper, …)`; the canvas owns one for `Canvas::text` | yes | Most explicit, but every call site has to carry a shaper around, and windows/tests have to make one. |

With A, the state belongs to a `Fonts` value you hold, and it's freed when the last
clone goes, so nothing global is left. No thread identity is involved, so it works the
same on window threads, rayon, or web workers (one `Fonts` per worker's `Gpu`).

## 2. Render cores

A `RenderCore` (vello `Renderer` + glyph/image `Resources`) can only be used by one
canvas at a time (it's behind a mutex), and a canvas's pending scene refers to glyphs in
*its* core. So a canvas has to keep the core it was made with.

**Proposal:**

- `Gpu` owns one **default core**, created the first time a canvas needs it and kept
  as long as the `Gpu` lives. `gpu.create_canvas(w, h)` uses it. That's everything
  headless code, tests and the current single-threaded `src/window` need.
- **Explicit cores for everything else** (a window thread, or a worker that wants its own
  renderer to avoid lock contention):

  ```rust
  let core = gpu.create_render_core();      // new public type, cheap Clone (Arc)
  let canvas = core.create_canvas(w, h)?;   // canvas draws with `core`
  ```

  A future window thread creates its own core and makes its canvas with it, so the
  canvas never has to switch cores. (That switching is exactly what `use_thread_core`
  and `main_core` were for.)
- Delete `Gpu::thread_core`, `GpuInner::cores` and `Canvas::use_thread_core`.

**What changes in behaviour**

- *Single-threaded* (today's window module, headless): nothing visible. The core now
  lives as long as the `Gpu` instead of dying with the last canvas, so after all canvases
  are dropped the next one skips a ~10 ms renderer rebuild, at the cost of keeping the
  glyph atlas around.
- *Several threads drawing through `gpu.create_canvas`* (e.g. parallel tests sharing
  one `Gpu`): they now share one core, so their flushes take turns instead of running
  in parallel. Results are the same. Code that cares uses `create_render_core`.

**Alternative:** leave out the public `create_render_core` for now (only the default
core) and add it with Phase 7. That's less API, but the "explicit cores" route isn't
proven until then.

## Public API impact (with the recommendations)

- Added: `purple::gpu::RenderCore` (opaque, `Clone + Send + Sync`),
  `Gpu::create_render_core`, `RenderCore::create_canvas`.
- Unchanged: `Fonts`, `TextLayout::new`, `Gpu::create_canvas`, `Canvas`.
- Removed: nothing public (`thread_core` / `use_thread_core` were `pub(crate)`).
- `docs/window-implementation-plan.md`: change "the per-thread renderer registry
  stays" to say Phase 7 window threads use `create_render_core`.

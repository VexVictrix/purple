# Window module — implementation plan

Builds on the new minimal module (`src/window`) and on your notes in
[window-rewrite.md](window-rewrite.md). The threaded module stays in
`legacy/window` for reference until the last phase.

**Ground rules**
- Every phase is one commit (or a few) that leaves the crate compiling and every
  example running.
- **`examples/resize.rs` is the regression gate.** Before each commit, run
  `PURPLE_EXIT_AFTER_FRAMES=600 cargo run --example resize -- --auto`. It must report
  0 mismatched frames, and a manual drag-resize must show no squish and no lag.
- Keep your closure style: `Purple::run(|app| app.create_window(config, |ctx| …))`.
  No `FrameContext`/`EventContext` split (D5) and no new API shape (§4).
- No mutable globals (2.8).
- Readability over cleverness wherever you marked "don't care" (2.1–2.3, D8).

---

## What the minimal module dropped

| Legacy feature | Status | Where it comes back |
|---|---|---|
| Thread per window (`threads` feature) | gone; the feature flag does nothing now | Phase 7 |
| Panic in one window doesn't kill the others | gone | Phase 2 |
| Back-off when occluded/minimised (8 ms sleep) | gone; a continuous window may spin while hidden | Phase 3 |
| Prefer `Opaque` alpha | **restored already** | — |
| One `Presenter` shared per surface format | each window builds its own (only costs at startup) | Phase 7, if needed |
| `MaybeSend`, `Purple::threaded()` | removed | Phase 7 |
| Clear error for a second WebGL2 window | message shortened | Phase 2 |
| README text about threads | out of date | Phase 0 |

### Dropped for good (decided)
The new module fixed squish and lag by dropping these. They don't come back, in
threaded mode either:

- **Resize coalescing through a shared size slot.** Resize right away in `Resized`, and
  check `inner_size()` before each frame (which also catches `request_inner_size`,
  since that sends no `Resized`).
- **Dropping stale frames + forced reconfigure.**
- **`desired_maximum_frame_latency: 1`.** Stays at wgpu's default of 2.

---

## Phase 0 — Baseline (small)
- [x] Commit the minimal module + resize example as the starting point.
- [x] README: drop the "each window on its own thread" claim; mark `threads` as
      "currently ignored".
- [x] Doc comments in `state.rs` recording *why* each resize rule exists (resize right away,
      check `inner_size()` before each frame, skip same-size).

## Phase 1 — Window identity & runtime control (2.6, D3, D2)
Goal: `create_window` returns an id, and any window can be changed at runtime.

- [x] `WindowId` (purple's own: a `u64` from a counter in the runner, not a global).
- [x] **Synchronous creation:** `create_window(config, handler) -> Result<WindowId>`.
      Every callback where a handler can call it (init, frame, events) runs inside a winit
      callback that has an `&ActiveEventLoop`, and `ActiveEventLoop::create_window` returns
      its `Result` right away. So the OS window, surface and canvas are created during
      the call, and a failure (e.g. a second WebGL2 window) comes back as `Err` to the caller.
      - `AppContext` becomes a short-lived view built for each callback:
        `AppContext<'a> { event_loop: &'a ActiveEventLoop, gpu: &'a Gpu, opened: &'a mut Vec<WindowState>, commands: &'a mut Vec<Command>, .. }`.
        Closures like `|app| …` and `|app: &mut AppContext| …` keep compiling.
      - New windows go into `opened`, and the runner moves them into its map after the
        callback, because the map is borrowed while a window's own handler runs. No events
        can reach a window before then, since we're still inside the callback.
- [x] Command queue for everything else: `Close(id)`, `Exit`, `Set(id, Setting)`. Applied
      by the runner after each callback, so every path (from `init`, from a window, from
      another window) behaves the same. This is the "unified API" (D2). One `AppContext`
      type, one meaning.
- [x] `app.is_open(id) -> bool`, for windows that closed later (user closed it, or its
      handler panicked).
- [x] `app.window(id) -> WindowRef<'_>`, a thin builder that pushes commands:
      `set_title`, `set_size` (request), `set_min_size`, `set_fullscreen`,
      `set_decorations`, `set_resizable`, `set_vsync` (reconfigures the present mode),
      `set_continuous` (becomes `set_redraw` in Phase 3), `close`.
- [x] `ctx.id()` and `ctx.window()` as shorthand for the current window.
- [x] Update the resize example to use `ctx.window().set_size(..)` instead of
      `winit_window().request_inner_size(..)`. Then winit is no longer a dev-dependency.

## Phase 2 — Errors surfaced, not stashed (2.10, D9)
- [x] `run` returns `Err` only for fatal startup failures (no GPU, no event loop).
- [x] Window-open failures are already returned by `create_window` (Phase 1). Remove
      the "stash the first error and return it at exit" path from the runner.
- [x] Handler panics: wrap each handler call in `catch_unwind`. A panicking window is
      logged and closed, `is_open(id)` turns false, and the other windows keep running.
- [x] Restore the full WebGL2 "only one window" message.

## Phase 3 — Explicit frame pacing (2.7, D6)
- [x] `enum Redraw { OnDemand, Continuous, TargetFps(f64) }` (in `pacing.rs`, exported
      from `window`), replacing `continuous: bool`. `with_continuous(bool)` and
      `set_continuous(bool)` stay as shorthands; `with_redraw` / `set_redraw` are new.
- [x] One pure function `pacing::next_frame(PacingState, now) -> Wake`
      (`Wake::Now | At(Instant) | OnRequest`), with **unit tests**. Vsync turned out not
      to matter for the decision, so it isn't an input.
- [x] Runner: `about_to_wait` requests redraws for windows that are due and sets
      `ControlFlow::WaitUntil(earliest)`, otherwise `Wait`. No busy loops, no sleeps.
- [x] `WindowEvent::Occluded(true)`: no frames until `Occluded(false)`. Acquire results
      `Timeout`/`Occluded`/`Validation`: retry after `UNAVAILABLE_RETRY` (100 ms), since
      those come with no "visible again" signal. This replaces the old 8 ms sleep.
- [x] `ctx.request_redraw()` keeps working in every mode.
- Measured (resize example): release build, continuous ~139 fps (display refresh),
  `--no-vsync` ~155 fps, `--fps 30` 30.1 fps, `--fps 10` 10.0 fps. Debug builds of that
  example are CPU-bound at ~17 fps, the same as before this phase.

## Phase 4 — winit out of the public API + keyboard layouts (2.4, D7, 2.9)
- [x] `convert.rs`: the only file that turns winit events into purple types (with
      `keys.rs` for the key enums).
- [x] Own types in `event.rs`: `Key` (physical, 194 keys) and `NamedKey` (306 keys), both
      mirroring winit 0.30 and generated into `keys.rs` with a macro that also writes the
      conversions; keys winit adds later map to `Unidentified` until regenerated.
      `LogicalKey { Character(String), Named(NamedKey), Dead(Option<char>), Unidentified }`,
      `Modifiers { shift, ctrl, alt, logo }`, `MouseButton`; `KeyEvent` and `ScrollDelta`
      stay crate-private for now.
- [x] **Keyboard layouts:** `Input` tracks both
      - `key(Key)`, the physical position (WASD works on AZERTY), and
      - `char('z')` / `named(NamedKey::Enter)` / `logical(&LogicalKey)`, what the layout
        produces. Uses winit's `key_without_modifiers` on Windows, macOS and Linux/BSD, so
        Shift doesn't change the key; elsewhere (web, mobile) characters are lowercased.
        A release always releases the logical key its press pressed, even if the layout
        or Shift changed in between.
      - `text()` stays the layout- and IME-aware typed text.
- [x] `modifiers()` from `ModifiersChanged` (reset on focus loss).
- [x] Scroll: `scroll_lines()` (wheels) and `scroll_pixels()` (touchpads) kept apart, no
      magic `/ 40.0`. `scroll()` is gone.
- [x] `typed` is always `false` for mouse buttons (`ButtonState` is shared with keys).
- [x] `winit_window()` is gone. `WindowContext` implements `HasWindowHandle` and
      `HasDisplayHandle` (`purple::wgpu::rwh`), and `window_size()` reports the
      platform's current inner size.
- [x] **Unit tests** for `Input`: press+release in one frame, focus loss, repeat vs.
      pressed, physical vs. logical on a simulated AZERTY key, case, release after the
      meaning changed, scroll accumulation, text.
- [x] Discussion item: an event-based model next to polling. Decided in
      [window-api-design.md](window-api-design.md) (events with `+=`, polling stays).
- Not tested with a real keyboard: the conversions are thin, but no one has pressed keys
  on AZERTY or with a dead key yet.

## Phase 5 — Window vars, events and cross-window data
Designed in [window-api-design.md](window-api-design.md) (replaces the earlier
`create_window_with` / `WindowHandler` plan). Built single-threaded first, but shaped
so Phase 7 only changes *where* a window runs: events reach a window as plain data,
and the initializer is `MaybeSend` from the start, so adding threads doesn't change
the API. Steps, each its own commit with the resize example still at 0 mismatches:

- [x] **5a. `Event` lists** (`listeners.rs`): `Event<Args>` with `+=` (`AddAssign`),
      `.add(f) -> Subscription` (removes on drop or `cancel()`), and listener return
      values `()` / `Listen::Stop` through a small trait. Dispatch takes the list out
      while firing, so listeners can add or remove listeners; changes merge after.
      Unit tests, no window needed.
- [x] **5b. Window vars** (`vars.rs`): `Vars` storage owned by a window, `Var<T>`
      (manual `Copy`, `T: 'static`), `Index`/`IndexMut`, `get`, `get2_mut`, a clear
      panic for another window's `Var`. Unit tests, no window needed.
- [x] **5c. Window input as plain data:** `convert.rs` turns each winit `WindowEvent`
      into a crate-private purple enum, and `state.rs` handles only that. No more
      winit event types in `state.rs`, which is what Phase 7 forwards over a channel.
- [x] **5d. Setup, context and events:**
      - `create_window(config, |w| …)`: the initializer runs once the window and
        canvas exist and gets `w: &mut WindowSetup` (`w.var`, `w.on`, `w.gpu()`,
        size). Bound: `MaybeSend` (`Send` with the `threads` feature on native, no
        bound on the web).
      - `w.on` / `ctx.on`: `frame`, `resized`, `close_requested`, `key_down`, `key_up`,
        `text`, `mouse_down`, `mouse_up`, `mouse_moved`, `scroll`, `focus`. Polling
        through `ctx.input` stays.
      - `WindowContext` gets public fields `canvas`, `input`, `vars`, `on`; `ctx[var]`
        through `Index` on the context.
      - The public `WindowHandler` trait goes away.
      - `resized` gets the real time since the last frame instead of `delta = 0`.
- [x] **5e. Port the examples and README** to initializers, vars and events.
- Findings from 5d/5e (to address in 5h or later):
  - ~~`ctx.app()` takes `&mut self`, so it can't share an expression with `ctx[var]`
    reads.~~ Fixed in M2: app-level operations take `&self`.
  - Inside a listener, its own event's `len()` is 0 (the list is taken out while firing).
    Documented on `Event::len`.
- [x] **5f. `Shared<T>`:** `Arc<Mutex<T>>` inside, `with(|t| …)`, `T: Send`.
- [x] **5g. Messages:** `app.window(id).send(msg)`, received as an event on the target
      window.
- ~~**5h. Optional extras**~~ Skipped for now; once the above feels right: `var!`, `state!`, a catch-all
      event, lifecycle events (open questions 2, 3 and 5 in the design doc).

## Phase 5M — Procedural macros
Designed in [macros-design.md](macros-design.md): shorthand over the explicit API,
attribute macros on ordinary functions.
- [x] **M1.** `purple-macros` crate, re-exported behind a default `macros` feature.
- [x] **M2.** `#[purple::window]`: top-level `let mut` locals used by listeners become
      window state (one var per local, types inferred, access per use). Tests for the
      rewrite rules (shadowing, nested closures, macros, errors), compile tests against
      the real API (`tests/window_macro.rs`), and the resize example uses it.
      Along the way, `AppContext` became a shared view (`&self` methods, interior
      mutability for its queues), so `ctx.app()` / `ctx.window()` can appear in an
      expression that reads `ctx[var]`; that fixed the 5d finding.
- [x] **M3.** `#[purple::main]` and `#[purple::application]` (shared code).
- [x] **M4.** `#[derive(ShaderParams)]` with WGSL uniform layout and a generated
      WGSL struct (`wgsl()`); `apply_effect` / `draw_effect` take it. Verified on the GPU.

## Phase 6 — Tests & docs for the single-threaded module
- [x] CI (`.github/workflows/ci.yml`): formatting, clippy (native and wasm), rustdoc
      without warnings, and the tests that need no GPU (unit tests from phases 3–5,
      macro tests, ShaderParams layout, macro compile tests). A third job runs the GPU
      tests and the window checks under Xvfb with software Vulkan (lavapipe); it is
      `continue-on-error` until it has passed on GitHub once.
- [x] Window checks without a person: `examples/smoke.rs` (resizing, panics, closing,
      opening from a listener, messages, `TargetFps`, `OnDemand`; exit code 1 on
      failure), and `resize --auto` exits with code 1 on a mismatched frame. The smoke
      check found that `Redraw::OnDemand` windows redrew continuously (a frame counted as
      input and requested the next); fixed.
- [x] Manual checklist: [manual-checklist.md](manual-checklist.md) (what's automated,
      what needs a person, native and web).
- [x] README and crate docs: `lib.rs` and `window` module docs with compiled
      (`no_run`) examples; a Testing section in the README.
- Also: `#[purple::window]` now makes every listener `move` (a borrowing listener can
  never be `'static`).

## Phase 7 — Threads & web workers (D1, 2.8)
Last, because it's what broke resizing before. The native design is written up in
[window-api-design.md](window-api-design.md#native-threading-one-thread-per-window):
one thread per window, window events thread-local, initializer `MaybeSend`.

**Constraints already known**
- winit events always arrive on the main thread, both native and web.
- **Native:** `winit::Window` is `Send + Sync`, so a window thread can call
  `window.inner_size()` itself before each frame. That's the same rule that fixed
  resizing, with no size slot and no stale-frame logic. Try that first.
- **Web workers:** wgpu objects are `!Send` on wasm, and a `GPUDevice` can't be moved
  between workers. Each worker needs its **own `Gpu`**, made from an `OffscreenCanvas`
  transferred from the main thread. So windows in different workers can't share textures
  or canvases. Input must be sent in with `postMessage`, which needs the plain-data event
  types from Phase 4.
- So the window runtime should be **message-driven**: events and size in, commands out.
  The same `step()` can then run inline, on a native thread, or in a worker.
- **Keeping `create_window` synchronous:** a window thread has no `ActiveEventLoop`, so
  it sends an open request to the main thread and blocks on the reply. That can't
  deadlock, because the main thread never waits on window threads. Web workers can block
  the same way (`Atomics.wait`); only the main browser thread can't, and it has the event
  loop anyway.
- Render cores: a window thread makes its own `gpu.create_render_core()` and creates its
  canvas with `core.create_canvas(w, h)`, so canvases never switch cores (see
  [no-globals-design.md](no-globals-design.md)).

**Gate:** threaded mode becomes the native default only once the resize example shows
0 mismatches and no squish or lag, the same as single-threaded.

## Phase 8 — Cleanup
- [ ] Delete `legacy/`.
- [ ] Mark the rewrite doc as done, or fold the remaining ideas into this plan.

---

## Outside this plan
No mutable globals are left outside `src/window` either: font contexts are pooled in each
`Fonts`, and canvases take their `RenderCore` explicitly ([no-globals-design.md](no-globals-design.md)).
`src/shader/effect.rs`: `static WESL_ROOT` is immutable generated data, so not a problem.

## Decisions
- The three resize mechanisms listed above are dropped for good.
- `create_window` reports failure synchronously: `-> Result<WindowId>`.
- No mutable globals anywhere: no thread-locals, no lookups by thread id.

## Open questions

1. **`create_window_with` name**, or put the factory form on `create_window` itself
   (closures with an argument vs. without can't share one generic easily)?
2. **Event model:** add `fn event(&mut self, ctx, &Event)` to `WindowHandler` (optional,
   defaulted) after Phase 4, or stay polling-only?
3. **Mobile / web tab hiding in scope?** Decides whether `suspended`/`resumed` and
   surface recreation happen in Phase 5.
4. **Physical pixels only**, or logical sizes in `WindowConfig` too?
5. **Once threads are back, default on or off on native?**

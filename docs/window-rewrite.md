# Window module rewrite — game plan

Status: **draft, for discussion**. Nothing here is decided until we tick it off.
The concrete phases now live in [window-implementation-plan.md](window-implementation-plan.md).

The current module (`src/window`, ~1,550 lines, snapshot in `working-reference/window`)
works: multi-window, thread-per-window on native, WebGPU/WebGL2 on the web, careful
resize handling. The goal is to keep the hard-won behaviour and rebuild the
structure around it.

---

## 1. What we keep (behaviour, not code)

These are lessons paid for in debugging time. Each needs to survive the rewrite,
ideally with a comment or test pinning it down.

- ~~**Resize coalescing.** `Resized` only records the newest size; the next frame
      applies it, so a burst of resizes costs one surface reconfigure.~~ **Dropped:** resize
      right away and check `inner_size()` before each frame (see the implementation plan).
- [x] **Skip same-size reconfigures.** Wayland sends same-size configures; reconfiguring
      waits for GPU idle and stalls every window.
- ~~**Drop stale frames.** If the size changed while blocked in acquire, drop the
      frame instead of presenting a stretched one, and reconfigure before the next
      acquire (Vulkan can't return a discarded image; two of these = 1 s timeouts).~~ **Dropped.**
- ~~**`desired_maximum_frame_latency: 1`.**~~ **Dropped:** wgpu's default of 2.
- [x] **One submit per frame:** acquire first, then canvas render + present blit in one
      command buffer.
- [x] **Submit/present/configure share a lock** (`Gpu::submit`) when threaded.
- [ ] **Frames on `RedrawRequested`**, which Wayland paces to the display. Don't draw
      extra frames from `Resized`.
- [x] **Surface format negotiation:** prefer non-sRGB; else sRGB viewed as non-sRGB;
      else (WebGL2) sRGB with decode in the shader.
- [x] **Release held keys on focus loss.**
- [x] **Press + release within one frame both register.**
- [x] **A panicking window thread still reports itself closed** (`ClosedGuard`).
- [x] **Window surfaces dropped before the main thread hears "closed"**, and winit
      windows destroyed on the event-loop thread.
- [x] **One render core per thread** (canvases don't share a renderer across threads).
- [x] **WebGL2: first window adopts the GPU's canvas; a second window is an error.**
- [x] **Web: `canvas_id` targets an existing `<canvas>`**, attributes copied when adopting.
- [x] **No "main" window**; app exits when the last window closes.

---

## 2. What's wrong with the current design

My read of the pain points — **please mark which ones you agree with and add yours.**

### 2.1 Two run modes, interleaved with `#[cfg]`
`threaded` vs. single-thread is decided by scattering `#[cfg(threaded)]` through
`app.rs` (`type Slot = WorkerHandle | WindowEntry`, duplicated `redraw`/`dispatch`
bodies, `cfg_attr(allow(dead_code))` on fields). The per-frame scheduling logic
("continuous → request redraw", "free running", "stale → don't redraw") exists twice:
once in `Runner::redraw/dispatch`, once in `worker::run`. They can drift.

Not a big deal. Whatever makes the most readable code

### 2.2 `AppContext` is two different things
On the main thread it's the real app state. On a window thread, `worker::run`
builds a *local* `AppContext` whose `pending`/`exit` are shipped back by `forward()`
after each callback. Same type, different semantics, and `pub(crate)` fields used
as a command buffer.

^ Whatever is simpler / makes the most readable code

### 2.3 `WindowEntry` is a god object
Surface + surface config + present pipeline/bind group/uniform + canvas + input +
handler + timing + resize slot + reconfigure flag, plus the web canvas placement.
Hard to test any piece alone.

^ Its fine

### 2.4 winit leaks into the public API
`WindowContext::winit_window()`, `pub use winit::keyboard::KeyCode`. Bumping winit
(0.30 → 0.31's very different API) becomes a breaking change for users.

^ Work on this

### 2.5 Handler model is thin
- Polling only: no way to react to events (text editing, click-at-position, drag).
- Handler is constructed *before* the window exists, so it can't create GPU
  resources sized to the window without lazy-init boilerplate.
- No lifecycle: no `init`, `exit`, `suspended/resumed` (needed for Android/web tab hide).
- `close_requested` / `resized` get a full `WindowContext` with a canvas — fine, but
  `resized` runs inside `apply_size` with `delta = 0`.

^ This needs to be worked on

### 2.6 No window identity or control
`create_window` returns nothing. You can't close, retitle, or message *another*
window. `WindowConfig` is creation-only: fullscreen, vsync, continuous, cursor, min
size can't change at runtime.

^ Important. Work on this

### 2.7 Frame pacing is implicit
"Continuous + vsync off ⇒ busy loop on the thread", "presented == No ⇒ sleep 8 ms",
"continuous ⇒ request_redraw after each frame". Policy is spread across `entry.rs`,
`app.rs`, `worker.rs`. No target-FPS option, no explicit `RedrawMode`.

^ Work on this

### 2.8 Render-core migration hack
Canvas created on the event-loop thread, then `use_thread_renderer()` swaps it to
the window thread's core; `Runner::main_core` exists only to keep a renderer alive
to avoid a 10 ms rebuild. Symptom of creating the canvas on the wrong thread.

^ Would be fine if it didnt use mutable globals. I dont like mutable globals

### 2.9 Input is minimal
No modifiers, touch, IME preedit, cursor delta / raw mouse, logical (DPI) coords,
cursor icon/grab/visibility. Scroll pixel→line uses a magic `/ 40.0`. `typed` on
mouse buttons is odd.

^ Add support for different keyboard layouts. We can discuss an additional event based model

### 2.10 Error handling
A window that fails to open is logged and stashed as the first error, the app keeps
going, and `run` returns that error at the very end. Handlers have no way to learn
that their `create_window` failed.

^ Work on this

### 2.11 Untested
No tests touch the window module.

---

## 3. Target architecture

Layers, bottom up. Each is a module with one job and can be tested on its own.

```
window/
  mod.rs          public re-exports
  config.rs       WindowConfig (creation) + WindowSettings (runtime-changeable)
  event.rs        purple's own Event / Key / MouseButton / Modifiers / Touch  (no winit types)
  input.rs        Input state tracker, fed by event::Event, no winit dependency
  surface.rs      WindowSurface: format negotiation, configure, acquire, stale-frame logic
  present.rs      Presenter (mostly as today) + per-window PresentTarget (bind group + uniform)
  runtime.rs      WindowRuntime: one window's surface+canvas+input+handler+pacing.
                  Single implementation of "apply msgs → maybe frame → outcome".
  command.rs      Command enum + AppHandle (Clone + Send): create/close/exit/settings
  sched/
    inline.rs     run WindowRuntimes on the event-loop thread
    threaded.rs   run each WindowRuntime on its own thread
  backend/
    winit.rs      the only file that imports winit: event loop host, event conversion,
                  window creation, applying Commands
    web.rs        canvas placement / WebGL2 adoption
```

### Key decisions (proposed)

**D1. One runtime, two schedulers.** `WindowRuntime::step(&mut self, msgs) -> StepResult`
contains *all* per-window logic. Schedulers only decide *where* `step` runs and how
messages reach it. Inline scheduler calls it directly; threaded scheduler calls it in
a loop on a thread. `#[cfg(threaded)]` appears only in `sched/` and where the
scheduler is chosen.

^ This is fine if it means i can implement a webworkers backend

**D2. Commands go through a channel in both modes.** Replace `AppContext.pending/exit`
with `AppHandle` (cheap clone, `Send`), which pushes `Command`s to the event loop via
`EventLoopProxy` (or a plain queue + wake in single-thread mode). Same semantics
everywhere; the handler can stash an `AppHandle` and use it later, even from its own
worker threads.

^ Unify the api

**D3. Windows have ids.** `create_window` returns a `WindowId` (purple's, not winit's)
immediately; open failures arrive as an event / `Result` the creator can observe.
`AppHandle::window(id)` gives a handle for close / set_title / set_settings.

^ Important, add a return type to create_window

**D4. Handler created with the window.** Pass a factory:
`create_window(config, |ctx: &mut InitContext| MyHandler::new(ctx))`, run on the
thread the window will live on, after the canvas exists. Fixes 2.5 and 2.8 (canvas
is created on its own thread, so no render-core migration and no `main_core`).
Keep the bare-closure shortcut for simple cases.

^ Work on this

**D5. Handler trait grows optional callbacks** (all defaulted):
```rust
trait WindowHandler: MaybeSend + 'static {
    fn frame(&mut self, ctx: &mut FrameContext);
    fn event(&mut self, ctx: &mut EventContext, event: &Event) {}   // push-style input
    fn resized(&mut self, ctx: &mut FrameContext) {}
    fn close_requested(&mut self, ctx: &mut EventContext) -> bool { true }
    fn suspended(&mut self) {}
    fn resumed(&mut self) {}
    fn closed(&mut self) {}                                         // last call, for cleanup
}
```
Open question: one `WindowContext` for everything vs. split `FrameContext` (has
canvas) / `EventContext` (no canvas). Splitting makes "don't draw in event handlers"
a type error.

^ Not this for now

**D6. Explicit redraw policy.**
```rust
enum Redraw { OnDemand, Continuous, TargetFps(f64) }
```
plus `vsync: bool`. All pacing decisions live in one function in `runtime.rs`, which
returns "next wake: now / at instant / on request". Schedulers obey it. The 8 ms
occluded sleep becomes a named, documented constant / back-off.

^ Implement this

**D7. No winit in the public API.** Own `Key` (physical) + `LogicalKey`/text, `MouseButton`,
`Modifiers`, `CursorIcon`. Keep a `#[doc(hidden)]` or feature-gated
`raw_window_handle()` escape hatch instead of `winit_window()`.

^ Implement this

**D8. `WindowSurface` is self-contained.** Owns `wgpu::Surface`, config, view format,
`needs_configure`, and implements `acquire(target_size) -> Acquired { Frame, Stale, Unavailable }`.
All the Vulkan/Wayland subtleties in one ~150-line file with its own doc comments.

^ Whatevers good for debugging

**D9. Errors are surfaced, not stashed.** Window-open failure → `Event::WindowFailed`
to the creator (or `on_error` hook on the app). `run` returns `Err` only for fatal
startup failures (no GPU, no event loop).

^ Work on this

---

## 4. Proposed public API sketch

Strawman to argue about, not final:

```rust
use purple::prelude::*;

struct Game { tex: Texture, pos: Point }

impl WindowHandler for Game {
    fn frame(&mut self, ctx: &mut FrameContext) {
        if ctx.input().key(Key::Space).pressed { /* … */ }
        let canvas = ctx.canvas();
        canvas.clear(Color::BLACK);
    }
    fn event(&mut self, ctx: &mut EventContext, e: &Event) {
        if let Event::MouseDown { button: MouseButton::Left, pos, .. } = e {
            self.pos = *pos;
        }
    }
}

fn main() -> purple::Result<()> {
    Purple::new()
        .gpu_options(GpuOptions::default())
        .run(|app: &AppHandle| {
            let main = app.create_window(
                WindowConfig::new().title("Game").size(1280, 720).redraw(Redraw::Continuous),
                |init| Game { tex: init.gpu().create_texture(64, 64).unwrap(), pos: Point::ZERO },
            );
            app.create_window(WindowConfig::new().title("Tools"), |_| |ctx: &mut FrameContext| {
                ctx.canvas().clear(Color::WHITE);
            });
            // later, from anywhere holding the handle:
            // app.window(main).set_title("Paused");
        })
}
```

I like my closure method. It feels more like me. Dont use this for now.

---

## 5. Phases

Each phase leaves the crate compiling and the examples running. We build the new
module alongside the old one (`src/window_next/`, behind a temporary `window-next`
feature) and swap at the end, so `develop` never breaks.

### Phase 0 — Agree on scope (this doc)
- [ ] Mark pain points in §2 (agree / disagree / don't care).
- [ ] Settle open questions in §7.
- [ ] Freeze the public API sketch (§4) enough to start.

### Phase 1 — Leaf modules, no winit
- [ ] `event.rs`: purple event + key types.
- [ ] `input.rs`: rewrite against `event::Event`. **Unit tests** for press/release
      same frame, focus loss, repeat vs. pressed, scroll accumulation.
- [ ] `config.rs`: `WindowConfig` + `Redraw` + runtime `WindowSettings`.

### Phase 2 — Surface & present
- [ ] `surface.rs`: extract format negotiation + configure + acquire/stale logic from
      `entry.rs`. Pure function for format choice → unit tests with fake caps.
- [ ] `present.rs`: keep `Presenter`; add `PresentTarget` (bind group + size uniform +
      texture-id tracking) so the runtime just calls `target.sync(&canvas)`.

### Phase 3 — Runtime
- [ ] `runtime.rs`: `WindowRuntime` with `step(msgs) -> StepResult { close, next_wake }`.
- [ ] Pacing policy function, **unit tested** (continuous / on-demand / target fps /
      stale / unavailable → expected next wake).
- [ ] Handler factory runs inside the runtime's constructor on its own thread.

### Phase 4 — Commands & backend
- [ ] `command.rs`: `Command`, `AppHandle`, `WindowHandle`, purple `WindowId`.
- [ ] `backend/winit.rs`: `ApplicationHandler` that converts events, routes to
      schedulers, applies commands. Only file importing `winit::event*`.
- [ ] `backend/web.rs`: move canvas placement + WebGL2 adoption here.

### Phase 5 — Schedulers
- [ ] `sched/inline.rs` (web + `threads` off).
- [ ] `sched/threaded.rs` with `ClosedGuard`, drop ordering, shutdown/join.
- [ ] Verify both pass the same manual checklist (§6).

### Phase 6 — Migrate & swap
- [ ] Port `examples/windows.rs`, `examples/effects.rs`, `examples/web`.
- [ ] Update README quick start + `lib.rs` docs.
- [ ] Delete old `src/window`, rename `window_next` → `window`, drop the temp feature.
- [ ] Delete `working-reference/` (or move what's useful into comments/tests).

### Phase 7 — Nice-to-haves (after the swap)
- [ ] Touch, IME preedit, cursor icon/grab/visibility, raw mouse motion.
- [ ] Logical-coordinate helpers on `Input`.
- [ ] Gamepad (the commented-out `gilrs` dep).
- [ ] winit 0.31 migration — should now touch only `backend/winit.rs`.

---

## 6. Testing strategy

- **Unit tests** (no window, no GPU): input tracker, pacing policy, format negotiation,
  event conversion.
- **GPU tests** (like `tests/resize.rs`): `WindowSurface`-less parts of the runtime —
  `PresentTarget` sync across canvas reallocation.
- **Manual checklist** (superseded by [manual-checklist.md](manual-checklist.md); run for inline + threaded, X11 + Wayland, Chrome WebGPU + WebGL2):
  - [ ] Live-resize a window: no stretched frames, no stalls in other windows.
  - [ ] Two windows on monitors with different refresh rates each run at their own rate.
  - [ ] Minimise / occlude: CPU stays low.
  - [ ] Close one window; others keep running. Close last → process exits cleanly.
  - [ ] Panic in one handler: window closes, others survive, exit code sane.
  - [ ] Alt-tab while holding a key: key released.
  - [ ] Open window from a window handler; open window that fails (WebGL2 second window).
  - [ ] vsync off + continuous: frames unthrottled, no busy loop when occluded.

---

## 7. Open questions

1. **Which of §2 actually bothers you?** Anything I missed?
2. **Keep thread-per-window as the default?** Alternative: one render thread for all
   windows + event-loop thread. Simpler, but loses independent vsync per monitor.
3. **Push events (D5) or stay polling-only?** Or both, as proposed?
4. **One context type or split `FrameContext` / `EventContext`?**
5. **Handler factory (D4) as the only way, or keep `create_window(config, handler)` too?**
6. **Do handlers need to talk to each other** beyond "share an `Arc<Mutex<_>>`"? e.g.
   `AppHandle::send(window_id, Box<dyn Any + Send>)`.
7. **Builder style:** keep `pub` fields + `with_*`, or setters without `with_` prefix,
   or private fields?
8. **Logical vs physical pixels:** the crate is physical-only today. Keep that rule
   for windows, or offer logical sizes in `WindowConfig`?
9. **Mobile (Android/iOS) in scope?** Affects whether suspend/resume and surface
   recreation are first-class now.
10. **Build next to the old module (`window_next`) or replace in place on a branch?**

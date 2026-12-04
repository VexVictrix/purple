# purple rewrite: notes and plan

Status as of 2026-12-03: planning done and approved. All seven steps are done (see "Current state of the tree" at the end). Left from the sketch: `scene.hit(point)` and `Custom(Box<dyn Draw>)` nodes.

## Why the rewrite

Today purple is immediate-mode: `Canvas` wraps a vello_gpu `Scene` sized in u16 pixels, and every draw call records straight into it. Effects run on a whole canvas (`apply_effect` / `draw_effect`). The window code is 17 flat files in `src/window/`.

Goals:
- keep the spirit of the closure API
- make a scene graph the main way to draw
- support a **damage system** for a separate UI library, and immediate mode for games
- split into **purple-gfx** (graphics, no windowing) and **purple-app** (windows, re-exports purple-gfx)
- give the window code submodules
- redo the file layout from scratch

## Decisions

| Topic | Decision |
|---|---|
| Scene model | **Hybrid on one arena**: retained subtrees (handles, dirty bits, exact damage) and immediate layers (rebuilt when drawn, kept as-is otherwise, with `cached`/`keyed` memos). An immediate layer is a group whose children are replaced in bulk; both share one arena, one dirty/damage path and one renderer |
| Window state | **Typed state** replaces `Vars` (`ctx[var]`): `WindowSetup<S>`, listeners get `&mut S` |
| Canvas | Renders **Scenes only**; no `fill`/`stroke`/`text` on Canvas |
| Crates | `purple-gfx/`, `purple-app/` and `purple-macros/` at the repo root, under a virtual workspace `Cargo.toml`. purple-app re-exports all of purple-gfx, so apps depend on purple-app alone; headless users depend on purple-gfx and never build winit. There is no `purple` facade crate: `purple = { package = "purple-app" }` gives the old name, and the macros find the crate under whatever name it has (`proc-macro-crate`) |
| Traits vs closures | Keep closures for events. Scene nodes are an `enum` plus `Custom(Box<dyn Draw>)` |

## Notes from the discussion

### Traits and performance
- A boxed listener (`Box<dyn FnMut>`) costs one indirect call per event, nanoseconds next to a vello render. A `trait App` wouldn't make purple measurably faster.
- The real overhead was `Vars`: every access does a type-erased lookup plus a downcast, and `#[purple::window]` is ~860 lines of macro rewriting `let mut` locals. Typed state removes both.
- Rust needs `S` known before listener bodies are type-checked, so it comes from a function signature (`fn my_window(w: &mut WindowSetup<State>) -> State`) or an annotation on `w`.

### Immediate vs retained performance
- GPU work is identical: vello_gpu re-records the whole scene every render in both models. The difference is CPU only.
- Everything changes every frame (games): immediate wins slightly, because retained adds handle lookups and dirty propagation.
- Typical mix of static and animated content: a tie, as long as both cache text shaping, path flattening and layer textures.
- Huge, mostly static content (100k nodes): retained wins, because dirty bits need no hashing.
- Immediate mode's selling point is that you can't forget a node. Its matching risk is a forgotten memo dependency. `cached(deps, fn)` takes a **non-capturing `fn` pointer**, so everything it draws must come through `deps` and the cache can't go stale.
- Damage for UI apps needs exact change tracking, which retained gives for free. Hence the hybrid.

### Why keep retained if immediate layers persist
- An immediate layer that isn't drawn keeps last frame's output, so "nothing changed" is free in both models. Retained earns its keep when *one thing in a lot of content* changes.
- **Cost proportional to the change:** retained mutates one node and reports old ∪ new bounds. Immediate must re-emit the whole layer, then hash keyed/cached groups (or damage the whole layer if unkeyed).
- **Stable identity:** `NodeId` survives across frames, so hit results, focus, hover, animations and a future accessibility tree can point at a node. Call site + key breaks quietly with unkeyed loops or skipped branches.
- **Fits the UI library:** it already has a widget tree that maps 1:1 to nodes. Without retained it would need its own reconciler.
- **Unification:** many small persistent immediate layers already behave like retained nodes with wholesale content swaps. So both are built on the same arena and dirty bits: `draw(layer)` = "replace this group's children and mark it `STRUCTURE` dirty". Hashing exists only for `keyed`/`cached` groups.

## Plan

### 1. File structure

```
Cargo.toml                    virtual workspace (members below + purple-app/examples/web)
purple-gfx/
    Cargo.toml  build.rs (WESL effect API)  examples/headless.rs  tests/  assets/
    src/
      lib.rs  prelude.rs  error.rs
      math/          point, vec2, size (was dimensions), bbox, affine, angle
      color/         color.rs, paint.rs (Paint, Gradient), image_options.rs
      gpu/           device.rs (Gpu, GpuOptions; was context.rs), texture.rs (moved from canvas),
                     pool.rs, readback.rs, bindings.rs
      scene/         mod.rs (Scene), node.rs, arena.rs, handle.rs (NodeId<K>), retained.rs,
                     immediate.rs (Builder, cached, keyed), cache.rs, damage.rs (Region), hit.rs,
                     shape.rs (was shapes/)
      render/        compile.rs (tree → passes), pass.rs, vello.rs, tiles.rs, layer_cache.rs
      canvas/        canvas.rs (sized persistent target), pixels.rs
      shader/        effect.rs, params.rs, custom_pass.rs, wgsl/{effect_api,effect_entry}.wgsl
      text/          fonts.rs, style.rs, layout.rs, layout_cache.rs
purple-app/
    Cargo.toml  build.rs (`threaded` cfg, present.wesl)  examples/ (incl. web/)  tests/
    src/
      lib.rs         re-exports purple-gfx's modules at the root, + prelude
      __private.rs   (was macro_support.rs)
      …              see §2
purple-macros/
    src/ lib.rs  paths.rs  application.rs  window.rs  shader_params.rs
docs/
```

- Dependencies flow one way: `math, color → gpu → text → scene → render → canvas` (purple-gfx) `→` purple-app. purple-gfx doesn't depend on winit.
- What purple-app needs from purple-gfx's internals (surface creation, `configure_surface`, `present`, `flush_then`, the WebGL canvas hand-off) is `#[doc(hidden)] pub`, marked "for purple-app's windows; not public API". Keep that list short.
- `wgpu`, `crosslog`, the `default-font`/`wesl`/`image` features: owned by purple-gfx, re-exported or forwarded by purple-app. `threads` and `macros` (window macros) belong to purple-app; purple-gfx has its own `macros` for `#[derive(ShaderParams)]`.
- No top-level `shaders/`: each shader file lives next to the code that includes it.
- Examples and tests live in the crate they exercise: headless/canvas/text/effect/ShaderParams tests and `headless.rs` in purple-gfx; window examples, `smoke`, `resize`, `effects` (it opens a window) and `window_macro` in purple-app.

### 2. purple-app's modules (was `window/`)

```
purple-app/src/
  lib.rs        docs + re-exports
  app.rs        Purple::run, AppContext, UserEvent
  runner/       mod.rs, inline.rs, threaded.rs
  window/       mod.rs (WindowId, WindowRef), config.rs, native.rs (OS window + surface),
                state.rs (resize rules stay), present.rs + present.wesl, web.rs
  events/       mod.rs (WindowEvents, was on.rs), listeners.rs, message.rs
  input/        mod.rs (Input, ButtonState), types.rs (was event.rs), keys.rs, convert.rs
  pacing.rs  shared.rs  state.rs (typed window state)
```

### 3. Hybrid `Scene` (purple-gfx; `purple_app::scene` too)

A Scene has no size and no pixels. Coordinates are scene units (f64), and bounds come from content. Internally it is one arena (`Vec<Slot>` with generations; freed slots are reused), shared by retained and immediate nodes: an immediate layer is an ordinary group node, and its children are ordinary arena nodes.

**Retained subtree** (UI library):
```rust
let ui = scene.retained(scene.root());
let button = scene.add(ui, Shape::fill(rounded_rect(..), GREY)); // NodeId<Shape>, Copy
scene[button].paint = BLUE.into();     // marks dirty → damage
scene.remove(button);
```
- `NodeId<K>` = index + generation + kind tag. Indexing with a stale handle panics, and `get` returns `None`.
- `IndexMut` marks the node dirty and propagates a "subtree changed" bit to the root. Kinds of change: `TRANSFORM`, `CONTENT`, `STRUCTURE`.

**Immediate layer** (games):
```rust
let game = scene.immediate(scene.root());
w.on.frame += |s, ctx| {
    let mut g = ctx.scene.draw(s.game);                    // clears the layer's children
    g.fill(&circle(s.pos.x, s.pos.y, 20.0), RED);
    g.cached(&s.level, |g, level| draw_level(g, level));   // fn pointer: can't go stale
    for e in &s.enemies { g.keyed(e.id, |g| draw_enemy(g, e)); }
};
```
- `draw(layer)` frees the layer's previous children back to the arena, the builder appends new ones, and the layer is marked `STRUCTURE` dirty. There is no separate immediate storage or renderer path.
- A layer that isn't drawn this frame keeps its children and caches untouched and reports no damage.
- Within a build, anything not emitted is gone. **Cache eviction is per rebuild of that layer, not per frame:** when a `draw(layer)` builder finishes, that layer's `cached`/`keyed` entries not used in that build are dropped. Skipping a layer's `draw` for a frame (or many) never evicts its memos, so the next rebuild still hits.
- Group identity = call site (`#[track_caller]`) + optional key.
- Text layouts and flattened paths are cached by content hash in both modes.

**Mixing:** both kinds are nodes in one tree (a retained HUD over an immediate world, or an immediate game view inside a UI). A group is a layer: transform, opacity, clip, blend, effects, cache, visible.

**Hit testing:** `scene.hit(point)` walks front to back using cached bounds. Immediate layers use the last built frame.

### 4. Damage tracking

- `Region` = a few device-space rects, merged into their bounding box past ~16.
- Retained nodes report old bounds ∪ new bounds for each change (adds, removes and effect margins included).
- Both kinds go through the same dirty bits → region pass. A rebuilt immediate layer is `STRUCTURE` dirty; within it, keyed or cached groups compare a hash of their output and bounds with the layer's previous build (not "last frame") and only differing groups contribute damage. Unkeyed content in a rebuilt layer damages the whole layer. A layer that wasn't rebuilt contributes nothing.
- `scene.invalidate(rect)` adds damage by hand. A change of view or canvas size damages everything.
- `canvas.render(&scene) -> Region`. `scene.damage(view)` previews it, so the UI library can skip requesting a frame (`Redraw::OnDemand`).
- **Partial redraw:** the Canvas keeps its pixels between renders. purple skips nodes outside the damage, clears the damaged rects and renders clipped to them. Effect layers re-run only when they intersect the damage.
- The backbuffer is still copied to the surface in full every frame: swapchain images aren't preserved, and wgpu has no partial present.
- Under `Redraw::Continuous` damage collection is skipped, so games pay nothing for it.

### 5. Canvas

- `Canvas { size, texture, view: Affine (scene units → pixels, includes DPI), clear }`. `render(&scene) -> Region`, `render_full`.
- Its output is a `Texture`, which a Scene can show through an `Image` node.
- A window owns `ctx.scene` + a backbuffer Canvas, and renders the scene after the `frame` listeners run.

### 6. Layer shaders, and Scenes too big for a texture

- A group with no effects, no cache and plain blend is flattened into its parent's encoding.
- A group with effects becomes an offscreen pass: device bounds + effect margin, **clipped to viewport (∩ damage) + margin**, with a texture from `gpu/pool.rs`. Its effects ping-pong between pool textures, then it is composited back. Nested groups resolve inside-out.
- Effects declare `Reach::Local(margin)` or `Reach::Global`. New built-in uniforms: `scale`, `layer_origin`.
- **Too big:** because of viewport clipping, a layer is never bigger than canvas + margin.
  - A canvas larger than `max_texture_dimension_2d` (or vello's u16 limit) is tiled, with overlap equal to the `Local` margins.
  - A `Global` effect on a layer that can't fit renders at reduced resolution, with one warning.
  - A cached layer caches at full bounds within a budget, otherwise viewport-clipped.

### Implementation order

1. ✅ Move files into the new layout with no behaviour change; tests stay green.
2. ✅ Scene arena, node enum, retained API; flattening renderer via vello_gpu; Canvas renders Scenes; windows render `ctx.scene`.
3. ✅ Immediate layers on the same arena: builder that replaces a group's children, call-site + key identity, `cached` fn-pointer memos with per-rebuild eviction, text/path caches.
4. ✅ Damage: one dirty → region pass for both kinds, keyed/cached hash diffing against the previous build, partial redraw.
5. ✅ Layer effects, texture pool, `Reach`.
6. ✅ Tiling, the `Global` fallback, layer caching.
7. ✅ Typed window state, macros, examples and docs (one game example using immediate layers, one UI example using retained + damage + `OnDemand`).

### Verification

- `nice cargo test -j 4 --workspace --exclude purple-web-example --all-features`: scene → pixels golden tests, plus damage tests:
  - changing one retained node returns the expected region and leaves pixels outside it untouched
  - an unchanged keyed group reports no damage
  - an immediate layer that isn't drawn for N frames reports no damage, and its next rebuild hits every unchanged `cached`/`keyed` memo (no eviction across skipped frames)
  - rebuilding an immediate layer reuses freed arena slots (arena size stays flat over many rebuilds)
  - partial redraw matches a full redraw
  - a layer larger than the max texture size, and a tiled export
- `PURPLE_EXIT_AFTER_FRAMES=600 cargo run -p purple-app --example resize -- --auto` → 0 mismatched frames.
- `cargo run -p purple-app --example smoke` all PASS; `cargo clippy -p purple-web-example --target wasm32-unknown-unknown` is clean.

## Current state of the tree

Step 7 is done (not committed yet). Tests, clippy (native, `--no-default-features`, wasm), docs and doc tests, `smoke` (all PASS, threaded and with `--no-default-features`), the resize check (600 frames, 0 mismatched), and `application`, `windows`, `effects`, `game` and `ui` pass. What it did:
- **Typed state replaces `Vars`.** `WindowSetup<'a, S = ()>`, `WindowContext<'a, S = ()>` and `WindowEvents<S = ()>` are generic over the window's state. The initializer returns it (`create_window<S>(config, impl FnOnce(&mut WindowSetup<S>) -> S)`), and every listener gets it first, separately from the context: `|s, ctx, key| …`, so both borrow at once. `S` is named in the initializer's signature (`fn game(w: &mut WindowSetup<Game>) -> Game`, or `|w: &mut WindowSetup<Game>|`); a stateless `|w| { … }` infers `()` with no annotation (checked by `tests/window_state.rs`). State needn't be `Send`; listeners can still own captured values
- `purple-app/src/state.rs`: `Typed<S>` (state + events) behind the object-safe `Listeners` trait, fired with a `Fire` enum and `Parts` (everything a context needs but the events), so `WindowState` and the runners stay non-generic. `state::erase` turns a typed initializer into `FnOnce(Setup) -> Box<dyn Listeners>` (the threaded runner's `Init`). Panics are caught per event, after the listeners are put back
- Messages: `MessageEvent<S, T>`, stored type-erased per message type (`ErasedMessage<S>`) and fired by the payload's `TypeId`; `Envelope`'s per-type `deliver` fn pointer is gone (`Command::Send` carries the payload)
- `listener_signature!` takes the state type parameter; `Event::append` added
- **Macros:** `#[purple::window]` (the ~860-line `let mut` rewriter, `purple-macros/src/window.rs`) is removed, as planned: typed state does its job without rewriting. `#[purple::application]` now takes `fn game(w: &mut WindowSetup<State>) -> State` and leaves it as written; `#[purple::main]` is unchanged. `macro_support.rs` is now `__private.rs`; syn no longer needs `visit`/`visit-mut`
- **Examples:** all ported (`application`, `windows`, `effects`, `resize`, `smoke`, the web demo, whose greyscale is now a group effect toggled on its layer). New `game` (an immediate layer: `cached` starfield per window size, `keyed` comets with a `cached` rock inside, a retained HUD, P adds a dimming effect to the un-rebuilt world, so its kept layer is reused: ~195 fps paused vs ~53 playing in a debug build) and `ui` (retained buttons under `Redraw::OnDemand`; hover/click change one or two nodes; the status line shows `pending_damage` — checked with xdotool: hovering a button redraws 9% of the window, a move that changes nothing redraws nothing)
- README rewritten for the scene API, typed state and the crates; CI runs `window_state` instead of `window_macro` and skips the GPU-needing layer unit tests in the no-GPU job
- Not done: `scene.hit(point)` (the UI example hit-tests its own rects) and `Custom(Box<dyn Draw>)` nodes from §3; `docs-old/` still describes the old API

Step 6 is done (committed as `76da89b`). Tests, clippy (native, `--no-default-features`, wasm), docs, `smoke` (all PASS), the resize check (600 frames, 0 mismatched), `application`, `windows` and `effects` (also with the group effect on) pass. What it did, and where it differs from the sketch above:
- **Layer caching** (`render/layers.rs`, `LayerState` per canvas: pool, cache, scratch encoding). A layer is kept with its group's slot generation, subtree version, content → canvas transform, area and resolution; the next render reuses it if all match, so an unchanged blurred panel costs one image draw. Kept layers cover their content + margin ∩ (what can be seen + margin), not just the damage, so partial renders can reuse them. A layer re-rendered in two renders in a row is "changing": it then covers only what the render needs and isn't kept, until a render needs all of it again (a blinking cursor in a blurred panel re-renders just around the cursor). Layers unused for 60 renders are dropped; textures go back to the pool. Another scene drops everything
- In immediate layers an effect group is a new node every build, so it's kept only across renders without a rebuild, or inside a `cached` block (which moves the same node into the new build)
- Texture pixels the scene can't see: `Scene::invalidate(rect)` now also drops kept layers it overlaps and adds their whole rect to the damage (a separate invalidation list, kept even with damage tracking off, at most 256, with a floor). New `Scene::touch(id)` marks a node changed without changing it, the precise way (margins and caches follow the version stamps)
- **Reduced resolution:** a layer bigger than the max texture side renders at `max / side` and is scaled back up (bilinear); one warning per canvas (`crosslog::warn!`). New effect built-in `resolution()` (texture pixels per canvas pixel, in the old pad slot); `scale()` includes it; a pixel's canvas position is `layer_origin() + pixel / resolution()`. A layer that doesn't fit first falls back to just what the render needs at full resolution, then to reduced resolution
- **Tiling is `Canvas::export(&scene, width, height) -> PixelBuffer`** (async), not a tiled canvas: a canvas's texture is what windows and `Image` nodes show, so it stays one texture. Export renders the image tile by tile through the canvas, with the tile's offset applied after the view (`render::encode` takes a `to_target` transform; the encoder's `origin` became `to_target`, which also carries layer resolution). Effect layers are computed in image pixels, with the whole image as what can be seen, so a local layer is cut to the tile + its margin (the overlap) and a global layer covers the whole image once and is reused from the cache for every tile. Uses the canvas's view and background (transparent if none); the canvas shows the last tile afterwards
- Tests: kept layers survive unseen texture changes until `touch`/`invalidate` (whose damage is the layer); moved, changed and re-viewed layers re-render; a tiled export (64×48 tiles, local and global effects, strokes) matches one 200×150 render; in-crate: changing layers stop being kept and come back, idle layers are dropped, a too-big global layer renders at half resolution and warns
- Not done: no memory budget beyond idle eviction (a kept outer layer and its kept inner layers both hold textures); layers aren't kept beyond what can be seen (scrolling re-renders the newly visible part); a stale kept layer is re-rendered whole, never patched

Step 5 is done (committed as `965caae`). Tests, clippy (native, `--no-default-features`, wasm), docs, `smoke` (all PASS), the resize check (600 frames, 0 mismatched), `application`, `windows` and `effects` pass. What it did:
- `Group::with_effect(&effect, &params)` / `group.effects: Vec<LayerEffect>` (`LayerEffect::new`, `set_params`). Effects on a group run in order; the group hash includes effect ids and params, so immediate layers see param changes as damage
- `Effect::with_reach(Reach::Local(px) | Reach::Global)`, default `Local(0)`. A group's margin is the sum of its effects' reaches (infinite if any is global)
- `render/layers.rs`: before the main encoding, `render_layers` walks the tree and renders each visible effect group, innermost first, into a pool texture. Its area is the content's device bounds (inner effect groups' margins included) + margin, intersected with (redrawn area + margin), rounded out and clamped to the max texture size and vello's u16. A `Global` group covers everything visible (the canvas, or its parent layer's area). Content is drawn with vello (cleared transparent), effects ping-pong between two pool textures, and each render is submitted before the next (vello needs that). The main encoding then draws the result as an image at the area's corner, inside a vello layer for the group's clip, opacity and blend
- New effect built-ins: `layer_origin()` (the layer texture's top-left on the canvas, so effects can work in canvas pixels) and `scale()` (sqrt of |det| of the group's device transform). `Effect::encode` now makes fresh uniform buffers per call, since one effect can run several times in a submission
- `gpu/pool.rs`: `TexturePool` per canvas. Sizes are rounded up to 128 so near sizes share textures; a texture unused for 120 renders is dropped
- Damage: changes inside effect groups spread by the margins above them (and nested inside the changed subtree), in device pixels, for both the retained log/walk and immediate-layer records (`open_margin` while building, stored with `cached` entries). Anything under a `Global` effect makes the damage `None` (full redraw). A layer error doesn't stop the render; it's returned afterwards
- Tests (`tests/layer_effects.rs`): an effect touches only its group; nested effects run innermost first; chained effects; `Reach` sizes the layer (`Local(0)`, `Local(5)`, `Global`); `layer_origin`/`scale`; clip and opacity apply to the result; retained and immediate damage spread by reach, global → `None`; partial redraws with nested effect groups match full redraws pixel for pixel
- The `effects` example's greyscale is now a group effect on the circles (the ripple stays a canvas effect)
- Not done (step 6): tiling canvases past the max texture size, reduced-resolution `Global` layers that don't fit, caching layer textures between renders (each render re-renders every effect layer that reaches the redrawn area)

Step 4 is done (committed as `2125984`). Tests, clippy (native, `--no-default-features`, wasm), docs, `smoke` (all PASS), the resize check (600 frames, 0 mismatched), `application`, `windows` and `effects` pass. What it did:
- `scene/damage.rs`: `Region` (device-space rects rounded out to whole pixels; overlapping ones merge, past 16 they collapse into the bounding box): `full`, `add`, `union`, `clip`, `rects`, `bounds`, `intersects`, `area`, `covers`
- **Retained damage = a log of old bounds plus the version stamps.** Before a change (`get_mut`/`IndexMut`, `remove`, `clear`, `move_to`) the scene logs the node's current scene-space bounds with the change's version. `scene.damage_since(version, view) -> Option<Region>` unions the logged rects newer than `version` with the *current* bounds of every node stamped `changed` after it (a walk that skips unchanged subtrees, so the cost follows the change). This keeps the step 2 property that rendering takes `&Scene` and several canvases can each ask for damage since their own last render. `move_to` now stamps the moved node itself
- Bounds: `Node::leaf_bounds` (shape bbox padded by half the stroke width × miter limit; text box padded by a quarter of its height; image rect), groups union their children, intersected with their clip; hidden groups have none. One pixel of slack is added in device space
- The log holds at most 4096 entries; trimming the oldest half raises a floor, and damage since a version below it is `None` (full redraw). `set_damage_tracking(false)` makes changes log nothing and builders hash nothing (games pay nothing); turning it back on raises the floor. `scene.invalidate(rect)` adds damage by hand (e.g. new texture pixels)
- **Immediate damage:** each `keyed` or `cached` group, and the layer's loose content (record id 0), gets a record per build: a hash of what it drew (`Node::hash_into`: geometry, paint, style, transforms; text by layout `Arc` pointer, so cached layouts compare equal; images by texture id) and its bounds, in layer coordinates. When the builder drops, records are compared with the previous build: equal → nothing; different → old ∪ new bounds; vanished → old; new → new. Contents of a `cached` group roll into its record (no nested records), so a hit reuses its stored hash and bounds. `draw(layer)` no longer stamps the layer `changed` (only `subtree`), so the damage walk doesn't take its new contents as all-new; the builder logs its own rects through the layer's scene transform
- `Canvas::render(&scene) -> Region`, `render_full`, `pending_damage(&scene)`. The canvas remembers its last render (a `Weak` of the scene's token, the version, the view and its draw count). Same scene and view and nothing else drew → `damage_since`, clipped; otherwise full. Empty damage → nothing is sent to the GPU. A partial render clears just the damaged rects (`ClearSettings::Rects`), clips the encoding to them (`push_clip_path`) and skips leaves outside them. No background (draw-over mode) is always full
- Windows turn damage tracking on unless `Redraw::Continuous`, and follow `set_redraw`. The surface still gets the whole backbuffer every frame
- Tests: `Region` merging; damage of changes, adds/removes, group changes through the view, unchanged keyed/cached groups (none), a moved keyed group (only it), vanished groups, an undrawn layer (none), a moved layer (old ∪ new), unknown damage (tracking off, trimmed log); on the GPU, partial redraw equals a full redraw pixel for pixel, pixels outside the damage are kept (shown with texture pixels the scene can't see, then `invalidate`), and every reason for a full redraw
- Not done: groups aren't culled as a whole in partial renders (only leaves, since group bounds would need a walk); effect margins came with step 5


Step 1 is committed (`73dafbf`, version 0.1.2).

Step 3 is done (committed with step 2 as `ebe8e77`). Tests, clippy (native, `--no-default-features`, wasm), docs, `smoke` (all PASS), the resize check (600 frames, 0 mismatched), `application`, `windows` and `effects` pass. What it did:
- `scene/immediate.rs`: `scene.immediate(parent) -> Layer` (a `Copy` handle; `layer.group()` is its `NodeId<Group>`, and `scene[layer]` is the group). `scene.draw(layer) -> Builder`: it detaches the layer's children, the builder appends new ones, and dropping it frees whatever of the old build wasn't reused. One version bump per build (the layer is stamped changed), not one per node
- `Builder`: `add(node)`, `fill`, `stroke`, `text(str, style, transform) -> size`, `draw_text(layout, transform)`, `image`/`image_with`, `group(Group, f)`, `transformed(affine, f)`, `keyed(key, f)`, `cached(&deps, fn)`, `fonts()`
- Identity = hash of (enclosing keyed/cached identity, `#[track_caller]` call site, key) plus an occurrence count within the build, so unkeyed loops still get distinct identities by position. `cached` stores the deps' hash (`D: Hash + ?Sized`, std `DefaultHasher`) and, on a hit, *moves* the old group (subtree and all) into the new build. Nested caches inside a reused group survive because their nodes are still alive; an entry is evicted when it wasn't used in the build and its node was freed with the old build. Per-rebuild eviction, never per frame: an undrawn layer keeps everything
- `keyed` groups are always rebuilt; for now they only scope the identities of `cached` calls inside them. Step 4 compares their output with the previous build for damage
- Text: `TextLayout` now wraps an `Arc` (cheap clones); each layer caches layouts by (text, style) hash and evicts per build (`TextStyle::hash_into`, `text/style.rs` split out of `layout.rs`). No path cache: vello_gpu flattens every render and has no API to keep flattened paths, and kurbo shape → `BezPath` is cheap. Revisit if profiling says so
- Scenes have optional `Fonts` (`Scene::with_fonts`, `Gpu::create_scene`); window scenes get the GPU's. `Builder::text` panics without fonts, with a message saying how to get them
- `Paint::Gradient` and `PathStyle::Stroke` are boxed, so a `Node` (arena slot) is at most 160 bytes, down from ~320 (`nodes_stay_small` test)
- `effects`, `resize`, `windows`' shapes window, the web demo and the `window_macro` test draw through immediate layers; `application` and the `pixels` window stay retained

Step 2 is done (committed as `ebe8e77`). Every test, clippy (native, `--no-default-features`, wasm), docs, `smoke` (all PASS) and the resize check (600 frames, 0 mismatched) pass; `application`, `windows`, `effects` and `headless` run. What it did, and where it differs from the sketch above:
- `scene/arena.rs` (slots + generations + free list), `handle.rs` (`NodeId<K = Node>`, `erase()`), `node.rs` (`Node` enum: `Group`, `Path`, `Text`, `Image`; sealed `Kind` trait for typed indexing), `mod.rs` (`Scene`: `root`, `add`, `insert`, `group`, `remove`, `clear`, `move_to`, `get`/`get_mut`, `Index`/`IndexMut`, `children`, `parent`, `len`, `capacity`, `version`, `changed_since`)
- The leaf for shapes is **`Path`** (`Path::fill(&shape, paint)`, `Path::stroke(&shape, paint, stroke)`), not `Shape`: kurbo's `Shape` trait already has that name in the prelude. Rectangles stay rectangles (`Geometry::Rect`) for vello's fast path
- `scene.group(parent)` instead of `scene.retained(parent)`: in step 2 every group is retained; step 3 adds `scene.immediate(parent)`
- Change tracking is **versions, not dirty bits**: every change bumps `scene.version()` and stamps the node (`changed`) and its ancestors (`subtree`). Nothing has to be cleared after a render, so several canvases can render one `&Scene` and each compare against the version it last drew. Step 4's damage pass can use the same stamps (`changed_since`), plus old bounds
- `Custom(Box<dyn Draw>)` isn't there yet; it fits naturally once step 3's builder exists (a custom node draws through the same builder)
- `render/vello.rs` flattens the whole tree into the canvas's vello scene every render; a group needs a vello layer only for opacity < 1, a clip or a non-normal blend
- `Canvas` has no drawing calls left: `render(&scene)`, `set_background(Option<Color>)` (what a render starts from; `None` draws over the pixels), `set_view(Affine)`, `clear(color)` (now, a plain clear pass; `resize` uses it too), effects, `custom_pass`, `read_pixels(&self)`, and `draw_count()` (bumped by anything that changes the pixels)
- Windows: `w.scene` / `ctx.scene` and `w.canvas` on `WindowSetup`. After `frame`, the window renders its scene unless a `frame` listener drew into `ctx.canvas` itself (its `draw_count` moved: e.g. render + effects), or the canvas already shows this scene version with the same background and view (so an idle `OnDemand` window doesn't re-render). `Canvas::render_then` replaces `flush_then`
- Examples that animate everything rebuild the scene each frame (`scene.clear(root)` then `add`), which is what step 3's immediate layers make cheap and tidy; `application` and the web example's second window keep retained nodes and change them
- `examples/effects.rs` finds its shaders through `CARGO_MANIFEST_DIR`, so it runs from the repo root too

Step 1 notes follow.

Step 1 is done. The tree builds; every test, clippy (native, `--no-default-features`, wasm), docs, `smoke` and the resize check pass. (Committed as `73dafbf`.)

What step 1 did:
- root virtual workspace `Cargo.toml`; crates `purple-gfx/`, `purple-app/`, `purple-macros/`
- purple-gfx: `prim/` → `math/` (+ `size.rs`, was `dimensions.rs`) and `color/` (`color.rs`, `paint.rs`, `image_options.rs`); `canvas/texture.rs` → `gpu/texture.rs`; `gpu/context.rs` → `gpu/device.rs`; `shapes/` → `scene/shape.rs`; `prelude.rs` on its own
- purple-app: `window/` split into `app.rs`, `runner/`, `window/` (+ `native.rs` out of `state.rs`), `events/` (+ `message.rs` out of `on.rs`), `input/` (`event.rs` → `types.rs`); `pacing.rs`, `shared.rs`, `vars.rs` at the root. Public types are re-exported at the crate root and in the prelude; the macros use root paths (`#purple::AppContext`, `#purple::WindowConfig`)
- shaders next to their code: `purple-gfx/src/shader/wgsl/`, `purple-app/src/window/present.wesl`
- macros resolve the crate path with `proc-macro-crate` (`purple-macros/src/paths.rs`); docs, examples, tests, CI and `.claude/launch.json` updated

Bug found while verifying step 1 (it predates the rewrite): with windows on their own threads, exiting could hang. Every window thread dropped its surface at once, and wgpu's surface drop calls `vkDeviceWaitIdle`, which deadlocked in the NVIDIA driver on Wayland (about 1 run of `smoke` in 5–8). Fix: `Gpu::drop_surface` drops it under the submit lock, like `configure_surface` and `present`; `WindowState` holds its surface in `ManuallyDrop` and drops it that way. 25 runs under gdb, no hang. One of those runs had 1 mismatched resize frame out of 434 (the resize check itself: 0 of 617); watch for it.

Threaded resizing (2026-12-03): the event loop's thread is now the **size authority**. `window/size.rs` holds each window's `WindowSize` record, written only there (on `Resized`, and after it applies a window setting itself: title, size, min size, fullscreen, decorations, resizable, via `size::apply_platform`). Windows read only the record, never `inner_size()`, which winit changes inside its own dispatch, so a window thread could see it change mid-frame. The main thread queues at most one `Resized`/`Redraw` per window (`Pending` in `runner/threaded.rs`), which removed a backlog that made a Wayland drag lag about 1 s and held up `Close`. `ctx.window_size()` is now the size the current callback was set up for. Both runners use the same record. Verified: XWayland `xdotool` storm, threaded at most 2 resizes per frame with 0 mismatched (before: 515 queued, 84 mismatched); exit about 0.1 s.

No squashing (2026-12-03): right before acquiring a frame, `WindowState::present` fits the surface to the latest recorded size without resizing the canvas, and `present.wesl` draws the canvas 1:1 at the top-left with opaque black outside it (it used to clamp, smearing the edge pixels). So a frame drawn at a size that has since changed is cropped or bordered in black, never scaled by the compositor; the next frame resizes the canvas. `resized` fires when the canvas changes size.

Superseded once synchronized resize landed (below): `present` now fits the surface to the canvas, so each frame is shown at the size it was drawn for and the window takes that size with it. The content always fills the window; at low frame rates the window lags the mouse by one frame's draw time instead of showing the previous frame's content with a black edge. `ctx.window_size()` is the size the canvas was fitted to (`frame_size`). The black-outside shader stays as a safety net.

Synchronized resize (2026-12-03): the one-frame delay and the slight squash were caused by winit 0.30 and sctk, not purple. sctk acks each configure as soon as it arrives, and winit sets the window geometry and viewport right away, so the compositor shows an old-size frame for the new size, stretched. The workspace patches both crates (`purple-winit/`, see `purple-winit/PATCHES.md`, through `[patch.crates-io]`) so the ack, geometry, viewport and decorations are sent with the first buffer drawn at the new size. purple turns this on per window (`set_synchronized_resize`) and calls `pre_present_notify_for_size` in `present` (`window/native.rs`, `cfg(free_unix)`). Downstream crates get stock winit unless they copy the patch.

Left as-is on purpose (no behaviour change in step 1), picked up later:
- the type is still `Dimensions` (file is `size.rs`); `text/` isn't split into `style.rs`/`layout_cache.rs` yet (step 3); `gpu/pool.rs` and `bindings.rs` come with step 5
- `app.rs` also holds the runner's shared state (`AppState`, `Command`, `Setting`); `window/mod.rs` holds `WindowSetup`/`WindowContext`; `vars.rs` stays until typed state (step 7)
- purple-macros' files keep their names (`app.rs`, `params.rs`)

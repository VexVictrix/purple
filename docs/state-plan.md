# Typed application state and inferred window state

Each app owns one value of type `A`. Each call that opens a window constructs a fresh window state. In a macro-defined window, every generated field requires an explicit `#[state]` binding.

```rust
#[purple::window]
fn counter(w: &mut WindowSetup) {
    #[state]
    let mut clicks = 0u64;

    w.on.mouse_down += |_, _button| clicks += 1;
    w.on.key_down += |_, key| {
        if key.key == Key::Escape {
            clicks = 0;
        }
    };
}
```

1. **Thread app state through the runtime.** Add `Purple::run_with_state(state, init)` and expose `&A` through `app.state()` and `ctx.app().state()`. Default the app-state type to `()` for existing callers. Share ownership across native window threads and require `A: Send + Sync` there. Inline runners can accept thread-local types. Callers choose synchronization per mutable field, such as an atomic counter or `Shared<T>`.
2. **Support an inferred initializer.** In `purple-app`, let an initializer construct its state and register typed listeners on the owning window thread. Hide the concrete type after pairing the state with its listeners. Reuse the existing dispatch path for handwritten and generated state.
3. **Expand marked bindings into fields.** In `purple-macros`, have `#[purple::window]` consume top-level `#[state] let` bindings and generate a private struct with one inferred type parameter per field. Evaluate initializers once in source order. Rewrite references in registered listeners to direct field access, preserving shadowing and ordinary captures of unmarked locals. Support both mutable and immutable bindings and diagnose unsupported patterns at the marker.
4. **Verify behavior and cost.** Test two listeners sharing one field and two windows with independent local counts and one shared app total. Compile examples with inferred closure-valued fields, shadowed names, and non-`Send` window state. Check threaded, inline, and web builds. Compare optimized code for a generated counter increment with its handwritten equivalent. Both should compile to direct field access without a lookup, downcast, or per-field allocation.


## API and examples

- `Purple::run_with_state(value, init)` owns the application value.
  `Purple::run_with_state_and_options(value, options, init)` also sets GPU options.
- Open a `#[purple::window]` initializer with `app.create_window_inferred(config, init)`.
  Open a handwritten initializer with `app.create_window(config, init)`. Its state
  is the value returned by `init` and passed to each listener as `&mut S`.
- `WindowSetup<S, A>` and `WindowContext<S, A>` carry the app type alongside
  the window state type. Use `WindowSetup<(), A>` in a macro-defined initializer.
- The [windows example](../crates/purple-app/examples/windows.rs) uses shared
  app state with both styles of window initializer. The
  [smoke example](../crates/purple-app/examples/smoke.rs) checks two listeners
  sharing one field and two windows contributing independently to the app total.

//! Procedural macros for purple. Use them through purple (its default
//! `macros` feature re-exports them): `#[purple::main]`,
//! `#[purple::application]` and `#[derive(ShaderParams)]`.

mod app;
mod params;
mod paths;
mod window;

use proc_macro::TokenStream;

/// The app's entry point, on native and the web.
///
/// ```ignore
/// #[purple::main]
/// fn main(app: &AppContext) -> purple::Result<()> {
///     app.create_window(WindowConfig::new().with_title("Game"), game)?;
///     Ok(())
/// }
/// ```
///
/// The function takes `&AppContext` and returns nothing or a `Result`. It
/// runs once the GPU is ready; an error from it (or from starting up) stops
/// the app and is printed (exit code 1) or, on the web, logged to the
/// console. Logging is set up, and on the web panics are logged too.
///
/// Name it `main` in a binary. Under any other name (e.g. `start` in a
/// library built with wasm-pack) it becomes the web's start function.
///
/// Argument: `gpu = expr` for the [`GpuOptions`](https://docs.rs/purple) to use.
#[proc_macro_attribute]
pub fn main(attr: TokenStream, item: TokenStream) -> TokenStream {
	app::expand_main(attr.into(), item.into()).into()
}

/// A whole app with one window: makes a window initializer the program.
///
/// ```ignore
/// fn window_conf() -> WindowConfig {
///     WindowConfig::new().with_title("Game").with_size(800, 600)
/// }
///
/// struct Game { hits: u32 }
///
/// #[purple::application(window_conf)]
/// fn game(w: &mut WindowSetup<Game>) -> Game {
///     w.on.mouse_down += |s, ctx, _| s.hits += 1;
///     w.on.frame += |s, ctx| { /* … */ };
///     Game { hits: 0 }
/// }
/// ```
///
/// The initializer stays an ordinary function; a `main` is generated that
/// opens one window with it (more can be opened from it with
/// `w.app().create_window(…)`).
///
/// The argument says how the window is configured, like macroquad's
/// `#[macroquad::main]`: a function returning a `WindowConfig`
/// (`#[purple::application(window_conf)]`), a title string
/// (`#[purple::application("Game")]`), or nothing for the defaults. For
/// GPU options, write the `main` yourself with [`macro@main`].
#[proc_macro_attribute]
pub fn application(attr: TokenStream, item: TokenStream) -> TokenStream {
	app::expand_application(attr.into(), item.into()).into()
}

/// Define a window whose listeners share inferred state.
///
/// Open it with `app.create_window_inferred(config, initializer)`.
/// Mark top-level `let` bindings with `#[state]` to use them in listeners.
/// Listener parameters start with the context, followed by any event arguments.
///
/// ```ignore
/// #[purple::window]
/// fn counter(w: &mut WindowSetup) {
///     #[state]
///     let mut clicks = 0u64;
///     w.on.mouse_down += |_, _| clicks += 1;
///     w.on.key_down += |_, key| {
///         if key.key == Key::Escape {
///             clicks = 0;
///         }
///     };
/// }
/// ```
#[proc_macro_attribute]
pub fn window(attr: TokenStream, item: TokenStream) -> TokenStream {
	window::expand(attr.into(), item.into())
		.unwrap_or_else(syn::Error::into_compile_error)
		.into()
}

/// Lay a struct out by WGSL's uniform rules, for an effect's parameters.
///
/// ```ignore
/// #[derive(ShaderParams)]
/// struct Ripple { time: f32, strength: f32, center: Vec2 }
///
/// let effect = Effect::new(gpu, &format!("{}{SOURCE}", Ripple::wgsl()))?;
/// canvas.apply_effect(&effect, &Ripple { time, strength: 1.0, center })?;
/// ```
///
/// Implements `ShaderField` and `ShaderParams`: `to_bytes()` gives the
/// uniform buffer's bytes, and `wgsl()` the matching WGSL `struct`
/// declarations (with `@align`/`@size` where a nested struct needs them),
/// so the shader can use them instead of a hand-written copy. Fields must be
/// `ShaderField`s: `f32`, `i32`, `u32`, `bool`, `[f32/i32/u32; 2..=4]`,
/// `Vec2`, `Point`, `Color`, or other derived structs.
#[proc_macro_derive(ShaderParams)]
pub fn derive_shader_params(input: TokenStream) -> TokenStream {
	params::expand(input.into()).into()
}

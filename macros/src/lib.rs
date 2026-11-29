//! Procedural macros for purple. Use them through purple (its default
//! `macros` feature re-exports them): `#[purple::window]`, `#[purple::main]`
//! and `#[purple::application]`.

mod app;
mod window;

use proc_macro::TokenStream;

/// Lets a window initializer's listeners share plain `let mut` locals.
///
/// ```ignore
/// #[purple::window]
/// fn game(w: &mut WindowSetup) {
///     let mut hits = 0;
///     w.on.mouse_down += |ctx, _| hits += 1;
///     w.on.frame += |ctx| { /* read `hits` here */ };
/// }
/// ```
///
/// Every top-level `let mut name = value;` that a listener uses becomes a
/// window variable (`let name = w.var(value);`), and uses of `name` become
/// `w.vars[name]` in the initializer and `ctx.vars[name]` in listeners (with
/// `ctx` being the listener's first parameter, whatever it is called). Types
/// are inferred as usual.
///
/// A *listener* is a closure written directly after `… .on.<event> +=` (or
/// `*… .on.message::<T>() +=`), or passed to `.add(…)` on such an event.
/// Using window state in any other closure is an error.
///
/// Uses inside `println!`, `format!` and the other standard formatting
/// macros are rewritten too, including `"{name}"` in the format string.
/// Inside other macros purple can't see uses, and reports an error.
#[proc_macro_attribute]
pub fn window(attr: TokenStream, item: TokenStream) -> TokenStream {
	window::expand(attr.into(), item.into()).into()
}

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
/// #[purple::application(title = "Game", size = (800, 600))]
/// fn game(w: &mut WindowSetup) {
///     let mut hits = 0;
///     w.on.mouse_down += |ctx, _| hits += 1;
///     w.on.frame += |ctx| { /* … */ };
/// }
/// ```
///
/// The initializer gets the [`macro@window`] rewrite and stays an ordinary
/// function; a `main` is generated that opens one window with it (more can
/// be opened from it with `w.app().create_window(…)`).
///
/// Arguments: `title`, `size = (w, h)`, `min_size = (w, h)`, `fullscreen`,
/// `decorations`, `resizable`, `vsync`, `redraw`, `continuous`, `canvas_id`
/// (the `WindowConfig` settings), `config = expr` (the config to start
/// from), and `gpu = expr` (the `GpuOptions`).
#[proc_macro_attribute]
pub fn application(attr: TokenStream, item: TokenStream) -> TokenStream {
	app::expand_application(attr.into(), item.into()).into()
}

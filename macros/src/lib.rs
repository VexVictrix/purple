//! Procedural macros for purple. Use them through purple (its default
//! `macros` feature re-exports them): `#[purple::window]`.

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

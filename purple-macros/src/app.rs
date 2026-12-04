//! `#[purple::main]` and `#[purple::application]`: the app's entry point.

use std::collections::HashSet;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, FnArg, ItemFn, MetaNameValue, Token};

/// Arguments common to both macros: `gpu = expr`.
const MAIN_KEYS: &[&str] = &["gpu"];

fn error(span: Span, message: impl std::fmt::Display) -> TokenStream {
	syn::Error::new(span, message).to_compile_error()
}

/// Parse `key = value, …`, rejecting unknown and repeated keys.
fn parse_args(attr: TokenStream, allowed: &[&str], macro_name: &str) -> syn::Result<Vec<(String, Expr, Span)>> {
	let args = Punctuated::<MetaNameValue, Token![,]>::parse_terminated.parse2(attr)?;
	let mut seen = HashSet::new();
	let mut out = Vec::new();
	for arg in args {
		let key = arg.path.get_ident().map(ToString::to_string).unwrap_or_default();
		if !allowed.contains(&key.as_str()) {
			return Err(syn::Error::new_spanned(
				&arg.path,
				format!(
					"#[purple::{macro_name}]: unknown argument; expected one of: {}",
					allowed.join(", ")
				),
			));
		}
		if !seen.insert(key.clone()) {
			return Err(syn::Error::new_spanned(&arg.path, format!("`{key}` is given twice")));
		}
		out.push((key, arg.value, arg.path.span()));
	}
	Ok(out)
}

fn gpu_options(args: &[(String, Expr, Span)]) -> TokenStream {
	let purple = crate::paths::app();
	match args.iter().find(|(key, ..)| key == "gpu") {
		Some((_, value, _)) => quote!(#value),
		None => quote!(#purple::gpu::GpuOptions::default()),
	}
}

pub(crate) fn expand_main(attr: TokenStream, item: TokenStream) -> TokenStream {
	let purple = crate::paths::app();
	let args = match parse_args(attr, MAIN_KEYS, "main") {
		Ok(args) => args,
		Err(err) => return err.to_compile_error(),
	};
	let func: ItemFn = match syn::parse2(item.clone()) {
		Ok(func) => func,
		Err(_) => {
			let err = error(
				Span::call_site(),
				"#[purple::main] goes on a function taking the app: `fn main(app: &AppContext) { … }`",
			);
			return quote!(#item #err);
		}
	};
	if let Some(err) = check_signature(&func, "main", "app: &AppContext") {
		return quote!(#item #err);
	}

	let ItemFn { attrs, vis, sig, block } = func;
	let name = &sig.ident;
	let inner_name = format_ident!("__purple_{}", name);
	let mut inner_sig = sig.clone();
	inner_sig.ident = inner_name.clone();
	let gpu = gpu_options(&args);
	let web_start = web_start_attribute(name);
	quote! {
		#(#attrs)*
		#web_start
		#vis fn #name() {
			#inner_sig #block
			#purple::__private::run(#gpu, #inner_name);
		}
	}
}

/// On the web, a function not called `main` (in a library built with
/// wasm-pack, say) becomes the wasm start function. In a binary, `main` is
/// already where the program starts.
fn web_start_attribute(name: &syn::Ident) -> TokenStream {
	let purple = crate::paths::app();
	if name == "main" {
		return TokenStream::new();
	}
	quote_spanned! {name.span()=>
		#[cfg_attr(
			all(target_family = "wasm", target_os = "unknown"),
			#purple::__private::wasm_bindgen::prelude::wasm_bindgen(
				wasm_bindgen = #purple::__private::wasm_bindgen,
				start
			)
		)]
	}
}

/// One named parameter, not generic, not async.
fn check_signature(func: &ItemFn, macro_name: &str, expected: &str) -> Option<TokenStream> {
	let sig = &func.sig;
	let message = format!("#[purple::{macro_name}] needs a function with one parameter, `{expected}`");
	if sig.inputs.len() != 1 || !matches!(sig.inputs.first(), Some(FnArg::Typed(_))) {
		return Some(error(sig.span(), message));
	}
	if !sig.generics.params.is_empty() || sig.asyncness.is_some() {
		return Some(error(
			sig.span(),
			format!("#[purple::{macro_name}] can't be generic or async"),
		));
	}
	None
}

pub(crate) fn expand_application(attr: TokenStream, item: TokenStream) -> TokenStream {
	let purple = crate::paths::app();
	let config = match application_config(attr) {
		Ok(config) => config,
		Err(err) => return err.to_compile_error(),
	};
	let func: ItemFn = match syn::parse2(item.clone()) {
		Ok(func) => func,
		Err(_) => {
			let err = error(
				Span::call_site(),
				"#[purple::application] goes on a window initializer: `fn game(w: &mut WindowSetup) { … }`",
			);
			return quote!(#item #err);
		}
	};
	if let Some(err) = check_signature(&func, "application", "w: &mut WindowSetup") {
		return quote!(#item #err);
	}
	let name = func.sig.ident.clone();
	if name == "main" {
		let err = error(
			name.span(),
			"#[purple::application] generates `main` itself: give the initializer another name, e.g. `fn game`",
		);
		return quote!(#item #err);
	}

	// The initializer gets the `#[purple::window]` rewrite and stays an
	// ordinary function, usable elsewhere too.
	let initializer = crate::window::expand(TokenStream::new(), item);
	quote! {
		#initializer

		fn main() {
			#purple::__private::run(
				#purple::gpu::GpuOptions::default(),
				|app: &#purple::AppContext| -> #purple::Result<()> {
					app.create_window(#config, #name)?;
					::core::result::Result::Ok(())
				},
			);
		}
	}
}

/// The window's config from the attribute, like macroquad's `#[main]`:
/// nothing (the default config), a function returning a `WindowConfig`
/// (`#[purple::application(window_conf)]`), or a title string.
fn application_config(attr: TokenStream) -> syn::Result<TokenStream> {
	let purple = crate::paths::app();
	if attr.is_empty() {
		return Ok(quote!(#purple::WindowConfig::new()));
	}
	let expected = "#[purple::application] takes a function that returns the window's config, \
		e.g. `#[purple::application(window_conf)]` with `fn window_conf() -> WindowConfig`, \
		or a title string";
	match syn::parse2::<Expr>(attr.clone()) {
		Ok(Expr::Path(path)) => Ok(quote_spanned!(path.span()=> #path())),
		Ok(Expr::Lit(lit)) if matches!(lit.lit, syn::Lit::Str(_)) => {
			Ok(quote_spanned!(lit.span()=> #purple::WindowConfig::new().with_title(#lit)))
		}
		_ => Err(syn::Error::new_spanned(attr, expected)),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn normalize(s: &str) -> String {
		s.split_whitespace().collect::<Vec<_>>().join(" ")
	}

	fn main_str(attr: &str, item: &str) -> String {
		normalize(&expand_main(attr.parse().unwrap(), item.parse().unwrap()).to_string())
	}

	fn app_str(attr: &str, item: &str) -> String {
		normalize(&expand_application(attr.parse().unwrap(), item.parse().unwrap()).to_string())
	}

	#[test]
	fn main_wraps_the_function() {
		let out = main_str("", "fn main(app: &AppContext) -> purple::Result<()> { Ok(()) }");
		assert!(
			out.contains("fn main () { fn __purple_main (app : & AppContext) -> purple :: Result < () >"),
			"{out}"
		);
		assert!(
			out.contains(
				":: purple_app :: __private :: run (:: purple_app :: gpu :: GpuOptions :: default () , __purple_main)"
			),
			"{out}"
		);
		assert!(
			!out.contains("wasm_bindgen"),
			"a binary's main needs no start attribute: {out}"
		);
	}

	#[test]
	fn main_with_another_name_is_the_web_start_function() {
		let out = main_str("gpu = options()", "pub fn start(app: &AppContext) {}");
		assert!(out.contains("pub fn start ()"), "{out}");
		assert!(
			out.contains("wasm_bindgen (wasm_bindgen = :: purple_app :: __private :: wasm_bindgen , start)"),
			"{out}"
		);
		assert!(out.contains("run (options () , __purple_start)"), "{out}");
	}

	#[test]
	fn application_calls_the_config_function_and_opens_one_window() {
		let out = app_str(
			"window_conf",
			"fn game(w: &mut WindowSetup) { let mut hits = 0; w.on.frame += |ctx| hits += 1; }",
		);
		assert!(out.contains("let hits = w . var (0)"), "window rewrite applied: {out}");
		assert!(out.contains("fn main ()"), "{out}");
		assert!(out.contains("app . create_window (window_conf () , game) ?"), "{out}");
	}

	#[test]
	fn application_config_shorthands() {
		let out = app_str("", "fn game(w: &mut WindowSetup) {}");
		assert!(
			out.contains("create_window (:: purple_app :: WindowConfig :: new () , game)"),
			"{out}"
		);
		let out = app_str("\"My game\"", "fn game(w: &mut WindowSetup) {}");
		assert!(
			out.contains("WindowConfig :: new () . with_title (\"My game\") , game"),
			"{out}"
		);
		let out = app_str("config::window", "fn game(w: &mut WindowSetup) {}");
		assert!(out.contains("create_window (config :: window () , game)"), "{out}");
	}

	#[test]
	fn argument_errors() {
		assert!(app_str("title = \"a\"", "fn game(w: &mut WindowSetup) {}").contains("takes a function"));
		assert!(app_str("1 + 2", "fn game(w: &mut WindowSetup) {}").contains("takes a function"));
		assert!(main_str("title = \"a\"", "fn main(app: &AppContext) {}").contains("unknown argument"));
		assert!(app_str("", "fn main(w: &mut WindowSetup) {}").contains("generates `main` itself"));
		assert!(main_str("", "fn main() {}").contains("needs a function with one parameter"));
		assert!(main_str("", "async fn main(app: &AppContext) {}").contains("can't be generic or async"));
	}
}

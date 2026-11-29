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

/// `WindowConfig` builder calls `#[purple::application]` accepts, plus
/// `config` (the starting config) and `gpu`.
const APPLICATION_KEYS: &[&str] = &[
	"title",
	"size",
	"min_size",
	"fullscreen",
	"decorations",
	"resizable",
	"vsync",
	"redraw",
	"continuous",
	"canvas_id",
	"config",
	"gpu",
];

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
	match args.iter().find(|(key, ..)| key == "gpu") {
		Some((_, value, _)) => quote!(#value),
		None => quote!(::purple::gpu::GpuOptions::default()),
	}
}

pub(crate) fn expand_main(attr: TokenStream, item: TokenStream) -> TokenStream {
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
			::purple::__private::run(#gpu, #inner_name);
		}
	}
}

/// On the web, a function not called `main` (in a library built with
/// wasm-pack, say) becomes the wasm start function. In a binary, `main` is
/// already where the program starts.
fn web_start_attribute(name: &syn::Ident) -> TokenStream {
	if name == "main" {
		return TokenStream::new();
	}
	quote_spanned! {name.span()=>
		#[cfg_attr(
			all(target_family = "wasm", target_os = "unknown"),
			::purple::__private::wasm_bindgen::prelude::wasm_bindgen(
				wasm_bindgen = ::purple::__private::wasm_bindgen,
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
	let args = match parse_args(attr, APPLICATION_KEYS, "application") {
		Ok(args) => args,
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

	let config = window_config(&args);
	let gpu = gpu_options(&args);
	// The initializer gets the `#[purple::window]` rewrite and stays an
	// ordinary function, usable elsewhere too.
	let initializer = crate::window::expand(TokenStream::new(), item);
	quote! {
		#initializer

		fn main() {
			::purple::__private::run(#gpu, |app: &::purple::window::AppContext| -> ::purple::Result<()> {
				app.create_window(#config, #name)?;
				::core::result::Result::Ok(())
			});
		}
	}
}

/// A `WindowConfig` expression from the `#[purple::application]` arguments.
fn window_config(args: &[(String, Expr, Span)]) -> TokenStream {
	let base = match args.iter().find(|(key, ..)| key == "config") {
		Some((_, value, _)) => quote!(#value),
		None => quote!(::purple::window::WindowConfig::new()),
	};
	let calls = args.iter().filter_map(|(key, value, span)| {
		let span = *span;
		Some(match key.as_str() {
			"title" => quote_spanned!(span=> let config = config.with_title(#value);),
			"size" => {
				quote_spanned!(span=> let config = { let (width, height) = #value; config.with_size(width, height) };)
			}
			"min_size" => {
				quote_spanned!(span=> let config = { let (width, height) = #value; config.with_min_size(width, height) };)
			}
			"fullscreen" => quote_spanned!(span=> let config = config.with_fullscreen(#value);),
			"decorations" => quote_spanned!(span=> let config = config.with_decorations(#value);),
			"resizable" => quote_spanned!(span=> let config = config.with_resizable(#value);),
			"vsync" => quote_spanned!(span=> let config = config.with_vsync(#value);),
			"redraw" => quote_spanned!(span=> let config = config.with_redraw(#value);),
			"continuous" => quote_spanned!(span=> let config = config.with_continuous(#value);),
			"canvas_id" => quote_spanned!(span=> let config = config.with_canvas_id(#value);),
			_ => return None, // `config` and `gpu`
		})
	});
	quote!({
		let config = #base;
		#(#calls)*
		config
	})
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
				":: purple :: __private :: run (:: purple :: gpu :: GpuOptions :: default () , __purple_main)"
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
			out.contains("wasm_bindgen (wasm_bindgen = :: purple :: __private :: wasm_bindgen , start)"),
			"{out}"
		);
		assert!(out.contains("run (options () , __purple_start)"), "{out}");
	}

	#[test]
	fn application_builds_the_config_and_main() {
		let out = app_str(
			r#"title = "Game", size = (800, 600), redraw = Redraw::OnDemand"#,
			"fn game(w: &mut WindowSetup) { let mut hits = 0; w.on.frame += |ctx| hits += 1; }",
		);
		assert!(out.contains("let hits = w . var (0)"), "window rewrite applied: {out}");
		assert!(out.contains(r#"config . with_title ("Game")"#), "{out}");
		assert!(
			out.contains("let (width , height) = (800 , 600) ; config . with_size (width , height)"),
			"{out}"
		);
		assert!(out.contains("config . with_redraw (Redraw :: OnDemand)"), "{out}");
		assert!(out.contains("fn main ()"), "{out}");
		assert!(
			out.contains("app . create_window ({ let config = :: purple :: window :: WindowConfig :: new ()"),
			"{out}"
		);
		assert!(out.contains("} , game) ?"), "{out}");
	}

	#[test]
	fn application_config_argument_is_the_base() {
		let out = app_str("config = my_config(), title = \"x\"", "fn game(w: &mut WindowSetup) {}");
		assert!(
			out.contains("let config = my_config () ; let config = config . with_title (\"x\")"),
			"{out}"
		);
	}

	#[test]
	fn argument_errors() {
		assert!(app_str("colour = 1", "fn game(w: &mut WindowSetup) {}").contains("unknown argument"));
		assert!(app_str("title = \"a\", title = \"b\"", "fn game(w: &mut WindowSetup) {}").contains("given twice"));
		assert!(main_str("title = \"a\"", "fn main(app: &AppContext) {}").contains("unknown argument"));
		assert!(app_str("", "fn main(w: &mut WindowSetup) {}").contains("generates `main` itself"));
		assert!(main_str("", "fn main() {}").contains("needs a function with one parameter"));
		assert!(main_str("", "async fn main(app: &AppContext) {}").contains("can't be generic or async"));
	}
}

//! Where the macros find purple's crates in the user's crate: under their
//! own names, or renamed in Cargo.toml (`purple = { package = "purple-app" }`).

use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;

fn find(package: &str) -> Option<Ident> {
	let name = match crate_name(package).ok()? {
		// Inside the crate itself: its lib declares `extern crate self as …`.
		FoundCrate::Itself => package.replace('-', "_"),
		FoundCrate::Name(name) => name,
	};
	Some(Ident::new(&name, Span::call_site()))
}

/// Path to purple-app, for window and entry-point macros.
pub(crate) fn app() -> TokenStream {
	let name = find("purple-app").unwrap_or_else(|| Ident::new("purple_app", Span::call_site()));
	quote!(::#name)
}

/// Path to purple-gfx: directly if the user depends on it, else through
/// purple-app's re-export.
pub(crate) fn gfx() -> TokenStream {
	match find("purple-gfx") {
		Some(name) => quote!(::#name),
		None => {
			let app = app();
			quote!(#app::purple_gfx)
		}
	}
}

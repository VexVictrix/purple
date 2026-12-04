//! `#[derive(ShaderParams)]`: lay a struct out by WGSL's uniform rules.
//!
//! Each field's alignment and size come from its `ShaderField` impl, so the
//! offsets are computed by the compiler (in consts), not by the macro.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields};

pub(crate) fn expand(input: TokenStream) -> TokenStream {
	match try_expand(input) {
		Ok(tokens) => tokens,
		Err(err) => err.to_compile_error(),
	}
}

fn try_expand(input: TokenStream) -> syn::Result<TokenStream> {
	let purple = crate::paths::gfx();
	let input: DeriveInput = syn::parse2(input)?;
	if !input.generics.params.is_empty() {
		return Err(syn::Error::new_spanned(
			&input.generics,
			"#[derive(ShaderParams)] doesn't support generic structs",
		));
	}
	let fields = match &input.data {
		Data::Struct(data) => match &data.fields {
			Fields::Named(fields) if !fields.named.is_empty() => &fields.named,
			_ => {
				return Err(syn::Error::new_spanned(
					&input.ident,
					"#[derive(ShaderParams)] needs a struct with named fields (they become the WGSL struct's members)",
				));
			}
		},
		_ => {
			return Err(syn::Error::new_spanned(
				&input.ident,
				"#[derive(ShaderParams)] only works on structs",
			));
		}
	};

	let name = &input.ident;
	let wgsl_name = name.to_string();
	let field = quote!(#purple::shader::ShaderField);
	let params = quote!(#purple::shader::params);

	let types: Vec<_> = fields.iter().map(|f| &f.ty).collect();
	let idents: Vec<_> = fields.iter().map(|f| f.ident.as_ref().expect("named fields")).collect();
	let wgsl_names: Vec<String> = idents
		.iter()
		.map(|i| i.to_string().trim_start_matches("r#").to_string())
		.collect();
	// Field types are checked one by one, so an unsupported type is reported
	// at that field.
	let checks = types.iter().map(|ty| {
		quote_spanned! {ty.span()=>
			const _: fn() = || {
				fn is_shader_field<T: #purple::shader::ShaderField>() {}
				is_shader_field::<#ty>();
			};
		}
	});

	Ok(quote! {
		#(#checks)*

		impl #field for #name {
			const NATURAL_ALIGN: usize = {
				let mut align = 1;
				#( align = #params::max(align, <#types as #field>::ALIGN); )*
				align
			};
			const NATURAL_SIZE: usize = {
				let mut offset = 0;
				#( offset = #params::round_up(<#types as #field>::ALIGN, offset) + <#types as #field>::SIZE; )*
				#params::round_up(<Self as #field>::NATURAL_ALIGN, offset)
			};
			// Uniform rules for a struct used as a member.
			const ALIGN: usize = #params::round_up(16, <Self as #field>::NATURAL_ALIGN);
			const SIZE: usize = #params::round_up(16, <Self as #field>::NATURAL_SIZE);

			fn wgsl_type() -> ::std::string::String {
				::std::string::String::from(#wgsl_name)
			}

			fn write(&self, out: &mut [u8]) {
				let mut offset = 0;
				#(
					offset = #params::round_up(<#types as #field>::ALIGN, offset);
					<#types as #field>::write(&self.#idents, &mut out[offset..offset + <#types as #field>::SIZE]);
					offset += <#types as #field>::SIZE;
				)*
				let _ = offset;
			}

			fn declarations(out: &mut ::std::vec::Vec<::std::string::String>) {
				#( <#types as #field>::declarations(out); )*
				let mut declaration = ::std::format!("struct {} {{\n", #wgsl_name);
				#( declaration += &#params::member::<#types>(#wgsl_names); )*
				declaration += "}\n";
				if !out.contains(&declaration) {
					out.push(declaration);
				}
			}
		}

		impl #purple::shader::ShaderParams for #name {}
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn expand_str(source: &str) -> String {
		let out = expand(source.parse().unwrap()).to_string();
		out.split_whitespace().collect::<Vec<_>>().join(" ")
	}

	#[test]
	fn derives_both_traits() {
		let out = expand_str("struct Ripple { time: f32, center: Vec2 }");
		assert!(
			out.contains("impl :: purple_app :: purple_gfx :: shader :: ShaderField for Ripple"),
			"{out}"
		);
		assert!(
			out.contains("impl :: purple_app :: purple_gfx :: shader :: ShaderParams for Ripple { }"),
			"{out}"
		);
		assert!(out.contains("member :: < f32 > (\"time\")"), "{out}");
		assert!(out.contains("member :: < Vec2 > (\"center\")"), "{out}");
	}

	#[test]
	fn raw_identifiers_lose_their_prefix_in_wgsl() {
		let out = expand_str("struct P { r#loop: f32 }");
		assert!(out.contains("(\"loop\")"), "{out}");
	}

	#[test]
	fn unsupported_shapes_are_errors() {
		assert!(expand_str("struct T(f32);").contains("named fields"));
		assert!(expand_str("struct E {}").contains("named fields"));
		assert!(expand_str("enum E { A }").contains("only works on structs"));
		assert!(expand_str("struct G<T> { a: T }").contains("generic"));
	}
}

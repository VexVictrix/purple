//! Expand an inferred initializer into a typed setup and a private state struct.

use std::collections::HashMap;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::visit_mut::{self, VisitMut};
use syn::{
	Attribute, BinOp, Block, Expr, ExprClosure, FnArg, GenericArgument, Item, ItemFn, Local, Macro, Member, Pat,
	PathArguments, ReturnType, Stmt, Token, Type, UnOp, parse_quote,
};

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
	if !attr.is_empty() {
		return Err(syn::Error::new_spanned(attr, "#[purple::window] takes no arguments"));
	}
	let mut func: ItemFn = syn::parse2(item)?;
	let (window_binding, app) = window_parameter(&func)?;
	let window = &window_binding.ident;
	let purple = crate::paths::app();
	let state_type = Ident::new("__PurpleState", Span::mixed_site());
	let state = Ident::new("__purple_state", Span::mixed_site());
	let setup = Ident::new("__purple_setup", Span::mixed_site());
	let events = Ident::new("__purple_events", Span::mixed_site());
	let types = Ident::new("__purple_types", Span::mixed_site());
	let mut rewrite = Rewrite {
		bindings: HashMap::from([(window.clone(), Binding::EventsSource)]),
		state,
		in_listener: false,
		error: None,
	};
	let field_count = func
		.block
		.stmts
		.iter()
		.filter(|stmt| matches!(stmt, Stmt::Local(local) if local.attrs.iter().any(is_state)))
		.count();
	let generics = if field_count == 0 {
		quote!()
	} else {
		let slots = (0..field_count).map(|_| quote!(_));
		quote!(<#(#slots),*>)
	};
	let inferred = quote!(#state_type #generics);
	rewrite.shadow_items(&func.block);
	let mut fields = Vec::new();
	let mut statements = Vec::new();
	for mut stmt in func.block.stmts {
		if let Stmt::Local(local) = &mut stmt
			&& let Some(index) = local.attrs.iter().position(is_state)
		{
			let marker = local.attrs.remove(index);
			let (binding, initializer) = state_binding(local, &marker)?;
			rewrite.visit_expr_mut(initializer);
			let index = fields.len();
			let field = format_ident!("field_{index}", span = Span::mixed_site());
			let value = format_ident!("__purple_value_{index}", span = Span::mixed_site());
			let parameter = format_ident!("T{index}", span = Span::mixed_site());
			let name = std::mem::replace(&mut binding.ident, value.clone());
			let mutable = binding.mutability.is_some();
			local.attrs.push(parse_quote!(#[allow(unused_mut)]));
			rewrite.bindings.insert(
				name,
				Binding::Field {
					field: field.clone(),
					value: value.clone(),
					mutable,
				},
			);
			statements.push(quote! {
				#stmt
				#purple::__private::infer_field(#types, &#value, |state: &#inferred| &state.#field);
			});
			fields.push((field, value, parameter));
		} else {
			if let Stmt::Expr(_, end @ None) = &mut stmt {
				*end = Some(Default::default());
			}
			rewrite.visit_stmt_mut(&mut stmt);
			statements.push(quote!(#stmt));
		}
	}
	if let Some(error) = rewrite.error {
		return Err(error);
	}
	let parameters = fields.iter().map(|(_, _, parameter)| parameter).collect::<Vec<_>>();
	let field_names = fields.iter().map(|(field, ..)| field);
	let state_declaration = if fields.is_empty() {
		quote!(struct #state_type;)
	} else {
		quote!(struct #state_type<#(#parameters),*> { #(#field_names: #parameters),* })
	};
	let values = fields.iter().map(|(field, value, ..)| quote!(#field: #value));
	let state_value = if fields.is_empty() {
		quote!(#state_type)
	} else {
		quote!(#state_type { #(#values),* })
	};
	func.sig.inputs = parse_quote!(mut #setup: #purple::__private::InferredWindowSetup<'_, #app>);
	func.sig.output = parse_quote!(-> #purple::__private::InitializedWindow<#app>);
	func.block = Box::new(parse_quote!({
		#state_declaration
		let (mut #events, #types) = #setup.events::<#inferred>();
		let #window_binding = &mut #setup.with_events(&mut #events);
		{
			#(#statements)*
			#purple::__private::InitializedWindow::new(#state_value, #events)
		}
	}));
	Ok(quote!(#func))
}

fn window_parameter(func: &ItemFn) -> syn::Result<(syn::PatIdent, Type)> {
	let signature = &func.sig;
	let invalid = || {
		syn::Error::new_spanned(
			signature,
			"#[purple::window] expects `fn name(w: &mut WindowSetup)` or `fn name(w: &mut WindowSetup<(), AppState>)`",
		)
	};
	if signature.asyncness.is_some() || signature.inputs.len() != 1 || !matches!(signature.output, ReturnType::Default)
	{
		return Err(invalid());
	}
	let Some(FnArg::Typed(arg)) = signature.inputs.first() else {
		return Err(invalid());
	};
	let (Pat::Ident(binding), Type::Reference(reference)) = (arg.pat.as_ref(), arg.ty.as_ref()) else {
		return Err(invalid());
	};
	let Type::Path(path) = reference.elem.as_ref() else {
		return Err(invalid());
	};
	let Some(segment) = path.path.segments.last() else {
		return Err(invalid());
	};
	if reference.mutability.is_none()
		|| segment.ident != "WindowSetup"
		|| binding.by_ref.is_some()
		|| binding.subpat.is_some()
	{
		return Err(invalid());
	}
	let app = match &segment.arguments {
		PathArguments::None => parse_quote!(()),
		PathArguments::AngleBracketed(args) => {
			let mut types = args
				.args
				.iter()
				.filter(|arg| !matches!(arg, GenericArgument::Lifetime(_)));
			match (types.next(), types.next(), types.next()) {
				(None, None, None) => parse_quote!(()),
				(Some(GenericArgument::Type(Type::Tuple(unit))), None, None) if unit.elems.is_empty() => {
					parse_quote!(())
				}
				(Some(GenericArgument::Type(Type::Tuple(unit))), Some(GenericArgument::Type(app)), None)
					if unit.elems.is_empty() =>
				{
					app.clone()
				}
				_ => return Err(invalid()),
			}
		}
		_ => return Err(invalid()),
	};
	Ok((binding.clone(), app))
}

fn is_state(attr: &Attribute) -> bool {
	attr.path().is_ident("state")
}

fn state_binding<'a>(local: &'a mut Local, marker: &Attribute) -> syn::Result<(&'a mut syn::PatIdent, &'a mut Expr)> {
	let pattern = match &mut local.pat {
		Pat::Type(typed) => typed.pat.as_mut(),
		pattern => pattern,
	};
	if let Pat::Ident(binding) = pattern
		&& binding.by_ref.is_none()
		&& binding.subpat.is_none()
		&& let Some(init) = &mut local.init
		&& init.diverge.is_none()
		&& matches!(marker.meta, syn::Meta::Path(_))
		&& local.attrs.is_empty()
	{
		return Ok((binding, &mut init.expr));
	}
	Err(syn::Error::new_spanned(
		marker,
		"#[state] requires an initialized binding such as `let name = value;` or `let mut name: Type = value;`",
	))
}

#[derive(Clone)]
enum Binding {
	EventsSource,
	Field { field: Ident, value: Ident, mutable: bool },
}

struct Rewrite {
	bindings: HashMap<Ident, Binding>,
	state: Ident,
	in_listener: bool,
	error: Option<syn::Error>,
}

impl Rewrite {
	fn scope(&mut self, visit: impl FnOnce(&mut Self)) {
		let outer = self.bindings.clone();
		visit(self);
		self.bindings = outer;
	}

	fn shadow(&mut self, pattern: &Pat) {
		struct Shadow<'a>(&'a mut HashMap<Ident, Binding>);
		impl<'ast> Visit<'ast> for Shadow<'_> {
			fn visit_pat_ident(&mut self, ident: &'ast syn::PatIdent) {
				self.0.remove(&ident.ident);
				visit::visit_pat_ident(self, ident);
			}
		}
		Shadow(&mut self.bindings).visit_pat(pattern);
	}

	fn shadow_items(&mut self, block: &Block) {
		for stmt in &block.stmts {
			let Stmt::Item(item) = stmt else { continue };
			let name = match item {
				Item::Const(item) => &item.ident,
				Item::Fn(item) => &item.sig.ident,
				Item::Static(item) => &item.ident,
				Item::Struct(item) if !matches!(item.fields, syn::Fields::Named(_)) => &item.ident,
				_ => continue,
			};
			self.bindings.remove(name);
		}
	}

	fn event(&self, expr: &Expr) -> bool {
		match expr {
			Expr::Paren(expr) => self.event(&expr.expr),
			Expr::Unary(expr) if matches!(expr.op, UnOp::Deref(_)) => self.event(&expr.expr),
			Expr::MethodCall(expr) if expr.method == "message" => self.event(&expr.receiver),
			Expr::Field(expr) => {
				self.event(&expr.base)
					|| (expr.member == Member::Named(Ident::new("on", Span::call_site()))
						&& matches!(expr.base.as_ref(), Expr::Path(path)
						if path.path.get_ident().is_some_and(|name| matches!(self.bindings.get(name), Some(Binding::EventsSource)))))
			}
			_ => false,
		}
	}

	fn listener_argument(&mut self, expr: &mut Expr) {
		match expr {
			Expr::Closure(closure) => self.listener(closure),
			Expr::Paren(expr) => self.listener_argument(&mut expr.expr),
			Expr::Group(expr) => self.listener_argument(&mut expr.expr),
			_ => self.visit_expr_mut(expr),
		}
	}

	fn listener(&mut self, closure: &mut ExprClosure) {
		let in_listener = std::mem::replace(&mut self.in_listener, true);
		self.scope(|this| {
			for pat in &closure.inputs {
				this.shadow(pat);
			}
			let ctx = closure.inputs.first().map(|pat| match pat {
				Pat::Type(typed) => typed.pat.as_ref(),
				pat => pat,
			});
			if let Some(Pat::Ident(ctx)) = ctx {
				this.bindings.insert(ctx.ident.clone(), Binding::EventsSource);
			}
			this.visit_expr_mut(&mut closure.body);
		});
		self.in_listener = in_listener;
		let state = &self.state;
		closure.inputs.insert(0, parse_quote!(#state));
	}

	fn field(&self, name: &Ident) -> Option<Expr> {
		let Binding::Field { field, value, mutable } = self.bindings.get(name)? else {
			return None;
		};
		let state = &self.state;
		Some(if !self.in_listener {
			parse_quote!(#value)
		} else if *mutable {
			parse_quote!(#state.#field)
		} else {
			parse_quote!((*&#state.#field))
		})
	}

	// Bindings in a let-chain become visible to its later conditions and body.
	fn condition(&mut self, expr: &mut Expr) {
		match expr {
			Expr::Binary(expr) if matches!(expr.op, BinOp::And(_)) => {
				self.condition(&mut expr.left);
				self.condition(&mut expr.right);
			}
			Expr::Let(expr) => {
				self.visit_expr_mut(&mut expr.expr);
				self.shadow(&expr.pat);
			}
			_ => self.visit_expr_mut(expr),
		}
	}
}

impl VisitMut for Rewrite {
	fn visit_stmt_mut(&mut self, stmt: &mut Stmt) {
		if let Stmt::Local(local) = stmt {
			if let Some(marker) = local.attrs.iter().find(|attr| is_state(attr)) {
				self.error.get_or_insert_with(|| {
					syn::Error::new_spanned(
						marker,
						"#[state] must mark a top-level let binding in the window initializer",
					)
				});
			}
			if let Some(init) = &mut local.init {
				self.visit_expr_mut(&mut init.expr);
				if let Some((_, diverge)) = &mut init.diverge {
					self.visit_expr_mut(diverge);
				}
			}
			self.shadow(&local.pat);
		} else {
			visit_mut::visit_stmt_mut(self, stmt);
		}
	}

	fn visit_item_mut(&mut self, _: &mut Item) {
		// Items have their own scope and cannot capture locals.
	}

	fn visit_block_mut(&mut self, block: &mut Block) {
		self.scope(|this| {
			this.shadow_items(block);
			visit_mut::visit_block_mut(this, block);
		});
	}

	fn visit_field_value_mut(&mut self, field: &mut syn::FieldValue) {
		if field.colon_token.is_none()
			&& let Member::Named(name) = &field.member
			&& let Some(value) = self.field(name)
		{
			field.colon_token = Some(Default::default());
			field.expr = value;
		} else {
			visit_mut::visit_field_value_mut(self, field);
		}
	}

	fn visit_expr_mut(&mut self, expr: &mut Expr) {
		match expr {
			Expr::Path(path) if path.qself.is_none() => {
				if let Some(value) = path.path.get_ident().and_then(|name| self.field(name)) {
					*expr = value;
				}
			}
			Expr::Call(call) => {
				self.visit_expr_mut(&mut call.func);
				// `state.field()` would be parsed as a method call.
				if matches!(call.func.as_ref(), Expr::Field(_)) {
					let function = &call.func;
					call.func = Box::new(parse_quote!((#function)));
				}
				for arg in &mut call.args {
					self.visit_expr_mut(arg);
				}
			}
			Expr::Binary(binary) if matches!(binary.op, BinOp::AddAssign(_)) && self.event(&binary.left) => {
				self.visit_expr_mut(&mut binary.left);
				self.listener_argument(&mut binary.right);
			}
			Expr::MethodCall(call) if call.method == "add" && self.event(&call.receiver) => {
				self.visit_expr_mut(&mut call.receiver);
				for arg in &mut call.args {
					self.listener_argument(arg);
				}
			}
			Expr::Closure(closure) => self.scope(|this| {
				for pat in &closure.inputs {
					this.shadow(pat);
				}
				this.visit_expr_mut(&mut closure.body);
			}),
			Expr::ForLoop(expr) => {
				self.visit_expr_mut(&mut expr.expr);
				self.scope(|this| {
					this.shadow(&expr.pat);
					this.visit_block_mut(&mut expr.body);
				});
			}
			Expr::Match(expr) => {
				self.visit_expr_mut(&mut expr.expr);
				for arm in &mut expr.arms {
					self.scope(|this| {
						this.shadow(&arm.pat);
						if let Some((_, guard)) = &mut arm.guard {
							this.condition(guard);
						}
						this.visit_expr_mut(&mut arm.body);
					});
				}
			}
			Expr::If(expr) => {
				self.scope(|this| {
					this.condition(&mut expr.cond);
					this.visit_block_mut(&mut expr.then_branch);
				});
				if let Some((_, otherwise)) = &mut expr.else_branch {
					self.visit_expr_mut(otherwise);
				}
			}
			Expr::While(expr) => self.scope(|this| {
				this.condition(&mut expr.cond);
				this.visit_block_mut(&mut expr.body);
			}),
			_ => visit_mut::visit_expr_mut(self, expr),
		}
	}

	fn visit_macro_mut(&mut self, mac: &mut Macro) {
		use syn::parse::Parser;

		// Expression arguments are common in Rust macros. Leave other macro input
		// alone, since its identifiers can belong to a different grammar.
		if let Ok(mut args) = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(mac.tokens.clone()) {
			let format = format_string(mac, &args).map(syn::LitStr::value);
			let mut names = format.as_deref().map(format_names).unwrap_or_default();
			for arg in &mut args {
				if format.is_some()
					&& let Expr::Assign(named) = arg
				{
					if let Expr::Path(path) = named.left.as_ref()
						&& let Some(name) = path.path.get_ident()
					{
						names.retain(|implicit| implicit != name);
					}
					self.visit_expr_mut(&mut named.right);
				} else {
					self.visit_expr_mut(arg);
				}
			}
			for name in names {
				if let Some(value) = self.field(&name) {
					args.push(parse_quote!(#name = #value));
				}
			}
			mac.tokens = quote!(#args);
		} else if let Ok(mut args) = Punctuated::<Expr, Token![;]>::parse_terminated.parse2(mac.tokens.clone()) {
			for arg in &mut args {
				self.visit_expr_mut(arg);
			}
			mac.tokens = quote!(#args);
		}
	}
}

/// The format literal in macros that support implicit named arguments.
fn format_string<'a>(mac: &Macro, args: &'a Punctuated<Expr, Token![,]>) -> Option<&'a syn::LitStr> {
	let name = mac.path.segments.last()?.ident.to_string();
	let index = match name.as_str() {
		"format" | "format_args" | "print" | "println" | "eprint" | "eprintln" | "panic" | "unreachable" | "todo"
		| "unimplemented" => 0,
		"write" | "writeln" | "assert" | "debug_assert" => 1,
		"assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => 2,
		_ => return None,
	};
	match args.iter().nth(index)? {
		Expr::Lit(syn::ExprLit {
			lit: syn::Lit::Str(literal),
			..
		}) => Some(literal),
		_ => None,
	}
}

fn format_names(format: &str) -> Vec<Ident> {
	let mut names = Vec::new();
	let mut rest = format;
	while let Some((_, placeholder)) = rest.split_once('{') {
		if let Some(after_escape) = placeholder.strip_prefix('{') {
			rest = after_escape;
			continue;
		}
		let Some((argument, after)) = placeholder.split_once('}') else {
			break;
		};
		rest = after;
		let (name, spec) = argument.split_once(':').unwrap_or((argument, ""));
		let dynamic = spec
			.split('$')
			.rev()
			.skip(1)
			.filter_map(|part| part.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next());
		for name in std::iter::once(name).chain(dynamic) {
			if let Ok(name) = syn::parse_str::<Ident>(name.trim())
				&& !names.contains(&name)
			{
				names.push(name);
			}
		}
	}
	names
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn invalid_state_bindings_are_reported_at_the_marker() {
		for binding in [
			"#[state] let (a, b) = (0, 1);",
			"#[state] let mut count: u64;",
			"#[state] let ref count = 0;",
			"#[state] let Some(count) = Some(0) else { return };",
		] {
			let input = format!("fn window(w: &mut WindowSetup) {{ {binding} }}")
				.parse()
				.unwrap();
			let error = expand(TokenStream::new(), input).unwrap_err();
			assert!(
				error
					.to_string()
					.starts_with("#[state] requires an initialized binding")
			);
		}
	}
}

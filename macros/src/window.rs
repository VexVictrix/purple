//! `#[purple::window]`: top-level `let mut` locals that listeners use become
//! window variables, and their uses are rewritten to go through the window.
//!
//! ```text
//! let mut hits = 0;                     let hits = w.var(0);
//! hits += 10;                    =>     w.vars[hits] += 10;
//! w.on.frame += |ctx| hits += 1;        w.on.frame += move |ctx| ctx.vars[hits] += 1;
//! ```
//!
//! The rewrite is scope-aware: a name bound inside a closure, block, `match`
//! arm, `if let` or loop hides the state local of the same name there.

use std::collections::{HashMap, HashSet};

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::visit_mut::{self, VisitMut};
use syn::{
	BinOp, Block, Expr, ExprClosure, FieldValue, FnArg, Ident, Item, ItemFn, Local, Macro, Member, Pat, Stmt, Token,
	Type, UnOp, parse_quote_spanned,
};

/// Standard macros whose string arguments are format strings, so `"{name}"`
/// in them captures `name`.
const FORMAT_MACROS: &[&str] = &[
	"format",
	"format_args",
	"print",
	"println",
	"eprint",
	"eprintln",
	"write",
	"writeln",
	"panic",
	"assert",
	"assert_eq",
	"assert_ne",
	"debug_assert",
	"debug_assert_eq",
	"debug_assert_ne",
	"unreachable",
	"todo",
	"unimplemented",
	"trace",
	"debug",
	"info",
	"warn",
	"error",
];

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
	if !attr.is_empty() {
		let err = syn::Error::new_spanned(attr, "#[purple::window] takes no arguments").to_compile_error();
		return quote!(#item #err);
	}
	let mut func: ItemFn = match syn::parse2(item.clone()) {
		Ok(func) => func,
		Err(_) => {
			let err = syn::Error::new(
				Span::call_site(),
				"#[purple::window] goes on a window initializer: `fn name(w: &mut WindowSetup) { … }`",
			)
			.to_compile_error();
			return quote!(#item #err);
		}
	};
	let setup = match setup_ident(&func) {
		Ok(ident) => ident,
		Err(err) => {
			let err = err.to_compile_error();
			return quote!(#item #err);
		}
	};

	// Which `let mut` locals do listeners use? Find out with a dry run that
	// treats every candidate as state, then rewrite only those.
	let candidates = candidates(&func.block);
	let mut dry = Rewriter::new(setup.clone(), candidates, true);
	dry.rewrite_body(&mut func.block.clone());
	let mut rewriter = Rewriter::new(setup, dry.used, false);
	rewriter.rewrite_body(&mut func.block);

	let mut out = func.into_token_stream();
	for err in rewriter.errors {
		out.extend(err.to_compile_error());
	}
	out
}

/// The initializer's first parameter (`w` in `fn game(w: &mut WindowSetup)`).
fn setup_ident(func: &ItemFn) -> syn::Result<Ident> {
	match func.sig.inputs.first() {
		Some(FnArg::Typed(arg)) => match &*arg.pat {
			Pat::Ident(pat) => Ok(pat.ident.clone()),
			other => Err(syn::Error::new_spanned(
				other,
				"#[purple::window]: name the initializer's parameter, e.g. `w: &mut WindowSetup`",
			)),
		},
		_ => Err(syn::Error::new_spanned(
			&func.sig,
			"#[purple::window] goes on a window initializer: `fn name(w: &mut WindowSetup) { … }`",
		)),
	}
}

/// Indices of top-level `let mut name = value;` statements (one plain name,
/// an initializer, no `else`).
fn candidates(block: &Block) -> HashSet<usize> {
	block
		.stmts
		.iter()
		.enumerate()
		.filter(|(_, stmt)| matches!(stmt, Stmt::Local(local) if state_local(local).is_some()))
		.map(|(i, _)| i)
		.collect()
}

/// `let mut name = value;` or `let mut name: Type = value;`: the name and type.
fn state_local(local: &Local) -> Option<(Ident, Option<Type>)> {
	let init = local.init.as_ref()?;
	if init.diverge.is_some() {
		return None;
	}
	let (pat, ty) = match &local.pat {
		Pat::Type(typed) => (&*typed.pat, Some((*typed.ty).clone())),
		pat => (pat, None),
	};
	match pat {
		Pat::Ident(p) if p.mutability.is_some() && p.by_ref.is_none() && p.subpat.is_none() => {
			Some((p.ident.clone(), ty))
		}
		_ => None,
	}
}

#[derive(Clone, Copy)]
enum Binding {
	/// A state local, by the index of its top-level `let mut`.
	State(usize),
	/// Anything else that hides a state local of the same name.
	Plain,
}

/// Where code using a state local runs, which decides how it is reached.
#[derive(Clone)]
enum Access {
	/// The initializer itself: through the setup (`w.vars[name]`).
	Setup,
	/// A listener (or a closure inside one): through its context.
	Listener(Ident),
	/// A listener whose first parameter isn't a plain name.
	UnnamedListener(Span),
	/// A closure in the initializer that isn't a listener.
	OtherClosure,
}

struct Rewriter {
	setup: Ident,
	/// Top-level `let mut` statements to turn into window vars.
	state: HashSet<usize>,
	/// Collect usage only; report no errors.
	dry_run: bool,
	scopes: Vec<HashMap<String, Binding>>,
	access: Vec<Access>,
	/// State locals some listener uses.
	used: HashSet<usize>,
	/// Rewritten uses inside listeners so far, to see whether a listener used state.
	listener_uses: usize,
	errors: Vec<syn::Error>,
}

impl Rewriter {
	fn new(setup: Ident, state: HashSet<usize>, dry_run: bool) -> Self {
		Self {
			setup,
			state,
			dry_run,
			scopes: Vec::new(),
			access: Vec::new(),
			used: HashSet::new(),
			listener_uses: 0,
			errors: Vec::new(),
		}
	}

	fn rewrite_body(&mut self, block: &mut Block) {
		self.scopes.push(HashMap::new());
		self.access.push(Access::Setup);
		for (i, stmt) in block.stmts.iter_mut().enumerate() {
			if self.state.contains(&i)
				&& let Stmt::Local(local) = stmt
				&& let Some((ident, ty)) = state_local(local)
			{
				let init = local.init.as_mut().expect("state locals have an initializer");
				self.visit_expr_mut(&mut init.expr);
				let (setup, value, attrs) = (&self.setup, &init.expr, &local.attrs);
				let span = ident.span();
				let var = match ty {
					Some(ty) => quote_spanned!(span=> #setup.var::<#ty>(#value)),
					None => quote_spanned!(span=> #setup.var(#value)),
				};
				*stmt = parse_quote_spanned!(span=> #(#attrs)* let #ident = #var;);
				self.bind(&ident, Binding::State(i));
				continue;
			}
			self.visit_stmt_in_block(stmt);
		}
		self.access.pop();
		self.scopes.pop();
	}

	fn bind(&mut self, ident: &Ident, binding: Binding) {
		self.scopes
			.last_mut()
			.expect("a scope is open")
			.insert(ident.to_string(), binding);
	}

	fn bind_pat(&mut self, pat: &Pat) {
		let mut names = PatNames(Vec::new());
		names.visit_pat(pat);
		for ident in names.0 {
			self.bind(&ident, Binding::Plain);
		}
	}

	fn lookup(&self, name: &str) -> Option<Binding> {
		self.scopes.iter().rev().find_map(|scope| scope.get(name).copied())
	}

	fn state_of(&self, ident: &Ident) -> Option<usize> {
		match self.lookup(&ident.to_string()) {
			Some(Binding::State(id)) => Some(id),
			_ => None,
		}
	}

	fn error(&mut self, span: Span, message: String) {
		if !self.dry_run {
			self.errors.push(syn::Error::new(span, message));
		}
	}

	/// How a use of state local `ident` is written here, or `None` (with an
	/// error) where it can't be used.
	fn access_state(&mut self, ident: &Ident, id: usize) -> Option<Expr> {
		let span = ident.span();
		match self.access.last().cloned().expect("an access context is open") {
			Access::Setup => {
				let setup = &self.setup;
				Some(parse_quote_spanned!(span=> #setup.vars[#ident]))
			}
			Access::Listener(ctx) => {
				self.used.insert(id);
				self.listener_uses += 1;
				Some(parse_quote_spanned!(span=> #ctx.vars[#ident]))
			}
			Access::UnnamedListener(listener) => {
				self.used.insert(id);
				self.error(
					listener,
					format!(
						"name this listener's first parameter (e.g. `|ctx, ..|`) to use the window state `{ident}` in it"
					),
				);
				None
			}
			Access::OtherClosure => {
				self.error(
					span,
					format!(
						"`{ident}` is window state (a `let mut` that listeners use), so only listeners can use it: \
						 closures written directly after `… .on.<event> +=` or passed to `.add(…)`, and closures \
						 inside them"
					),
				);
				None
			}
		}
	}

	fn visit_stmt_in_block(&mut self, stmt: &mut Stmt) {
		match stmt {
			Stmt::Local(local) => {
				if let Some(init) = &mut local.init {
					self.visit_expr_mut(&mut init.expr);
					if let Some((_, diverge)) = &mut init.diverge {
						self.visit_expr_mut(diverge);
					}
				}
				self.bind_pat(&local.pat);
			}
			Stmt::Macro(stmt) => self.visit_macro_body(&mut stmt.mac),
			// Nested items can't capture locals.
			Stmt::Item(_) => {}
			Stmt::Expr(expr, _) => self.visit_expr_mut(expr),
		}
	}

	fn visit_listener(&mut self, closure: &mut ExprClosure) {
		let ctx = closure.inputs.first().and_then(pat_name);
		self.scopes.push(HashMap::new());
		for input in &closure.inputs {
			self.bind_pat(input);
		}
		self.access.push(match ctx {
			Some(ctx) => Access::Listener(ctx),
			None => Access::UnnamedListener(closure.span()),
		});
		let before = self.listener_uses;
		self.visit_expr_mut(&mut closure.body);
		let used_state = self.listener_uses != before;
		self.access.pop();
		self.scopes.pop();
		// It now captures `Var` handles, which it must own.
		if used_state && closure.capture.is_none() {
			closure.capture = Some(Token![move](closure.or1_token.span()));
		}
	}

	fn visit_other_closure(&mut self, closure: &mut ExprClosure) {
		self.scopes.push(HashMap::new());
		for input in &closure.inputs {
			self.bind_pat(input);
		}
		// Inside a listener a closure runs during the call (or can't outlive
		// it), so it reaches state through the same context.
		let access = match self.access.last().cloned().expect("an access context is open") {
			Access::Setup => Access::OtherClosure,
			inner => inner,
		};
		self.access.push(access);
		self.visit_expr_mut(&mut closure.body);
		self.access.pop();
		self.scopes.pop();
	}

	/// An `if`/`while` condition: `let` bindings are visible from there on.
	fn visit_cond(&mut self, cond: &mut Expr) {
		match cond {
			Expr::Let(expr) => {
				self.visit_expr_mut(&mut expr.expr);
				self.bind_pat(&expr.pat);
			}
			Expr::Binary(expr) if matches!(expr.op, BinOp::And(_)) => {
				self.visit_cond(&mut expr.left);
				self.visit_cond(&mut expr.right);
			}
			other => self.visit_expr_mut(other),
		}
	}

	/// Rewrite inside a macro call whose arguments are comma-separated
	/// expressions; for formatting macros, also `"{name}"` captures. Other
	/// macros can't be looked into: using state there is an error.
	fn visit_macro_body(&mut self, mac: &mut Macro) {
		let name = mac
			.path
			.segments
			.last()
			.map(|s| s.ident.to_string())
			.unwrap_or_default();
		let format = FORMAT_MACROS.contains(&name.as_str());
		let Ok(mut args) = mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated) else {
			self.check_opaque(mac.tokens.clone(), &name);
			return;
		};
		if format {
			self.add_format_captures(&mut args);
		}
		for arg in args.iter_mut() {
			// `name = value` in a formatting macro is a named argument, not an
			// assignment: only the value is an expression.
			if format
				&& let Expr::Assign(assign) = arg
				&& matches!(&*assign.left, Expr::Path(p) if p.path.get_ident().is_some())
			{
				self.visit_expr_mut(&mut assign.right);
				continue;
			}
			self.visit_expr_mut(arg);
		}
		mac.tokens = args.into_token_stream();
	}

	/// `"{hits}"` captures `hits` implicitly; make it an explicit named
	/// argument (`hits = hits`), which the rewrite then turns into a var access.
	fn add_format_captures(&mut self, args: &mut Punctuated<Expr, Token![,]>) {
		let named: HashSet<String> = args
			.iter()
			.filter_map(|arg| match arg {
				Expr::Assign(assign) => match &*assign.left {
					Expr::Path(p) => p.path.get_ident().map(Ident::to_string),
					_ => None,
				},
				_ => None,
			})
			.collect();
		let mut captured = Vec::new();
		for arg in args.iter() {
			if let Expr::Lit(lit) = arg
				&& let syn::Lit::Str(text) = &lit.lit
			{
				for name in format_captures(&text.value()) {
					if !named.contains(&name) && !captured.iter().any(|(n, _)| *n == name) {
						captured.push((name, text.span()));
					}
				}
			}
		}
		for (name, span) in captured {
			let ident = Ident::new(&name, span);
			if self.state_of(&ident).is_some() {
				args.push(parse_quote_spanned!(span=> #ident = #ident));
			}
		}
	}

	fn check_opaque(&mut self, tokens: TokenStream, macro_name: &str) {
		for token in tokens {
			match token {
				TokenTree::Ident(ident) if self.state_of(&ident).is_some() => {
					let message = format!(
						"`{ident}` is window state, but purple can't look inside `{macro_name}!` to rewrite it: \
						 copy it to a local first (`let {ident}_now = {ident};`)"
					);
					self.error(ident.span(), message);
				}
				TokenTree::Group(group) => self.check_opaque(group.stream(), macro_name),
				_ => {}
			}
		}
	}
}

impl VisitMut for Rewriter {
	fn visit_block_mut(&mut self, block: &mut Block) {
		self.scopes.push(HashMap::new());
		for stmt in &mut block.stmts {
			self.visit_stmt_in_block(stmt);
		}
		self.scopes.pop();
	}

	fn visit_item_mut(&mut self, _item: &mut Item) {
		// Nested items can't capture locals.
	}

	fn visit_field_value_mut(&mut self, field: &mut FieldValue) {
		// `Foo { hits }` must become `Foo { hits: ctx.vars[hits] }`.
		let shorthand = field.colon_token.is_none();
		self.visit_expr_mut(&mut field.expr);
		if shorthand {
			let still_same = matches!(
				(&field.member, &field.expr),
				(Member::Named(name), Expr::Path(p)) if p.path.is_ident(name)
			);
			if !still_same {
				field.colon_token = Some(Token![:](field.member.span()));
			}
		}
	}

	fn visit_expr_mut(&mut self, expr: &mut Expr) {
		match expr {
			Expr::Path(path) if path.qself.is_none() => {
				if let Some(ident) = path.path.get_ident().cloned()
					&& let Some(id) = self.state_of(&ident)
					&& let Some(access) = self.access_state(&ident, id)
				{
					*expr = access;
				}
			}
			Expr::Binary(binary)
				if matches!(binary.op, BinOp::AddAssign(_)) && is_event(&binary.left) && is_closure(&binary.right) =>
			{
				self.visit_expr_mut(&mut binary.left);
				if let Expr::Closure(closure) = peel_mut(&mut binary.right) {
					self.visit_listener(closure);
				}
			}
			Expr::MethodCall(call)
				if call.method == "add"
					&& call.args.len() == 1
					&& is_event(&call.receiver)
					&& is_closure(&call.args[0]) =>
			{
				self.visit_expr_mut(&mut call.receiver);
				if let Expr::Closure(closure) = peel_mut(&mut call.args[0]) {
					self.visit_listener(closure);
				}
			}
			Expr::Closure(closure) => self.visit_other_closure(closure),
			Expr::ForLoop(for_loop) => {
				self.visit_expr_mut(&mut for_loop.expr);
				self.scopes.push(HashMap::new());
				self.bind_pat(&for_loop.pat);
				self.visit_block_mut(&mut for_loop.body);
				self.scopes.pop();
			}
			Expr::Match(expr) => {
				self.visit_expr_mut(&mut expr.expr);
				for arm in &mut expr.arms {
					self.scopes.push(HashMap::new());
					self.bind_pat(&arm.pat);
					if let Some((_, guard)) = &mut arm.guard {
						self.visit_expr_mut(guard);
					}
					self.visit_expr_mut(&mut arm.body);
					self.scopes.pop();
				}
			}
			Expr::If(expr) => {
				self.scopes.push(HashMap::new());
				self.visit_cond(&mut expr.cond);
				self.visit_block_mut(&mut expr.then_branch);
				self.scopes.pop();
				if let Some((_, else_branch)) = &mut expr.else_branch {
					self.visit_expr_mut(else_branch);
				}
			}
			Expr::While(expr) => {
				self.scopes.push(HashMap::new());
				self.visit_cond(&mut expr.cond);
				self.visit_block_mut(&mut expr.body);
				self.scopes.pop();
			}
			Expr::Macro(expr) => self.visit_macro_body(&mut expr.mac),
			_ => visit_mut::visit_expr_mut(self, expr),
		}
	}
}

/// Every name a pattern binds.
struct PatNames(Vec<Ident>);

impl Visit<'_> for PatNames {
	fn visit_pat_ident(&mut self, pat: &syn::PatIdent) {
		self.0.push(pat.ident.clone());
		syn::visit::visit_pat_ident(self, pat);
	}
}

/// A closure parameter's name, if it is a plain name (possibly typed).
fn pat_name(pat: &Pat) -> Option<Ident> {
	match pat {
		Pat::Ident(p) => Some(p.ident.clone()),
		Pat::Type(typed) => pat_name(&typed.pat),
		_ => None,
	}
}

fn peel(expr: &Expr) -> &Expr {
	match expr {
		Expr::Paren(inner) => peel(&inner.expr),
		Expr::Group(inner) => peel(&inner.expr),
		other => other,
	}
}

fn peel_mut(expr: &mut Expr) -> &mut Expr {
	match expr {
		Expr::Paren(inner) => peel_mut(&mut inner.expr),
		Expr::Group(inner) => peel_mut(&mut inner.expr),
		other => other,
	}
}

fn is_closure(expr: &Expr) -> bool {
	matches!(peel(expr), Expr::Closure(_))
}

fn is_member(member: &Member, name: &str) -> bool {
	matches!(member, Member::Named(ident) if ident == name)
}

/// `… .on`
fn is_on(expr: &Expr) -> bool {
	matches!(peel(expr), Expr::Field(field) if is_member(&field.member, "on"))
}

/// An event a listener can be added to: `… .on.<event>`,
/// `… .on.message::<T>()`, or `*… .on.message::<T>()`.
fn is_event(expr: &Expr) -> bool {
	match peel(expr) {
		Expr::Field(field) => is_on(&field.base),
		Expr::MethodCall(call) => call.method == "message" && is_on(&call.receiver),
		Expr::Unary(unary) if matches!(unary.op, UnOp::Deref(_)) => is_event(&unary.expr),
		_ => false,
	}
}

/// Names a format string captures implicitly: `{name}`, `{name:?}`, and
/// `name$` widths or precisions like `{:width$}`.
fn format_captures(format: &str) -> Vec<String> {
	let mut names = Vec::new();
	let mut chars = format.char_indices().peekable();
	while let Some((start, c)) = chars.next() {
		if c == '}' {
			continue;
		}
		if c != '{' {
			continue;
		}
		if matches!(chars.peek(), Some((_, '{'))) {
			chars.next();
			continue;
		}
		let rest = &format[start + 1..];
		let Some(end) = rest.find('}') else { break };
		let inner = &rest[..end];
		let (arg, spec) = inner.split_once(':').unwrap_or((inner, ""));
		if is_identifier(arg.trim()) {
			names.push(arg.trim().to_string());
		}
		for part in spec.split('$').take(spec.matches('$').count()) {
			let name: String = part
				.chars()
				.rev()
				.take_while(|c| c.is_alphanumeric() || *c == '_')
				.collect::<Vec<_>>()
				.into_iter()
				.rev()
				.collect();
			if is_identifier(&name) {
				names.push(name);
			}
		}
	}
	names
}

fn is_identifier(s: &str) -> bool {
	let mut chars = s.chars();
	matches!(chars.next(), Some(c) if c.is_alphabetic() || c == '_') && chars.all(|c| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Expand and normalize spacing so assertions can match fragments.
	fn expand_str(source: &str) -> String {
		let item: TokenStream = source.parse().unwrap();
		normalize(&expand(TokenStream::new(), item).to_string())
	}

	fn normalize(s: &str) -> String {
		s.split_whitespace().collect::<Vec<_>>().join(" ")
	}

	fn has(output: &str, fragment: &str) -> bool {
		output.contains(&normalize(fragment))
	}

	#[test]
	fn shared_locals_become_vars() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				let mut pos: Point = Point::ZERO;
				hits += 10;
				w.on.mouse_down += |ctx, _| hits += 1;
				w.on.frame += |c| { draw(pos, hits); };
			}",
		);
		assert!(has(&out, "let hits = w . var (0) ;"), "{out}");
		assert!(has(&out, "let pos = w . var :: < Point > (Point :: ZERO) ;"), "{out}");
		assert!(has(&out, "w . vars [hits] += 10 ;"), "{out}");
		assert!(
			has(&out, "w . on . mouse_down += move | ctx , _ | ctx . vars [hits] += 1"),
			"{out}"
		);
		assert!(has(&out, "draw (c . vars [pos] , c . vars [hits])"), "{out}");
	}

	#[test]
	fn locals_listeners_dont_use_are_left_alone() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut scratch = 1;
				scratch += 1;
				let texture = make();
				w.on.frame += move |ctx| { use_it(&texture); };
			}",
		);
		assert!(has(&out, "let mut scratch = 1 ; scratch += 1 ;"), "{out}");
		assert!(has(&out, "use_it (& texture)"), "{out}");
	}

	#[test]
	fn shadowing_hides_state() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut n = 0;
				w.on.frame += |ctx| {
					n += 1;
					let n = 5;
					take(n);
				};
				w.on.key_down += |ctx, n| take(n);
				w.on.focus += |ctx, on| { for n in 0..3 { take(n); } match x { Some(n) => take(n), _ => take(n) } };
			}",
		);
		assert!(has(&out, "ctx . vars [n] += 1 ; let n = 5 ; take (n) ;"), "{out}");
		assert!(has(&out, "| ctx , n | take (n)"), "{out}");
		assert!(has(&out, "for n in 0 .. 3 { take (n) ; }"), "{out}");
		assert!(has(&out, "Some (n) => take (n) , _ => take (ctx . vars [n])"), "{out}");
	}

	#[test]
	fn if_let_bindings_shadow_only_their_branch() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut v = 0;
				w.on.frame += |ctx| {
					if let Some(v) = maybe() { take(v); } else { take(v); }
				};
			}",
		);
		assert!(
			has(
				&out,
				"if let Some (v) = maybe () { take (v) ; } else { take (ctx . vars [v]) ; }"
			),
			"{out}"
		);
	}

	#[test]
	fn nested_listeners_use_their_own_context() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				w.on.frame += |ctx| {
					ctx.on.key_down += |inner, key| hits += 1;
					let total: u32 = list.iter().map(|x| x + hits).sum();
				};
			}",
		);
		assert!(
			has(
				&out,
				"ctx . on . key_down += move | inner , key | inner . vars [hits] += 1"
			),
			"{out}"
		);
		assert!(has(&out, "map (| x | x + ctx . vars [hits])"), "{out}");
	}

	#[test]
	fn add_and_message_events_are_listeners() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut got = 0;
				*w.on.message::<Ping>() += |ctx, ping| got += ping.0;
				let sub = w.on.frame.add(|ctx| got += 1);
				let other = w.on.message::<Pong>().add(|ctx, _| got = 0);
			}",
		);
		assert!(
			has(
				&out,
				"* w . on . message :: < Ping > () += move | ctx , ping | ctx . vars [got] += ping . 0"
			),
			"{out}"
		);
		assert!(
			has(&out, "w . on . frame . add (move | ctx | ctx . vars [got] += 1)"),
			"{out}"
		);
		assert!(has(&out, "add (move | ctx , _ | ctx . vars [got] = 0)"), "{out}");
	}

	#[test]
	fn struct_shorthand_gets_a_field_value() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				w.on.frame += |ctx| send(Score { hits });
			}",
		);
		assert!(has(&out, "Score { hits : ctx . vars [hits] }"), "{out}");
	}

	#[test]
	fn format_macros_are_rewritten_including_captures() {
		let out = expand_str(
			r#"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				let mut width = 4;
				w.on.frame += |ctx| {
					println!("{} {hits} {hits:?} {:>width$}", hits, 7);
					let s = format!("{other}", other = hits);
				};
			}"#,
		);
		assert!(
			has(
				&out,
				r#"println ! ("{} {hits} {hits:?} {:>width$}" , ctx . vars [hits] , 7 , hits = ctx . vars [hits] , width = ctx . vars [width])"#
			),
			"{out}"
		);
		assert!(
			has(&out, r#"format ! ("{other}" , other = ctx . vars [hits])"#),
			"{out}"
		);
	}

	#[test]
	fn using_state_in_another_closure_is_an_error() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				w.on.frame += |ctx| hits += 1;
				std::thread::spawn(move || hits);
			}",
		);
		assert!(out.contains("compile_error"), "{out}");
		assert!(out.contains("only listeners can use it"), "{out}");
	}

	#[test]
	fn unnamed_listener_context_is_an_error() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				w.on.frame += |_| hits += 1;
			}",
		);
		assert!(out.contains("name this listener's first parameter"), "{out}");
	}

	#[test]
	fn opaque_macros_using_state_are_an_error() {
		let out = expand_str(
			"fn game(w: &mut WindowSetup) {
				let mut hits = 0;
				w.on.frame += |ctx| { hits += 1; let v = vec![hits; 3]; };
			}",
		);
		assert!(out.contains("can't look inside `vec!`"), "{out}");
	}

	#[test]
	fn wrong_item_or_arguments_are_errors() {
		assert!(expand_str("struct NotAFunction;").contains("goes on a window initializer"));
		assert!(expand_str("fn no_params() {}").contains("goes on a window initializer"));
		let item: TokenStream = "fn game(w: &mut WindowSetup) {}".parse().unwrap();
		let out = expand(quote!(oops), item).to_string();
		assert!(out.contains("takes no arguments"), "{out}");
	}

	#[test]
	fn format_capture_parsing() {
		assert_eq!(
			format_captures("{a} {{b}} {} {0} {c:?} {:w$} {:.p$} {d:>x$.y$}"),
			["a", "c", "w", "p", "d", "x", "y"]
		);
	}
}

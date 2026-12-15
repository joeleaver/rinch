//! What a closure built by `rsx!` captures, and which of those captures need a
//! shadow clone.
//!
//! # Why any of this exists
//!
//! Every closure `rsx!` emits is a `move` closure that must be `'static` — a
//! `show_dom` branch, a `match_dom` arm, a `for_each_dom` view, an effect body,
//! a registered event handler. A `move` closure captures **by value**, even
//! where its body only reads through a reference, and the closures are
//! *constructed* whether or not they ever run: `show_dom` takes `then_fn` **and**
//! `else_fn`, so both branches of an `if` consume what they name. A non-`Copy`
//! value mentioned by two of them is therefore a genuine E0382/E0507 — correct
//! Rust, but a rule the author of an `if`/`else` has no reason to expect, since
//! only one branch ever renders.
//!
//! The remedy is the one this module has always applied to a `for` loop's
//! iterator expression (issue #26 part 3+4): give each construction site its own
//! `let x = x.clone();` shadow, so the site's closure captures the shadow and the
//! original stays where it was. [`shadow_clones`] emits those bindings and
//! [`wrap_site`] wraps a closure expression in the block that holds them. Issue
//! #223 extends the same mechanism to `if`/`else`, `match`, the `for` key/view
//! closures, reactive attributes and reactive text.
//!
//! # What must never happen
//!
//! Cloning a value that did not need it can turn working code into an E0599, so
//! a shadow is only ever emitted where the value is **provably `Copy` today**:
//!
//! - **Contested between sibling sites** ([`contested_names`]) — two `move`
//!   closures of one construct both name it, so it is moved twice today unless
//!   it is `Copy`.
//! - **Captured from outside a repeatable body**
//!   (`DomCodegenContext::site_shadows`) — the site sits inside a branch /
//!   arm / view / effect closure that runs more than once, so constructing a
//!   `'static` `move` closure from it moves out of an `Fn`/`FnMut` capture
//!   today unless it is `Copy`.
//!
//! Either way the code being "fixed" does not compile without the shadow, and
//! the code that does compile without it is left alone: a value named by a
//! single branch is still moved, not cloned, and a value bound *inside* the
//! repeatable body is a fresh local on every run and is never touched.

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::visit::Visit;

use super::block_items::{macro_rules_name, value_item_names};
use super::macro_args::{KnownMacro, format_string_names, known_macro, known_macro_args};

/// Collect simple identifier references in `expr` that look like captures of
/// the surrounding scope (local variables / function parameters), as a fix for
/// the nested `if { for { ... } }` capture conflict (issue #26 part 3+4).
///
/// **Heuristics** — we don't have type info in the macro, so this filters
/// based on naming conventions:
///
/// - Single-segment path expressions only (`foo`, not `foo::bar` or `Module::FOO`)
/// - Identifier's first character must be lowercase (filters out PascalCase types
///   like `String`, `Vec`, user-defined `MyStruct`)
/// - Excludes Rust keywords/literals (`self`, `true`, `false`)
/// - Excludes macro-internal names (anything starting with `__`)
/// - Excludes identifiers introduced by closure parameters or `let` bindings
///   inside the expression itself (issue #32 — `.filter(|b| b % 4 == 0)` must
///   not shadow a non-existent outer `b`). Scope-tracked via a stack pushed on
///   `Closure` / `Block` entry and popped on exit.
/// - Excludes identifiers bound by `if let` / `while let` (incl. `&&`
///   let-chains) patterns, `for` loop patterns and `match` arm patterns, each
///   scoped to the branch that can actually see them — the `if let` analogue of
///   the #32 fix.
/// - Excludes anything inside a nested item (`fn`, `struct`, `impl`): an item
///   cannot capture, and its parameters are not names of the enclosing scope.
/// - Excludes the names a block's own items declare (`static`, `const`, `fn`,
///   a unit or tuple `struct`) throughout that block (issue #3585): a `let` shadow of a
///   static is E0530 whatever its type. A static declared outside the
///   expression is out of the macro's sight, so a **lowercase** one is still
///   taken for a variable (it already trips `non_upper_case_globals`).
///
/// The collected list is used to emit `let #id = #id.clone();` shadow bindings
/// before the inner `move ||` closure is constructed. Cloning Copy types via
/// `.clone()` is a no-op; the shadow only matters for non-Copy values like
/// `String`. Types that don't impl `Clone` will still fail with a clear error
/// pointing at the field — same behaviour as user code calling `.clone()` directly.
///
/// Inside a macro invocation, which `syn` models as an opaque token stream,
/// only the std macros [`super::macro_args::known_macro`] lists are read (issue
/// #3574): their expression arguments, a format string's inline `{name}`s, and
/// the value (not the name) of a `name = value` argument. A field chain there
/// (`cfg.step`) does not collect its root. Any other macro is skipped, and so
/// is a known name whose body std's macro would reject or that a
/// `macro_rules!` in the expression redefines (issue #3585). Both
/// are the safe direction to err — a missed capture leaves today's error in
/// place rather than inventing a binding that doesn't exist, or cloning a
/// value that is not `Clone` whose `Copy` field was all the closure took.
pub(crate) fn collect_capture_idents(expr: &syn::Expr) -> Vec<syn::Ident> {
    collect(expr, true)
}

/// [`collect_capture_idents`] as it was before it read macro arguments (issue
/// #3574), for the one site that clones every capture whatever it is: a `for`
/// loop's collection closure.
pub(crate) fn collect_capture_idents_outside_macros(expr: &syn::Expr) -> Vec<syn::Ident> {
    collect(expr, false)
}

fn collect(expr: &syn::Expr, read_macros: bool) -> Vec<syn::Ident> {
    let mut collector = Collector {
        idents: Vec::new(),
        seen: HashSet::new(),
        locals: Vec::new(),
        macros: Vec::new(),
        in_macro: 0,
        read_macros,
    };
    collector.visit_expr(expr);
    collector.idents
}

/// The captures of an already-generated closure body.
///
/// Codegen builds a body out of the user's RSX before it knows what to shadow,
/// so the analysis runs over the emitted tokens: they are the same user
/// expressions, plus scaffolding the heuristics above already ignore (every
/// generated binding is `__`-prefixed, every runtime path is multi-segment).
///
/// Tokens that don't parse as a block expression yield no captures, which is
/// exactly today's behaviour — no shadows, no new errors.
pub(crate) fn collect_body_captures(body: &TokenStream2) -> Vec<syn::Ident> {
    match syn::parse2::<syn::Expr>(quote! { { #body } }) {
        Ok(expr) => collect_capture_idents(&expr),
        Err(_) => Vec::new(),
    }
}

/// The names referenced by two or more of `sites`.
///
/// Each site is one `move` closure of a single construct, and every one of them
/// is constructed — an `if`'s condition/then/else, a `match`'s discriminant and
/// every arm, a `for`'s collection/key/view. A name in two of those lists is
/// moved twice today, so it is `Copy` or the code does not compile.
pub(crate) fn contested_names(sites: &[&[syn::Ident]]) -> HashSet<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut shared: HashSet<String> = HashSet::new();
    for site in sites {
        // One site naming a value twice is not a conflict with itself.
        let mut site_names: HashSet<String> = HashSet::new();
        for id in site.iter() {
            site_names.insert(id.to_string());
        }
        for name in site_names {
            if !seen.insert(name.clone()) {
                shared.insert(name);
            }
        }
    }
    shared
}

/// `let mut x = Clone::clone(&x);` for each ident, in source order.
///
/// `mut` (with the lint silenced) because the shadow stands in for the original
/// everywhere the closure uses it, including a mutating use.
pub(crate) fn shadow_clones<'a>(idents: impl IntoIterator<Item = &'a syn::Ident>) -> TokenStream2 {
    let binds: Vec<TokenStream2> = idents
        .into_iter()
        .map(|id| quote! { #[allow(unused_mut)] let mut #id = ::std::clone::Clone::clone(&#id); })
        .collect();
    quote! { #(#binds)* }
}

/// Put `closure` in a block that shadow-clones first, so the closure captures
/// the shadows and the enclosing scope keeps its own values.
///
/// A construction site with nothing to shadow is emitted unchanged.
pub(crate) fn wrap_site(shadows: &TokenStream2, closure: TokenStream2) -> TokenStream2 {
    if shadows.is_empty() {
        closure
    } else {
        quote! { { #shadows #closure } }
    }
}

/// Whether `expr` is a `move` closure written by the user.
///
/// Only a `move` closure captures by value, so only a `move` closure moves a
/// value out of the `FnMut` effect that reconstructs it on every fire. A
/// borrowing closure is left alone — cloning for it could break code that
/// compiles today.
pub(crate) fn is_move_closure(expr: &syn::Expr) -> bool {
    matches!(expr, syn::Expr::Closure(c) if c.capture.is_some())
}

struct Collector {
    idents: Vec<syn::Ident>,
    seen: HashSet<String>,
    /// Stack of locally-bound identifier frames. Each frame holds names
    /// introduced by a closure's params or by `let` bindings inside a block.
    /// `is_locally_bound` checks every frame; frames pop in LIFO order on
    /// scope exit.
    locals: Vec<HashSet<String>>,
    /// The `macro_rules!` each enclosing block has defined so far, innermost
    /// last: an invocation by that bare name is the user's macro, not std's.
    macros: Vec<HashSet<String>>,
    /// How many known macros' arguments the walk is inside (see
    /// `visit_macro`).
    in_macro: usize,
    /// Whether known macros' arguments are read at all.
    read_macros: bool,
}

impl Collector {
    fn visit_macro_arg(&mut self, arg: &syn::Expr) {
        self.in_macro += 1;
        self.visit_expr(arg);
        self.in_macro -= 1;
    }

    fn is_locally_bound(&self, name: &str) -> bool {
        self.locals.iter().any(|frame| frame.contains(name))
    }

    /// Whether `mac` invokes, by its bare name, a `macro_rules!` defined
    /// earlier in the expression (issue #3585).
    fn is_user_macro(&self, mac: &syn::Macro) -> bool {
        mac.path.get_ident().is_some_and(|id| {
            let name = id.to_string();
            self.macros.iter().any(|frame| frame.contains(&name))
        })
    }

    /// Scan an `if`/`while` condition that may introduce `let` bindings
    /// (`if let`, `while let`, and `&&` let-chains). Each scrutinee
    /// expression is visited so its identifiers resolve against the
    /// *current* scope — which already includes bindings from earlier links
    /// of a let-chain (`if let Some(x) = a && x > 0`) — while the names
    /// bound by each pattern are added to the top `locals` frame so the
    /// branch body (pushed by the caller) skips them. A plain boolean
    /// condition just falls through to a normal visit.
    fn scan_cond(&mut self, cond: &syn::Expr) {
        match cond {
            syn::Expr::Let(let_expr) => {
                self.visit_expr(&let_expr.expr);
                if let Some(frame) = self.locals.last_mut() {
                    collect_pat_idents(&let_expr.pat, frame);
                }
            }
            syn::Expr::Binary(bin) if matches!(bin.op, syn::BinOp::And(_)) => {
                self.scan_cond(&bin.left);
                self.scan_cond(&bin.right);
            }
            other => self.visit_expr(other),
        }
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        // Only single-segment paths with no generics / no leading `::`.
        if expr.qself.is_some()
            || expr.path.leading_colon.is_some()
            || expr.path.segments.len() != 1
        {
            syn::visit::visit_expr_path(self, expr);
            return;
        }
        let seg = &expr.path.segments[0];
        if !seg.arguments.is_none() {
            syn::visit::visit_expr_path(self, expr);
            return;
        }
        let name = seg.ident.to_string();
        let first = name.chars().next().unwrap_or('_');
        let is_likely_local = first.is_ascii_lowercase()
            && !name.starts_with("__")
            && !matches!(name.as_str(), "self" | "true" | "false");
        if is_likely_local && !self.is_locally_bound(&name) && self.seen.insert(name) {
            self.idents.push(seg.ident.clone());
        }
        syn::visit::visit_expr_path(self, expr);
    }

    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        // Inside a macro argument a field chain on a name (`cfg.step`) is not
        // a capture of the name (see `visit_macro`).
        let mut base = &*field.base;
        loop {
            base = match base {
                syn::Expr::Field(inner) => &inner.base,
                syn::Expr::Paren(paren) => &paren.expr,
                syn::Expr::Group(group) => &group.expr,
                _ => break,
            };
        }
        if self.in_macro > 0 && matches!(base, syn::Expr::Path(_)) {
            return;
        }
        syn::visit::visit_expr_field(self, field);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        // Only visit the receiver — method names are not captures.
        self.visit_expr(&call.receiver);
        for arg in &call.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        // Skip the function expression if it's a plain path (the function
        // name), only descend into arguments. Function names aren't moved.
        if !matches!(*call.func, syn::Expr::Path(_)) {
            self.visit_expr(&call.func);
        }
        for arg in &call.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        // Closure params bind names visible only inside the body — e.g. the
        // `b` in `.filter(|b| b % 4 == 0)`. Push a frame for the duration of
        // the closure so `visit_expr_path` skips them.
        let mut frame = HashSet::new();
        for input in &closure.inputs {
            collect_pat_idents(input, &mut frame);
        }
        self.locals.push(frame);
        syn::visit::visit_expr_closure(self, closure);
        self.locals.pop();
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        // Each block introduces a scope for any `let` bindings within it, and
        // its items' names are not variables anywhere in it (issue #3585).
        self.locals.push(value_item_names(block));
        self.macros.push(HashSet::new());
        for stmt in &block.stmts {
            if let Some(name) = macro_rules_name(stmt)
                && let Some(frame) = self.macros.last_mut()
            {
                frame.insert(name);
            }
            self.visit_stmt(stmt);
        }
        self.macros.pop();
        self.locals.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        // Visit the init expression **first** — names in the RHS resolve
        // against the *outer* scope (`let x = x + 1` reads outer `x`), so
        // the new binding only enters scope after the init runs.
        if let Some(init) = &local.init {
            self.visit_expr(&init.expr);
            if let Some((_, diverge)) = &init.diverge {
                self.visit_expr(diverge);
            }
        }
        if let Some(frame) = self.locals.last_mut() {
            collect_pat_idents(&local.pat, frame);
        }
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        // `if let PAT = scrutinee { then } else { else }` binds the names in
        // `PAT` only within `then` — NOT the scrutinee and NOT the else
        // branch. The default visitor doesn't know this, so it would treat
        // those names as outer captures and emit `let name = name.clone();`
        // for a binding that doesn't exist (the `if let` analogue of #32).
        // A plain `if cond` leaves the pushed frame empty and is unaffected.
        self.locals.push(HashSet::new());
        self.scan_cond(&node.cond);
        self.visit_block(&node.then_branch);
        self.locals.pop();
        if let Some((_, else_branch)) = &node.else_branch {
            self.visit_expr(else_branch);
        }
    }

    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        // `while let PAT = scrutinee { body }` — same scoping as `if let`,
        // with the pattern visible in the body.
        self.locals.push(HashSet::new());
        self.scan_cond(&node.cond);
        self.visit_block(&node.body);
        self.locals.pop();
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        // `for x in xs { .. }` binds `x` in the body only. The iterator
        // expression is visited in the *outer* scope, as an initialiser is.
        self.visit_expr(&node.expr);
        let mut frame = HashSet::new();
        collect_pat_idents(&node.pat, &mut frame);
        self.locals.push(frame);
        self.visit_block(&node.body);
        self.locals.pop();
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        // A `match` arm pattern binds names visible in the arm's guard and
        // body only. The scrutinee is visited by `visit_expr_match` in the
        // outer scope, so we only scope the arm here.
        let mut frame = HashSet::new();
        collect_pat_idents(&arm.pat, &mut frame);
        self.locals.push(frame);
        if let Some((_, guard)) = &arm.guard {
            self.visit_expr(guard);
        }
        self.visit_expr(&arm.body);
        self.locals.pop();
    }

    fn visit_item(&mut self, _item: &'ast syn::Item) {
        // An item declared inside a body (`fn helper(a: u32) { .. }`) captures
        // nothing, and its own parameters are not names of the enclosing scope.
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // Only a known std macro's arguments are read (issue #3574), and of
        // them only what a `move` closure captures **whole**: a bare name, a
        // method receiver, a format string's inline `{name}`. A field chain
        // (`cfg.step`) captures only that place, which compiles today when
        // the field is `Copy` even if `cfg` is not `Clone`, so its root is
        // never shadow-cloned from inside a macro.
        if !self.read_macros || self.is_user_macro(mac) {
            return;
        }
        let Some(kind) = known_macro(mac) else {
            return;
        };
        let Some(args) = known_macro_args(mac, &kind) else {
            return;
        };
        let format_at = match kind {
            KnownMacro::Args { format_at, .. } => format_at,
            KnownMacro::Vec | KnownMacro::Matches => None,
        };
        let mut named = HashSet::new();
        let mut inline: Vec<(String, proc_macro2::Span)> = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let after_format = format_at.is_some_and(|at| i > at);
            match arg {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(lit),
                    ..
                }) if Some(i) == format_at => {
                    let names = format_string_names(&lit.value());
                    inline.extend(names.into_iter().map(|name| (name, lit.span())));
                }
                // `name = value`: `name` is the argument's, not a variable.
                syn::Expr::Assign(assign) if after_format => {
                    if let syn::Expr::Path(path) = &*assign.left
                        && let Some(id) = path.path.get_ident()
                    {
                        named.insert(id.to_string());
                    }
                    self.visit_macro_arg(&assign.right);
                }
                _ => self.visit_macro_arg(arg),
            }
        }
        for (name, span) in inline {
            if !named.contains(&name) {
                let path = syn::ExprPath {
                    attrs: Vec::new(),
                    qself: None,
                    path: syn::Ident::new(&name, span).into(),
                };
                self.visit_expr_path(&path);
            }
        }
    }
}

/// Add every identifier *bound by* `pat` to `out`. Walks tuple/struct/tuple-struct
/// and or-patterns; ignores paths/literals/wildcards/ranges (those don't bind).
///
/// Used to determine which names a closure's params or a `let` introduces, so the
/// capture scanner can skip them.
pub(crate) fn collect_pat_idents(pat: &syn::Pat, out: &mut HashSet<String>) {
    let mut idents = Vec::new();
    collect_pat_ident_tokens(pat, &mut idents);
    out.extend(idents.iter().map(|id| id.to_string()));
}

/// The identifiers a pattern binds, as the pattern's **own tokens** — spans,
/// and so hygiene, intact.
///
/// For emitting code that names a binding (issue #394's `let _ = &name;`): a
/// name rebuilt from its string at `Span::call_site()` does not resolve to a
/// binding that came in through a user's `macro_rules!` fragment (`for $it in
/// …`), and fails with E0425. An or-pattern contributes every alternative's
/// copy; callers that emit once per name dedup.
pub(crate) fn collect_pat_ident_tokens(pat: &syn::Pat, out: &mut Vec<syn::Ident>) {
    use syn::Pat;
    match pat {
        Pat::Ident(pat_ident) => {
            out.push(pat_ident.ident.clone());
            if let Some((_, sub)) = &pat_ident.subpat {
                collect_pat_ident_tokens(sub, out);
            }
        }
        Pat::Tuple(t) => {
            for p in &t.elems {
                collect_pat_ident_tokens(p, out);
            }
        }
        Pat::TupleStruct(t) => {
            for p in &t.elems {
                collect_pat_ident_tokens(p, out);
            }
        }
        Pat::Struct(s) => {
            for field in &s.fields {
                collect_pat_ident_tokens(&field.pat, out);
            }
        }
        Pat::Or(o) => {
            for p in &o.cases {
                collect_pat_ident_tokens(p, out);
            }
        }
        Pat::Reference(r) => collect_pat_ident_tokens(&r.pat, out),
        Pat::Paren(p) => collect_pat_ident_tokens(&p.pat, out),
        Pat::Slice(s) => {
            for p in &s.elems {
                collect_pat_ident_tokens(p, out);
            }
        }
        Pat::Type(t) => collect_pat_ident_tokens(&t.pat, out),
        // No-binding patterns:
        // - Wild, Lit, Range, Rest, Path, Const, Macro, Verbatim
        _ => {}
    }
}

/// Whether a branch's pattern binds a value its body could read (issue #2105).
///
/// Such a branch is rebuilt when its scrutinee's reactive reads change while it
/// keeps matching (`show_dom_rebinding` / `match_dom_rebinding`); one that binds
/// nothing is built once per selection, as before.
///
/// A bare identifier is ambiguous in a pattern: `name` binds, but `None` or an
/// imported unit variant or constant matches by value. Like rustc's own
/// `non_snake_case` convention, one that starts with an uppercase letter and
/// carries no `ref`, `mut` or `@` is taken as a path, not a binding. Getting
/// that wrong one way costs a rebuild the branch did not need; the other way
/// (an uppercase binding) keeps today's build-once behaviour for that branch.
/// A macro or unparsed pattern is assumed to bind.
pub(crate) fn pattern_binds_a_value(pat: &syn::Pat) -> bool {
    use syn::Pat;
    match pat {
        Pat::Ident(pat_ident) => {
            let starts_upper = pat_ident
                .ident
                .to_string()
                .chars()
                .next()
                .is_some_and(char::is_uppercase);
            pat_ident.by_ref.is_some()
                || pat_ident.mutability.is_some()
                || pat_ident.subpat.is_some()
                || !starts_upper
        }
        Pat::Tuple(t) => t.elems.iter().any(pattern_binds_a_value),
        Pat::TupleStruct(t) => t.elems.iter().any(pattern_binds_a_value),
        Pat::Struct(s) => s.fields.iter().any(|f| pattern_binds_a_value(&f.pat)),
        Pat::Or(o) => o.cases.iter().any(pattern_binds_a_value),
        Pat::Reference(r) => pattern_binds_a_value(&r.pat),
        Pat::Paren(p) => pattern_binds_a_value(&p.pat),
        Pat::Slice(s) => s.elems.iter().any(pattern_binds_a_value),
        Pat::Type(t) => pattern_binds_a_value(&t.pat),
        Pat::Macro(_) | Pat::Verbatim(_) => true,
        // Wild, Lit, Range, Rest, Path, Const: no binding.
        _ => false,
    }
}

#[cfg(test)]
#[path = "captures_tests.rs"]
mod tests;

//! The places of a `for` item that one closure-construction site names
//! (issue #3127).
//!
//! A `move` closure in edition 2021 captures *places*, not variables: one that
//! reads `chip.name` takes `chip.name` and leaves `chip.id` where it was. Two
//! sites of one view body that name overlapping places (`chip.name` and
//! `chip.name`, or `chip` and `chip.name`) both move it; two sites naming
//! disjoint places (`chip.id` and `chip.name`) compile today.
//! [`super::view_items`] decides from these places which sites read the item
//! from a clone made at the top of the view.
//!
//! The walk may err in **either** direction without breaking code that
//! compiles: a place it reports that the closure does not capture can only add
//! a clone of the whole binding (same type, same value), and a place it misses
//! leaves that site as it was. So it reads every macro body it can: a body
//! that parses as comma-separated expressions is walked like code (with a
//! format string's inline `{name}` arguments), and any other body names the
//! whole binding wherever its name appears as a token.

use std::collections::HashSet;

use proc_macro2::{TokenStream as TokenStream2, TokenTree};
use syn::punctuated::Punctuated;
use syn::visit::Visit;

use super::captures::collect_pat_idents;

/// A place rooted at an item name: `chip.name` is `chip` with path `["name"]`,
/// and the whole item is an empty path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) root: String,
    pub(crate) path: Vec<String>,
}

impl Place {
    /// The whole binding `root`.
    pub(crate) fn whole(root: &str) -> Self {
        Self {
            root: root.to_string(),
            path: Vec::new(),
        }
    }

    /// Whether moving one of the two takes some of the other: the same root,
    /// and one path a prefix of the other.
    pub(crate) fn overlaps(&self, other: &Place) -> bool {
        self.root == other.root && self.path.iter().zip(&other.path).all(|(a, b)| a == b)
    }
}

/// The places rooted at one of `items` that `site` names, in source order.
/// `site` is an expression as codegen emits it; one that does not parse is
/// taken to name each of `items` its tokens spell, whole.
pub(crate) fn item_places(site: &TokenStream2, items: &HashSet<String>) -> Vec<Place> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut walk = PlaceWalk {
        items,
        locals: Vec::new(),
        places: Vec::new(),
    };
    match syn::parse2::<syn::Expr>(site.clone()) {
        Ok(expr) => walk.visit_expr(&expr),
        Err(_) => walk.scan_tokens(site.clone()),
    }
    walk.places
}

struct PlaceWalk<'a> {
    items: &'a HashSet<String>,
    /// Names bound inside the site (closure parameters, `let`s, arm, loop and
    /// `if let` patterns), innermost last: a use of one of those is not the item.
    locals: Vec<HashSet<String>>,
    places: Vec<Place>,
}

impl PlaceWalk<'_> {
    /// Whether `name` is an item name the site can see.
    fn item(&self, name: &str) -> bool {
        self.items.contains(name) && !self.locals.iter().any(|frame| frame.contains(name))
    }

    fn with_frame(&mut self, frame: HashSet<String>, f: impl FnOnce(&mut Self)) {
        self.locals.push(frame);
        f(self);
        self.locals.pop();
    }

    /// A token stream that is not an expression: each item name it spells as
    /// a bare identifier (not after `.` or `::`) names the whole binding. An
    /// over-approximation, which costs at most a clone.
    fn scan_tokens(&mut self, tokens: TokenStream2) {
        let mut after_path_sep = false;
        for tree in tokens {
            match &tree {
                TokenTree::Group(group) => self.scan_tokens(group.stream()),
                TokenTree::Ident(ident) => {
                    let name = ident.to_string();
                    if !after_path_sep && self.item(&name) {
                        self.places.push(Place::whole(&name));
                    }
                }
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
            after_path_sep =
                matches!(&tree, TokenTree::Punct(p) if p.as_char() == '.' || p.as_char() == ':');
        }
    }

    /// The `{name}` / `{name:…}` arguments a format string captures inline.
    /// They name a whole binding, never a field.
    fn scan_format_string(&mut self, lit: &syn::LitStr) {
        let text = lit.value();
        let mut rest = text.as_str();
        while let Some(open) = rest.find('{') {
            rest = &rest[open + 1..];
            if let Some(stripped) = rest.strip_prefix('{') {
                rest = stripped; // `{{` is a literal brace
                continue;
            }
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            if self.item(&rest[..end]) {
                self.places.push(Place::whole(&rest[..end]));
            }
        }
    }

    /// An `if`/`while` condition: each scrutinee is read in the scope so far,
    /// and each `let` pattern's names join the top frame, which the caller
    /// keeps for the branch body.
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

    /// A field chain `root.a.b` on an item root: record it. `false` when the
    /// chain's base is not an item.
    fn field_chain(&mut self, expr: &syn::Expr) -> bool {
        let mut members = Vec::new();
        let mut base = expr;
        loop {
            base = match base {
                syn::Expr::Field(field) => {
                    members.push(member_name(&field.member));
                    &field.base
                }
                // `(chip).name` captures `chip.name`, as rustc reads it.
                syn::Expr::Paren(paren) => &paren.expr,
                syn::Expr::Group(group) => &group.expr,
                _ => break,
            };
        }
        let syn::Expr::Path(path) = base else {
            return false;
        };
        let Some(root) = single_segment(path) else {
            return false;
        };
        if !self.item(&root) {
            return false;
        }
        members.reverse();
        self.places.push(Place {
            root,
            path: members,
        });
        true
    }
}

impl<'ast> Visit<'ast> for PlaceWalk<'_> {
    fn visit_expr(&mut self, expr: &'ast syn::Expr) {
        match expr {
            syn::Expr::Path(path) => {
                if let Some(name) = single_segment(path)
                    && self.item(&name)
                {
                    self.places.push(Place::whole(&name));
                }
            }
            syn::Expr::Field(field) => {
                if !self.field_chain(expr) {
                    self.visit_expr(&field.base);
                }
            }
            _ => syn::visit::visit_expr(self, expr),
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let parser = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
        let Ok(args) = mac.parse_body_with(parser) else {
            self.scan_tokens(mac.tokens.clone());
            return;
        };
        let format_at = mac
            .path
            .segments
            .last()
            .and_then(|seg| format_string_position(&seg.ident.to_string()));
        for (i, arg) in args.iter().enumerate() {
            if Some(i) == format_at
                && let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(lit),
                    ..
                }) = arg
            {
                self.scan_format_string(lit);
            }
            self.visit_expr(arg);
        }
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        let mut frame = HashSet::new();
        for input in &closure.inputs {
            collect_pat_idents(input, &mut frame);
        }
        self.with_frame(frame, |walk| walk.visit_expr(&closure.body));
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.with_frame(HashSet::new(), |walk| {
            for stmt in &block.stmts {
                walk.visit_stmt(stmt);
            }
        });
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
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
        self.with_frame(HashSet::new(), |walk| {
            walk.scan_cond(&node.cond);
            walk.visit_block(&node.then_branch);
        });
        if let Some((_, else_branch)) = &node.else_branch {
            self.visit_expr(else_branch);
        }
    }

    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        self.with_frame(HashSet::new(), |walk| {
            walk.scan_cond(&node.cond);
            walk.visit_block(&node.body);
        });
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        self.visit_expr(&node.expr);
        let mut frame = HashSet::new();
        collect_pat_idents(&node.pat, &mut frame);
        self.with_frame(frame, |walk| walk.visit_block(&node.body));
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        let mut frame = HashSet::new();
        collect_pat_idents(&arm.pat, &mut frame);
        self.with_frame(frame, |walk| {
            if let Some((_, guard)) = &arm.guard {
                walk.visit_expr(guard);
            }
            walk.visit_expr(&arm.body);
        });
    }

    fn visit_item(&mut self, _item: &'ast syn::Item) {
        // A nested item captures nothing.
    }
}

/// The std macros whose format string sits at a known position, which the
/// walk scans for inline `{name}` arguments.
const FORMAT_MACROS: &[(&str, usize)] = &[
    ("format", 0),
    ("format_args", 0),
    ("print", 0),
    ("println", 0),
    ("eprint", 0),
    ("eprintln", 0),
    ("panic", 0),
    ("unreachable", 0),
    ("todo", 0),
    ("unimplemented", 0),
    ("assert", 1),
    ("debug_assert", 1),
    ("write", 1),
    ("writeln", 1),
];

/// Where the format string of a macro named `name` is, if it is one of
/// [`FORMAT_MACROS`].
fn format_string_position(name: &str) -> Option<usize> {
    FORMAT_MACROS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, at)| *at)
}

/// The name of a single-segment path with no generics, such as `chip`.
fn single_segment(expr: &syn::ExprPath) -> Option<String> {
    let path = &expr.path;
    (expr.qself.is_none()
        && path.leading_colon.is_none()
        && path.segments.len() == 1
        && path.segments[0].arguments.is_none())
    .then(|| path.segments[0].ident.to_string())
}

fn member_name(member: &syn::Member) -> String {
    match member {
        syn::Member::Named(id) => id.to_string(),
        syn::Member::Unnamed(index) => index.index.to_string(),
    }
}

#[cfg(test)]
#[path = "item_places_tests.rs"]
mod tests;

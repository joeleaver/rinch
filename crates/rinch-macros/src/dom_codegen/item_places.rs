//! The places of a `for` item that one closure-construction site names, and
//! rewriting a site to read a cloned place instead (issue #3127).
//!
//! A `move` closure in edition 2021 captures *places*, not variables: one that
//! reads `chip.name` takes `chip.name` and leaves `chip.id` where it was. Two
//! sites of one view body that name overlapping places (`chip.name` and
//! `chip.name`, or `chip` and `chip.name`) both move it, which compiles only
//! when that place is `Copy`; two sites naming disjoint places (`chip.id` and
//! `chip.name`) compile today and are left alone.
//!
//! The fix clones the narrowest place that is contested, never more: a site
//! that names `chip.name` gets `let __rinch_itemN = Clone::clone(&chip.name);`
//! and its `chip.name` becomes `__rinch_itemN`. Cloning the whole `chip` there
//! would borrow all of it, which fails when the view has already moved another
//! field out of it (`let name = chip.name;`) — code that compiles today.
//!
//! Unlike [`super::captures::collect_capture_idents`], this walk looks inside a
//! macro whose arguments parse as comma-separated expressions, including a
//! format string's inline `{name}` arguments: `format!("Remove {}", chip.name)`
//! is the commonest way to name an item field in an attribute. A macro whose
//! arguments do not parse is skipped, by the walk and by the rewrite alike: a
//! place missed there leaves today's error, never a new one.

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::punctuated::Punctuated;
use syn::visit_mut::VisitMut;

use super::captures::collect_pat_idents;

/// A place rooted at an item name: `chip.name` is `chip` with path `["name"]`,
/// and the whole item is an empty path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) root: String,
    pub(crate) path: Vec<String>,
}

impl Place {
    /// Whether moving one of the two takes some of the other: the same root,
    /// and one path a prefix of the other.
    pub(crate) fn overlaps(&self, other: &Place) -> bool {
        self.root == other.root && self.path.iter().zip(&other.path).all(|(a, b)| a == b)
    }

    /// Whether `self` is `other` or a place inside it.
    pub(crate) fn within(&self, other: &Place) -> bool {
        self.root == other.root && self.path.starts_with(&other.path)
    }

    /// `root.a.b` as an expression, `root` being the binding's own token.
    pub(crate) fn expr(&self, root: &syn::Ident) -> TokenStream2 {
        let members = self.path.iter().map(|m| {
            syn::parse_str::<syn::Member>(m).expect("a member this walk read from a field access")
        });
        quote! { #root #(. #members)* }
    }
}

/// What two or more sites of one view name overlapping places of.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Contest {
    /// Roots one of the sites names whole: every site naming them clones the
    /// whole binding.
    pub(crate) roots: HashSet<String>,
    /// The narrowest contested places of the other roots: every site naming
    /// one of them, or a place inside one, clones that place.
    pub(crate) fields: Vec<Place>,
}

impl Contest {
    pub(crate) fn is_empty(&self) -> bool {
        self.roots.is_empty() && self.fields.is_empty()
    }
}

/// The contest among `sites`, each the places one site named. A site naming a
/// place twice is not a conflict with itself.
pub(crate) fn contest(sites: &[Vec<Place>]) -> Contest {
    let mut contest = Contest::default();
    for (i, site) in sites.iter().enumerate() {
        for other in &sites[i + 1..] {
            for a in site {
                for b in other.iter().filter(|b| a.overlaps(b)) {
                    let narrow = if a.path.len() <= b.path.len() { a } else { b };
                    if narrow.path.is_empty() {
                        contest.roots.insert(narrow.root.clone());
                    } else if !contest.fields.contains(narrow) {
                        contest.fields.push(narrow.clone());
                    }
                }
            }
        }
    }
    let fields = std::mem::take(&mut contest.fields);
    contest.fields = fields
        .iter()
        .filter(|f| !contest.roots.contains(&f.root))
        .filter(|f| !fields.iter().any(|g| g != *f && f.within(g)))
        .cloned()
        .collect();
    contest
}

/// The places rooted at one of `items` that `site` names, in source order.
/// `site` is an expression as codegen emits it; one that does not parse names
/// nothing.
pub(crate) fn item_places(site: &TokenStream2, items: &HashSet<String>) -> Vec<Place> {
    if items.is_empty() {
        return Vec::new();
    }
    let Ok(mut expr) = syn::parse2::<syn::Expr>(site.clone()) else {
        return Vec::new();
    };
    let mut walk = PlaceWalk::new(items, &[]);
    walk.visit_expr_mut(&mut expr);
    walk.places
}

/// `expr` with every place inside one of `targets` read from that target's
/// clone instead: `chip.name.len()` becomes `__rinch_item0.len()`. The scoping
/// is the walk's own, so exactly the places [`item_places`] reported move.
pub(crate) fn rewrite_places(expr: &mut syn::Expr, targets: &[(Place, syn::Ident)]) {
    if targets.is_empty() {
        return;
    }
    let roots: HashSet<String> = targets.iter().map(|(p, _)| p.root.clone()).collect();
    PlaceWalk::new(&roots, targets).visit_expr_mut(expr);
}

struct PlaceWalk<'a> {
    items: &'a HashSet<String>,
    targets: &'a [(Place, syn::Ident)],
    /// Names bound inside the site (closure parameters, `let`s, arm, loop and
    /// `if let` patterns), innermost last: a use of one of those is not the item.
    locals: Vec<HashSet<String>>,
    places: Vec<Place>,
    /// Whether a rewrite replaced anything since it was last cleared.
    rewrote: bool,
}

impl<'a> PlaceWalk<'a> {
    fn new(items: &'a HashSet<String>, targets: &'a [(Place, syn::Ident)]) -> Self {
        Self {
            items,
            targets,
            locals: Vec::new(),
            places: Vec::new(),
            rewrote: false,
        }
    }

    /// Whether `name` is an item name the site can see.
    fn item(&self, name: &str) -> bool {
        self.items.contains(name) && !self.locals.iter().any(|frame| frame.contains(name))
    }

    fn with_frame(&mut self, frame: HashSet<String>, f: impl FnOnce(&mut Self)) {
        self.locals.push(frame);
        f(self);
        self.locals.pop();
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
                self.places.push(Place {
                    root: rest[..end].to_string(),
                    path: Vec::new(),
                });
            }
        }
    }

    /// An `if`/`while` condition: each scrutinee is read in the scope so far,
    /// and each `let` pattern's names join the top frame, which the caller
    /// keeps for the branch body.
    fn scan_cond(&mut self, cond: &mut syn::Expr) {
        match cond {
            syn::Expr::Let(let_expr) => {
                self.visit_expr_mut(&mut let_expr.expr);
                if let Some(frame) = self.locals.last_mut() {
                    collect_pat_idents(&let_expr.pat, frame);
                }
            }
            syn::Expr::Binary(bin) if matches!(bin.op, syn::BinOp::And(_)) => {
                self.scan_cond(&mut bin.left);
                self.scan_cond(&mut bin.right);
            }
            other => self.visit_expr_mut(other),
        }
    }

    /// A field chain `root.a.b` on an item root: record it, and rewrite it if
    /// it lies within a target. `None` when the chain's base is not an item.
    fn field_chain(&mut self, expr: &mut syn::Expr) -> Option<()> {
        let mut members = Vec::new();
        let mut base = &*expr;
        while let syn::Expr::Field(field) = base {
            members.push(field.member.clone());
            base = &field.base;
        }
        let syn::Expr::Path(path) = base else {
            return None;
        };
        let root = single_segment(path)?;
        if !self.item(&root) {
            return None;
        }
        members.reverse();
        let place = Place {
            root,
            path: members.iter().map(member_name).collect(),
        };
        if let Some((target, ident)) = self.targets.iter().find(|(t, _)| place.within(t)) {
            let rest = &members[target.path.len()..];
            *expr = syn::parse_quote! { #ident #(. #rest)* };
            self.rewrote = true;
        }
        self.places.push(place);
        Some(())
    }
}

impl VisitMut for PlaceWalk<'_> {
    fn visit_expr_mut(&mut self, expr: &mut syn::Expr) {
        match expr {
            syn::Expr::Path(path) => {
                if let Some(name) = single_segment(path)
                    && self.item(&name)
                {
                    self.places.push(Place {
                        root: name,
                        path: Vec::new(),
                    });
                }
            }
            syn::Expr::Field(_) => {
                if self.field_chain(expr).is_none()
                    && let syn::Expr::Field(field) = expr
                {
                    self.visit_expr_mut(&mut field.base);
                }
            }
            _ => syn::visit_mut::visit_expr_mut(self, expr),
        }
    }

    fn visit_macro_mut(&mut self, mac: &mut syn::Macro) {
        let parser = Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
        let Ok(mut args) = mac.parse_body_with(parser) else {
            return;
        };
        let rewrote = std::mem::take(&mut self.rewrote);
        for arg in args.iter_mut() {
            if let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(lit),
                ..
            }) = arg
            {
                self.scan_format_string(lit);
            }
            self.visit_expr_mut(arg);
        }
        if self.rewrote {
            mac.tokens = quote! { #args };
        }
        self.rewrote |= rewrote;
    }

    fn visit_expr_closure_mut(&mut self, closure: &mut syn::ExprClosure) {
        let mut frame = HashSet::new();
        for input in &closure.inputs {
            collect_pat_idents(input, &mut frame);
        }
        self.with_frame(frame, |walk| walk.visit_expr_mut(&mut closure.body));
    }

    fn visit_block_mut(&mut self, block: &mut syn::Block) {
        self.with_frame(HashSet::new(), |walk| {
            for stmt in &mut block.stmts {
                walk.visit_stmt_mut(stmt);
            }
        });
    }

    fn visit_local_mut(&mut self, local: &mut syn::Local) {
        if let Some(init) = &mut local.init {
            self.visit_expr_mut(&mut init.expr);
            if let Some((_, diverge)) = &mut init.diverge {
                self.visit_expr_mut(diverge);
            }
        }
        if let Some(frame) = self.locals.last_mut() {
            collect_pat_idents(&local.pat, frame);
        }
    }

    fn visit_expr_if_mut(&mut self, node: &mut syn::ExprIf) {
        self.with_frame(HashSet::new(), |walk| {
            walk.scan_cond(&mut node.cond);
            walk.visit_block_mut(&mut node.then_branch);
        });
        if let Some((_, else_branch)) = &mut node.else_branch {
            self.visit_expr_mut(else_branch);
        }
    }

    fn visit_expr_while_mut(&mut self, node: &mut syn::ExprWhile) {
        self.with_frame(HashSet::new(), |walk| {
            walk.scan_cond(&mut node.cond);
            walk.visit_block_mut(&mut node.body);
        });
    }

    fn visit_expr_for_loop_mut(&mut self, node: &mut syn::ExprForLoop) {
        self.visit_expr_mut(&mut node.expr);
        let mut frame = HashSet::new();
        collect_pat_idents(&node.pat, &mut frame);
        self.with_frame(frame, |walk| walk.visit_block_mut(&mut node.body));
    }

    fn visit_arm_mut(&mut self, arm: &mut syn::Arm) {
        let mut frame = HashSet::new();
        collect_pat_idents(&arm.pat, &mut frame);
        self.with_frame(frame, |walk| {
            if let Some((_, guard)) = &mut arm.guard {
                walk.visit_expr_mut(guard);
            }
            walk.visit_expr_mut(&mut arm.body);
        });
    }

    fn visit_item_mut(&mut self, _item: &mut syn::Item) {
        // A nested item captures nothing.
    }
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

//! The places of a `for` item that one closure-construction site names
//! (issue #3127).
//!
//! A `move` closure in edition 2021 captures *places*, not variables: one that
//! reads `chip.name` takes `chip.name` and leaves `chip.id` where it was. Two
//! sites of one view body that name overlapping places (`chip.name` and
//! `chip.name`, or `chip` and `chip.name`) both move it, which compiles only
//! when that place is `Copy`; two sites naming disjoint places (`chip.id` and
//! `chip.name`) compile today and are left alone.
//!
//! Unlike [`super::captures::collect_capture_idents`], this walk looks inside
//! macro invocations: `format!("Remove {}", chip.name)` is the commonest way
//! to name an item field in an attribute. It can afford to, because it only
//! ever reports names of the `for` item, and the item is `Clone` by the bound
//! of `for_each_dom` — so a place it over-reports costs a clone, never an
//! error. Where it cannot parse a macro's arguments it reports every item name
//! the tokens spell, as the whole item.

use std::collections::HashSet;

use proc_macro2::{TokenStream as TokenStream2, TokenTree};
use quote::quote;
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
    /// Whether moving one of the two takes some of the other: the same root,
    /// and one path a prefix of the other.
    fn overlaps(&self, other: &Place) -> bool {
        self.root == other.root && self.path.iter().zip(&other.path).all(|(a, b)| a == b)
    }
}

/// The places rooted at one of `items` that `site` names, in the order they
/// appear. `site` is a closure expression as codegen emits it.
pub(crate) fn item_places(site: &TokenStream2, items: &HashSet<String>) -> Vec<Place> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut walk = PlaceWalk {
        items,
        locals: Vec::new(),
        places: Vec::new(),
    };
    match syn::parse2::<syn::Expr>(quote! { { #site } }) {
        Ok(expr) => walk.visit_expr(&expr),
        // Tokens that are not an expression: every item name they spell.
        Err(_) => walk.scan_tokens(site.clone()),
    }
    walk.places
}

/// The roots that two or more of `sites` name overlapping places of.
///
/// Each site is one `move` closure built on every run of the view, so a root
/// in this set is moved twice by that run unless the place is `Copy`.
pub(crate) fn contested_roots(sites: &[Vec<Place>]) -> HashSet<String> {
    let mut contested = HashSet::new();
    for (i, site) in sites.iter().enumerate() {
        for other in &sites[i + 1..] {
            for a in site {
                if other.iter().any(|b| a.overlaps(b)) {
                    contested.insert(a.root.clone());
                }
            }
        }
    }
    contested
}

struct PlaceWalk<'a> {
    items: &'a HashSet<String>,
    /// Names bound inside the site (closure parameters, `let`s, arm and loop
    /// patterns), innermost last: a use of one of those is not the item.
    locals: Vec<HashSet<String>>,
    places: Vec<Place>,
}

impl PlaceWalk<'_> {
    /// `name` as an item name the site can see, if it is one.
    fn item(&self, name: &str) -> bool {
        self.items.contains(name) && !self.locals.iter().any(|frame| frame.contains(name))
    }

    fn push(&mut self, root: String, path: Vec<String>) {
        self.places.push(Place { root, path });
    }

    /// The fallback for tokens that do not parse: each item name spelled, as
    /// the whole item.
    fn scan_tokens(&mut self, tokens: TokenStream2) {
        for tree in tokens {
            match tree {
                TokenTree::Ident(id) => {
                    let name = id.to_string();
                    if self.item(&name) {
                        self.push(name, Vec::new());
                    }
                }
                TokenTree::Group(group) => self.scan_tokens(group.stream()),
                _ => {}
            }
        }
    }

    /// The `{name}` / `{name:…}` arguments a format string captures inline.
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
            let name = &rest[..end];
            if self.item(name) {
                self.push(name.to_string(), Vec::new());
            }
        }
    }

    fn with_frame(&mut self, frame: HashSet<String>, f: impl FnOnce(&mut Self)) {
        self.locals.push(frame);
        f(self);
        self.locals.pop();
    }
}

impl<'ast> Visit<'ast> for PlaceWalk<'_> {
    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        if let Some(name) = single_segment(expr)
            && self.item(&name)
        {
            self.push(name, Vec::new());
        }
    }

    fn visit_expr_field(&mut self, expr: &'ast syn::ExprField) {
        // `chip.a.b`: walk down to the base, collecting the members.
        let mut path = vec![member_name(&expr.member)];
        let mut base = &*expr.base;
        while let syn::Expr::Field(inner) = base {
            path.push(member_name(&inner.member));
            base = &inner.base;
        }
        if let syn::Expr::Path(p) = base
            && let Some(name) = single_segment(p)
        {
            if self.item(&name) {
                path.reverse();
                self.push(name, path);
            }
            return;
        }
        self.visit_expr(base);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.visit_expr(&call.receiver);
        for arg in &call.args {
            self.visit_expr(arg);
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let args = mac.parse_body_with(Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated);
        match args {
            Ok(args) => {
                for arg in &args {
                    if let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(lit),
                        ..
                    }) = arg
                    {
                        self.scan_format_string(lit);
                    }
                    self.visit_expr(arg);
                }
            }
            Err(_) => self.scan_tokens(mac.tokens.clone()),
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

    fn visit_expr_let(&mut self, node: &'ast syn::ExprLet) {
        // `if let PAT = e`: only the scrutinee is read here. The names `PAT`
        // binds are left visible to the branch — an over-report, which costs
        // a clone of the item and nothing else.
        self.visit_expr(&node.expr);
    }

    fn visit_item(&mut self, _item: &'ast syn::Item) {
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
mod tests {
    use super::{Place, contested_roots, item_places};
    use quote::quote;
    use std::collections::HashSet;

    fn items(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn place(root: &str, path: &[&str]) -> Place {
        Place {
            root: root.into(),
            path: path.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn fields_methods_and_whole_uses_are_places() {
        let site = quote! { move || f(chip.name.len(), chip.label(), chip.0, other.x) };
        assert_eq!(
            item_places(&site, &items(&["chip"])),
            [
                place("chip", &["name"]),
                place("chip", &[]),
                place("chip", &["0"])
            ]
        );
    }

    #[test]
    fn a_macro_body_is_read_including_inline_format_arguments() {
        let site = quote! { move || announce.set(format!("{} {chip:?} {{chip}}", chip.name)) };
        assert_eq!(
            item_places(&site, &items(&["chip"])),
            [place("chip", &[]), place("chip", &["name"])]
        );
    }

    #[test]
    fn an_unparsable_macro_reports_every_item_name_as_the_whole_item() {
        let site = quote! { move || custom!(chip => name; chip) };
        assert_eq!(
            item_places(&site, &items(&["chip"])),
            [place("chip", &[]), place("chip", &[])]
        );
    }

    #[test]
    fn a_name_the_site_binds_is_not_the_item() {
        let site = quote! {
            move |chip| { let name = 1; v.iter().map(|name| name + chip.id).sum::<u64>() + name }
        };
        assert!(item_places(&site, &items(&["chip", "name"])).is_empty());
    }

    #[test]
    fn only_overlapping_places_of_two_sites_are_contested() {
        let name = vec![place("chip", &["name"])];
        let id = vec![place("chip", &["id"])];
        let whole = vec![place("chip", &[])];
        assert!(contested_roots(&[name.clone(), id.clone()]).is_empty());
        assert_eq!(
            contested_roots(&[name.clone(), name.clone()]),
            items(&["chip"])
        );
        assert_eq!(contested_roots(&[id, whole]), items(&["chip"]));
        // One site naming a place twice is not a conflict with itself.
        let twice = vec![place("chip", &["name"]), place("chip", &["name"])];
        assert!(contested_roots(&[twice]).is_empty());
    }
}

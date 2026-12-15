//! A `for` view's item, and the closure-construction sites of the view that
//! name it (issue #3127).
//!
//! Every `move` closure the view body builds — a reactive attribute's effect,
//! a `move` handler, a nested `if`/`match`/`for`'s closures, a re-rendering
//! component's render closure — is constructed on every run of the view, so two
//! of them that name overlapping places of the item both move them (E0382), and
//! a closure built inside one of them (a handler in an `if` branch) moves the
//! place out of a body that runs again (E0507). Both compile today only when
//! the captured place is `Copy`: a `Copy` field, or a reference the field is
//! read through (`T = &'static Row`).
//!
//! The macro cannot see which, so it does not choose a copy itself. At the top
//! of the view body, where every item binding is whole, it emits a search per
//! place (`rinch_core::for_item_place`) that the type system resolves: a copy
//! of the place if it is `Copy`, else a copy of its shortest `Copy` prefix that
//! the rest of the path is read through, else a clone of the place. Each site
//! that reads the place from it takes its own `Clone::clone` of the result (a
//! copy, unless nothing on the path is `Copy`) and reads `*` of that.
//!
//! Which sites read a copy:
//!
//! - **Sites of the view itself.** The view is generated twice when it has to
//!   be: the first pass records the places each site names, in the order the
//!   sites are generated; a site reads a place from a copy when a *later*
//!   site names an overlapping place ([`copied_places`]). The last site keeps
//!   reading the item, so no two sites move overlapping places any more.
//!   Which site is "last" does not have to match the order the sites run in:
//!   every copy is taken at the top of the view, before any of them.
//! - **Sites in a deeper frame** (an `if` branch inside the view) read every
//!   place of the enclosing view's item they name from a copy, unless the
//!   outer-capture rule ([`super::captures`]) already clones the whole binding.
//!
//! Why code that compiled before still compiles and does the same: a site of
//! the view reads a copy only if another site names an overlapping place; for
//! both to have compiled, the place the site captured (its path cut at the
//! first reference it passes through) was `Copy`, so the search finds that
//! place, or a `Copy` place inside it, and the site reads a copy of it. The
//! copy is taken before anything in the view could change the binding (one
//! written to is `mut`, and `mut` bindings are left alone), and a `Copy` value
//! has no interior mutability, so it holds what the site read before. A
//! deeper site moved its place out of a body that runs again, which compiled
//! only if the captured place was `Copy`: the same. A copy of a `Copy` value
//! calls no `Clone` and no `Drop`; a place behind a reference is still read
//! through the reference, on every access. The last site to name the place,
//! and every place no other site names, are emitted exactly as before.
//!
//! Not covered, all outside what compiled-and-mattered before: a `Deref` with
//! side effects on a `Copy` pointer type (it now runs once, at the top), and a
//! `Copy` pointer type written through with `DerefMut` (`Through` reads
//! only). Component props that take closures are not sites (as before #3127).

use std::cell::RefCell;
use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};

use super::DomCodegenContext;
use super::captures::{shadow_clones, wrap_site};
use super::item_places::{Place, copied_places, item_places, outermost, rewrite_places};

/// One generated closure body that may run more than once (or the `rsx!`
/// root), as [`DomCodegenContext`] tracks it.
#[derive(Default)]
pub(crate) struct Frame {
    /// The names the body binds for itself.
    pub(crate) bound: HashSet<String>,
    /// Set on a `for` view's frame.
    pub(crate) items: Option<ViewItems>,
}

/// What a `for` view's frame knows about its item.
pub(crate) struct ViewItems {
    /// Unique in the expansion: names this view's copies.
    id: usize,
    /// The pattern's bindings that sites may read from copies, as the
    /// pattern's own tokens (hygiene intact): each one bound by value and not
    /// `mut`. A body `let` that rebinds one removes it.
    names: Vec<syn::Ident>,
    /// What the first pass found: for each site of the view, the places it
    /// reads from copies. Empty on the first pass.
    copied: Vec<Vec<Place>>,
    /// The places each site of the view named, in the order the sites were
    /// generated. Interior mutability because a site's prologue is computed
    /// through a shared borrow of the context.
    sites: RefCell<Vec<Vec<Place>>>,
    /// The places with a copy at the top of the view, by index, with the
    /// binding's token (kept: a later `let` may unbind the name).
    copies: RefCell<Vec<(Place, syn::Ident)>>,
}

impl ViewItems {
    pub(crate) fn new(pat: &syn::Pat, id: usize, copied: Vec<Vec<Place>>) -> Self {
        let mut names = Vec::new();
        bindings(pat, &mut names);
        Self {
            id,
            names,
            copied,
            sites: RefCell::new(Vec::new()),
            copies: RefCell::new(Vec::new()),
        }
    }

    /// For each site the first pass recorded, the places it reads from copies;
    /// all empty when no two sites name overlapping places.
    pub(crate) fn copied_after_first_pass(&self) -> Vec<Vec<Place>> {
        copied_places(&self.sites.borrow())
    }

    pub(crate) fn unbind(&mut self, name: &str) {
        self.names.retain(|id| id != name);
    }

    fn token(&self, name: &str) -> Option<&syn::Ident> {
        self.names.iter().find(|id| *id == name)
    }

    /// The copy of `place` (rooted at the binding `root`), made at the top of
    /// the view.
    fn copy_of(&self, place: &Place, root: &syn::Ident) -> syn::Ident {
        let mut copies = self.copies.borrow_mut();
        let n = match copies.iter().position(|(p, _)| p == place) {
            Some(n) => n,
            None => {
                copies.push((place.clone(), root.clone()));
                copies.len() - 1
            }
        };
        format_ident!("__rinch_item{}_{}", self.id, n)
    }

    /// The names of every copy made so far.
    fn copy_names(&self) -> Vec<String> {
        (0..self.copies.borrow().len())
            .map(|n| format!("__rinch_item{}_{}", self.id, n))
            .collect()
    }

    /// The searches for the copies `body` reads, to emit at the top of the
    /// view body, before anything in it can move a part of the item.
    pub(crate) fn prelude(&self, body: &TokenStream2) -> TokenStream2 {
        let used = idents_in(body);
        let copies = self.copies.borrow();
        let searches = copies.iter().enumerate().filter_map(|(n, (place, root))| {
            let var = format_ident!("__rinch_item{}_{}", self.id, n);
            if !used.contains(&var.to_string()) {
                return None;
            }
            let search = search(place, root);
            Some(quote! { let #var = #search; })
        });
        quote! { #(#searches)* }
    }
}

/// The search for `place`'s copy (see `rinch_core::for_item_place`): the place
/// itself, then each proper prefix of its path, shortest first.
fn search(place: &Place, root: &syn::Ident) -> TokenStream2 {
    let members: Vec<syn::Member> = place
        .path
        .iter()
        .map(|m| syn::parse_str(m).expect("a member the walk read from a field access"))
        .collect();
    let project = |var: TokenStream2, path: &[syn::Member]| {
        if path.is_empty() {
            quote! { |#var| #var }
        } else {
            quote! { |#var| &#var #(. #path)* }
        }
    };
    let leaf = project(quote! { __p }, &members);
    let prefixes = (0..members.len()).map(|k| {
        let prefix = project(quote! { __p }, &members[..k]);
        let rest = project(quote! { __v }, &members[k..]);
        quote! {
            let __s = (&&rinch::core::for_item_place::prefix(__s, #prefix, #rest)).pick();
        }
    });
    quote! {
        {
            #[allow(unused_imports)]
            use rinch::core::for_item_place::{PickCopy as _, PickOther as _};
            let __s = rinch::core::for_item_place::start(&#root, #leaf);
            let __s = (&&rinch::core::for_item_place::leaf(__s)).pick();
            #(#prefixes)*
            rinch::core::for_item_place::Finish::finish(__s)
        }
    }
}

/// Every binding of a `for` pattern a site may read from a copy: bound by
/// value, not `mut` (a binding written to between the top of the view and a
/// site would make the copy stale).
fn bindings(pat: &syn::Pat, out: &mut Vec<syn::Ident>) {
    use syn::Pat;
    match pat {
        Pat::Ident(id) => {
            if id.by_ref.is_none() && id.mutability.is_none() {
                out.push(id.ident.clone());
            }
            if let Some((_, sub)) = &id.subpat {
                bindings(sub, out);
            }
        }
        Pat::Tuple(t) => t.elems.iter().for_each(|p| bindings(p, out)),
        Pat::Paren(p) => bindings(&p.pat, out),
        Pat::Type(t) => bindings(&t.pat, out),
        Pat::TupleStruct(t) => t.elems.iter().for_each(|p| bindings(p, out)),
        Pat::Struct(s) => s.fields.iter().for_each(|f| bindings(&f.pat, out)),
        Pat::Slice(s) => s.elems.iter().for_each(|p| bindings(p, out)),
        Pat::Reference(r) => bindings(&r.pat, out),
        Pat::Or(o) => o.cases.iter().for_each(|p| bindings(p, out)),
        _ => {}
    }
}

/// Every identifier in `tokens`, at any depth.
fn idents_in(tokens: &TokenStream2) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut stack = vec![tokens.clone()];
    while let Some(stream) = stack.pop() {
        for tree in stream {
            match tree {
                proc_macro2::TokenTree::Ident(id) => {
                    out.insert(id.to_string());
                }
                proc_macro2::TokenTree::Group(g) => stack.push(g.stream()),
                _ => {}
            }
        }
    }
    out
}

/// What one closure-construction site must do before it is built: its
/// prologue, and the places it reads from copies.
pub(crate) struct SitePlan {
    shadows: TokenStream2,
    targets: Vec<(Place, syn::Ident)>,
}

impl SitePlan {
    /// The prologue, to emit before the site's closure.
    pub(crate) fn shadows(&self) -> &TokenStream2 {
        &self.shadows
    }

    /// `expr` reading each copied place from its copy.
    pub(crate) fn apply_expr(&self, expr: &syn::Expr) -> syn::Expr {
        let mut expr = expr.clone();
        rewrite_places(&mut expr, &self.targets);
        expr
    }

    /// [`Self::apply_expr`] for generated tokens; unchanged when nothing is
    /// read from a copy, or when they do not parse (then nothing named a place).
    pub(crate) fn apply(&self, tokens: TokenStream2) -> TokenStream2 {
        if self.targets.is_empty() {
            return tokens;
        }
        match syn::parse2::<syn::Expr>(tokens.clone()) {
            Ok(expr) => {
                let expr = self.apply_expr(&expr);
                quote! { #expr }
            }
            Err(_) => tokens,
        }
    }

    /// The site's closure, rewritten and wrapped in the prologue.
    pub(crate) fn wrap(&self, closure: TokenStream2) -> TokenStream2 {
        wrap_site(&self.shadows, self.apply(closure))
    }
}

impl DomCodegenContext {
    /// A fresh view id.
    pub(crate) fn next_view_id(&self) -> usize {
        let id = self.item_vars.get();
        self.item_vars.set(id + 1);
        id
    }

    /// `let mut c = Clone::clone(&c);` for each copy of an open view's item
    /// that `tokens` name: a closure built from `tokens` takes its own.
    pub(crate) fn copy_shadows(&self, tokens: &TokenStream2) -> TokenStream2 {
        let live: Vec<String> = self
            .closure_frames
            .iter()
            .filter_map(|f| f.items.as_ref())
            .flat_map(ViewItems::copy_names)
            .collect();
        if live.is_empty() {
            return quote! {};
        }
        let named = idents_in(tokens);
        let mut names: Vec<&String> = live.iter().filter(|n| named.contains(*n)).collect();
        names.sort();
        let idents: Vec<syn::Ident> = names.iter().map(|n| format_ident!("{}", n)).collect();
        shadow_clones(idents.iter())
    }

    /// The plan for one site: `base` (names the caller's rules already clone
    /// whole) plus the places of a `for` item it reads from copies. Records the
    /// site's places on the current view for the first pass.
    pub(crate) fn site_prologue(&self, site: &TokenStream2, base: Vec<&syn::Ident>) -> SitePlan {
        let Some((current, enclosing)) = self.closure_frames.split_last() else {
            return SitePlan {
                shadows: shadow_clones(base),
                targets: Vec::new(),
            };
        };
        let base_names: HashSet<String> = base.iter().map(|id| id.to_string()).collect();
        // An enclosing view's binding, unless a frame between rebinds it.
        let mut outer: Vec<(&ViewItems, &syn::Ident)> = Vec::new();
        for (depth, frame) in enclosing.iter().enumerate() {
            let Some(items) = &frame.items else { continue };
            let later = &self.closure_frames[depth + 1..];
            for id in &items.names {
                let name = id.to_string();
                if !later.iter().any(|f| f.bound.contains(&name)) {
                    outer.retain(|(_, o)| *o != &name);
                    outer.push((items, id));
                }
            }
        }
        let own = current.items.as_ref();
        let mut watched: HashSet<String> = outer.iter().map(|(_, id)| id.to_string()).collect();
        if let Some(own) = own {
            watched.extend(own.names.iter().map(|id| id.to_string()));
        }

        let mut own_places: Vec<Place> = Vec::new();
        let mut deep: Vec<(&ViewItems, Place)> = Vec::new();
        for place in item_places(site, &watched) {
            if base_names.contains(&place.root) {
                continue;
            }
            if own.is_some_and(|own| own.token(&place.root).is_some()) {
                own_places.push(place);
            } else if let Some((items, _)) = outer.iter().find(|(_, id)| *id == place.root.as_str())
            {
                deep.push((items, place));
            }
        }

        let mut copies: Vec<(&ViewItems, Place)> = Vec::new();
        if let Some(own) = own {
            // A name the caller clones whole is borrowed whole by the site's
            // prologue, and never read from a copy.
            let mut recorded = own_places;
            for id in &own.names {
                if base_names.contains(&id.to_string()) {
                    recorded.push(Place {
                        root: id.to_string(),
                        path: Vec::new(),
                    });
                }
            }
            let mut sites = own.sites.borrow_mut();
            if let Some(copied) = own.copied.get(sites.len()) {
                copies.extend(
                    copied
                        .iter()
                        .filter(|p| !base_names.contains(&p.root))
                        .map(|p| (own, p.clone())),
                );
            }
            sites.push(recorded);
        }
        let deep_places: Vec<Place> = deep.iter().map(|(_, p)| p.clone()).collect();
        for place in outermost(&deep_places) {
            if let Some((items, _)) = deep.iter().find(|(_, p)| *p == place) {
                copies.push((items, place));
            }
        }

        // A whole binding read from a copy is shadowed by name (a format
        // string may name it inline); a field is rewritten to `*` its copy.
        let mut roots = Vec::new();
        let mut targets = Vec::new();
        for (items, place) in copies {
            let Some(root) = items.token(&place.root) else {
                continue;
            };
            let copy = items.copy_of(&place, root);
            if place.path.is_empty() {
                roots.push(quote! {
                    #[allow(unused_mut)]
                    let mut #root = rinch::core::for_item_place::Value::value(
                        ::std::clone::Clone::clone(&#copy),
                    );
                });
            } else {
                targets.push((place, copy));
            }
        }
        let whole = shadow_clones(base);
        let plan = SitePlan {
            shadows: quote! {},
            targets,
        };
        let own_copies = self.copy_shadows(&plan.apply(site.clone()));
        SitePlan {
            shadows: quote! { #whole #(#roots)* #own_copies },
            targets: plan.targets,
        }
    }
}

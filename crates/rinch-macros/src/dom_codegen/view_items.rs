//! A `for` view's item, and the closure-construction sites of the view that
//! name it (issue #3127).
//!
//! Every `move` closure the view body builds — a reactive attribute's effect,
//! a `move` handler, a nested `if`/`match`/`for`'s closures, a re-rendering
//! component's render closure — is constructed on every run of the view, so two
//! of them that name the same place of the item both move it. The outer-capture
//! rule ([`super::captures`]) never touches the item: it is a fresh local on
//! every run. So the view is generated twice when it has to be: a first pass
//! records the item places each site names, and if two sites name overlapping
//! places of an item binding, a second pass shadow-clones that binding at every
//! site that names it. A binding only one site names is still moved.
//!
//! Only bindings the `for_each_dom` bound proves `Clone` are tracked: the whole
//! item (`T: Clone`) and the elements of a tuple pattern (a tuple is `Clone`
//! only when each element is). A binding a struct, slice or reference pattern
//! takes out of the item may not be `Clone`, and is left alone.
//!
//! The same knowledge serves a site nested one frame deeper (in an `if` inside
//! the view): an enclosing view's item named there, even inside a macro the
//! outer-capture rule cannot read, is cloned — it is moved out of a repeatable
//! body otherwise.

use std::cell::RefCell;
use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;

use super::DomCodegenContext;
use super::captures::shadow_clones;
use super::item_places::{Place, contested_roots, item_places};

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
    /// The bindings of the pattern that are provably `Clone`, as the pattern's
    /// own tokens (hygiene intact). A body `let` that rebinds one removes it.
    names: Vec<syn::Ident>,
    /// The bindings two sites name overlapping places of: cloned at every site
    /// that names them. Empty on the first pass.
    contested: HashSet<String>,
    /// The places each site named, in the order the sites were generated.
    /// Interior mutability because a site's prologue is computed through a
    /// shared borrow of the context.
    sites: RefCell<Vec<Vec<Place>>>,
}

impl ViewItems {
    pub(crate) fn new(pat: &syn::Pat, contested: HashSet<String>) -> Self {
        let mut names = Vec::new();
        cloneable_bindings(pat, &mut names);
        Self {
            names,
            contested,
            sites: RefCell::new(Vec::new()),
        }
    }

    /// The bindings two or more of the recorded sites name overlapping places of.
    pub(crate) fn contested_after_first_pass(&self) -> HashSet<String> {
        contested_roots(&self.sites.borrow())
    }

    pub(crate) fn unbind(&mut self, name: &str) {
        self.names.retain(|id| id != name);
    }

    fn token(&self, name: &str) -> Option<&syn::Ident> {
        self.names.iter().find(|id| *id == name)
    }
}

/// The bindings of a `for` pattern that `T: Clone` makes `Clone`: an
/// identifier, and recursively the elements of a tuple.
fn cloneable_bindings(pat: &syn::Pat, out: &mut Vec<syn::Ident>) {
    match pat {
        syn::Pat::Ident(id) if id.by_ref.is_none() && id.subpat.is_none() => {
            out.push(id.ident.clone());
        }
        syn::Pat::Tuple(t) => t.elems.iter().for_each(|p| cloneable_bindings(p, out)),
        syn::Pat::Paren(p) => cloneable_bindings(&p.pat, out),
        syn::Pat::Type(t) => cloneable_bindings(&t.pat, out),
        _ => {}
    }
}

impl DomCodegenContext {
    /// The item bindings one site must shadow-clone: those of the current
    /// view that are contested, and those of an enclosing view it names.
    /// Records the site's places on the current view for the first pass.
    pub(crate) fn item_shadows(&self, site: &TokenStream2) -> Vec<syn::Ident> {
        let Some((current, enclosing)) = self.closure_frames.split_last() else {
            return Vec::new();
        };
        // An enclosing view's binding, unless a frame between rebinds it.
        let mut outer: Vec<&syn::Ident> = Vec::new();
        for (depth, frame) in enclosing.iter().enumerate() {
            let Some(items) = &frame.items else { continue };
            let later = &self.closure_frames[depth + 1..];
            for id in &items.names {
                let name = id.to_string();
                if !later.iter().any(|f| f.bound.contains(&name)) {
                    outer.retain(|o| o.to_string() != name);
                    outer.push(id);
                }
            }
        }
        let own = current.items.as_ref();
        let mut watched: HashSet<String> = outer.iter().map(|id| id.to_string()).collect();
        if let Some(own) = own {
            watched.extend(own.names.iter().map(|id| id.to_string()));
        }
        let places = item_places(site, &watched);

        let mut shadows: Vec<syn::Ident> = Vec::new();
        let mut add = |id: &syn::Ident| {
            if !shadows.iter().any(|s| s == id) {
                shadows.push(id.clone());
            }
        };
        let mut own_places = Vec::new();
        for place in places {
            match own.and_then(|own| own.token(&place.root)) {
                Some(id) => {
                    if own.is_some_and(|own| own.contested.contains(&place.root)) {
                        add(id);
                    }
                    own_places.push(place);
                }
                None => {
                    if let Some(id) = outer.iter().find(|id| **id == place.root.as_str()) {
                        add(id);
                    }
                }
            }
        }
        if let Some(own) = own {
            own.sites.borrow_mut().push(own_places);
        }
        shadows
    }

    /// `base` plus [`Self::item_shadows`] for `site`, as one shadow-clone
    /// prologue with each name once.
    pub(crate) fn site_prologue(
        &self,
        site: &TokenStream2,
        base: Vec<&syn::Ident>,
    ) -> TokenStream2 {
        let items = self.item_shadows(site);
        let mut all: Vec<&syn::Ident> = base;
        for id in &items {
            if !all.contains(&id) {
                all.push(id);
            }
        }
        shadow_clones(all)
    }
}

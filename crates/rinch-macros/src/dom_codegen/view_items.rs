//! A `for` view's item, and the closure-construction sites of the view that
//! name it (issue #3127).
//!
//! Every `move` closure the view body builds — a reactive attribute's effect,
//! a `move` handler, a nested `if`/`match`/`for`'s closures, a re-rendering
//! component's render closure, a static component's `move` handler prop — is
//! constructed on every run of the view, and two of them that name overlapping
//! places of the item (`chip.name` and `chip.name`, or `chip` and `chip.id`)
//! both move it: E0382. The outer-capture rule ([`super::captures`]) never
//! touches the item, which is a fresh local on every run.
//!
//! So the view is generated once recording the item places each site names
//! ([`super::item_places`]). Per binding, the sites are then walked in order:
//! a site whose places overlap none of the sites kept so far keeps reading the
//! binding itself; any other reads it from a clone of the **whole binding**,
//! made at the very top of the view (`let __rinch_item… = Clone::clone(&chip);`)
//! and moved into the site (`let chip = __rinch_item…;`). If any site reads a
//! clone, the view is generated a second time with that plan.
//!
//! Why this cannot break a view that compiles today, where the earlier
//! attempts on #3127 did:
//!
//! - **The clone is taken before any statement of the view runs**, so nothing
//!   has been moved out of the binding yet: a `let name = chip.name;` earlier
//!   in the body no longer leaves a partially moved value to clone.
//! - **The whole binding is cloned, never a place inside it.** For an item
//!   that is a reference (`T = &'static Row`) the clone is the same reference,
//!   so a `Cell` behind it is the same `Cell`, a field that is not `Clone` is
//!   still reached through it, and a borrow through it keeps its `'static`
//!   lifetime. For an owned item the clone has the same type and value.
//! - **The kept sites name pairwise disjoint places**, and every other site no
//!   longer touches the binding, so the binding is moved from strictly less
//!   than before.
//! - **Only what `T: Clone + 'static` proves `Clone` is cloned.** The plain
//!   item and the elements of a tuple pattern are cloned one by one. Any other
//!   pattern (a struct, a tuple struct, a `ref` binding) clones the item
//!   itself: the view then takes the item whole (`__rinch_row…`), clones it,
//!   and destructures both with the author's pattern, so a field binding need
//!   not be `Clone`. A `mut` binding (which could change before a site), a
//!   name a body `let` rebinds, and a binding of an enclosing view keep their
//!   old behaviour (the guide's "Capturing the same value…" limits).
//!
//! The cost is one clone of the binding per site that reads a clone, per run
//! of the view — also where the overlap is a `Copy` field that compiled before.

use std::cell::RefCell;
use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};

use super::DomCodegenContext;
use super::captures::{collect_pat_ident_tokens, shadow_clones};
use super::item_places::{Place, item_places};

/// One generated closure body that may run more than once (or the `rsx!`
/// root), as [`DomCodegenContext`] tracks it.
#[derive(Default)]
pub(crate) struct Frame {
    /// The names the body binds for itself.
    pub(crate) bound: HashSet<String>,
    /// Set on a `for` view's frame.
    pub(crate) items: Option<ViewItems>,
}

/// Which sites read which bindings from a clone: one entry per site, in the
/// order the sites are generated.
pub(crate) type ClonePlan = Vec<Vec<String>>;

/// What a `for` view's frame knows about its item.
pub(crate) struct ViewItems {
    /// The tracked bindings of the pattern, as the pattern's own tokens
    /// (hygiene intact). A body `let` that rebinds one untracks it, and in
    /// [`Source::Pattern`] every binding with it.
    names: Vec<syn::Ident>,
    /// What a site that reads a clone takes it from.
    source: Source,
    /// Distinguishes this view's clone variables from an enclosing view's.
    view: usize,
    /// The plan of the second pass; empty on the first.
    plan: ClonePlan,
    /// The places each site named, in the order the sites were generated.
    /// Interior mutability because a site's prologue is computed through a
    /// shared borrow of the context.
    sites: RefCell<Vec<Vec<Place>>>,
    /// The clones the view must make at its top: (cloned value, variable).
    clones: RefCell<Vec<(syn::Ident, syn::Ident)>>,
}

/// Where a site's clone of a binding comes from.
enum Source {
    /// Each binding is a whole value `T: Clone` vouches for (the plain item,
    /// the elements of a tuple pattern): it is cloned on its own.
    Bindings,
    /// Any other pattern (a struct, a tuple struct, a reference pattern): its
    /// bindings need not be `Clone`, but the item is. The view takes the item
    /// as `whole` and destructures it with `pat` as its first statement; a
    /// site that reads a clone destructures a clone of `whole` the same way.
    Pattern {
        pat: Box<syn::Pat>,
        whole: syn::Ident,
    },
}

impl ViewItems {
    /// `whole` names the item in [`Source::Pattern`], should the view need it.
    pub(crate) fn new(pat: &syn::Pat, whole: syn::Ident, view: usize, plan: ClonePlan) -> Self {
        let mut names = Vec::new();
        let source = if binds_mut(pat) {
            // A `mut` binding may change before a site: nothing is tracked.
            Source::Bindings
        } else if whole_bindings(pat, &mut names) {
            Source::Bindings
        } else {
            names.clear();
            collect_pat_ident_tokens(pat, &mut names);
            Source::Pattern {
                pat: Box::new(pat.clone()),
                whole,
            }
        };
        Self {
            names,
            source,
            view,
            plan,
            sites: RefCell::new(Vec::new()),
            clones: RefCell::new(Vec::new()),
        }
    }

    /// The plan the recorded sites call for, or `None` when every site may
    /// keep reading the item itself.
    pub(crate) fn plan(&self) -> Option<ClonePlan> {
        let plan = plan_for(&self.sites.borrow());
        plan.iter().any(|site| !site.is_empty()).then_some(plan)
    }

    /// How the view binds its item: the closure parameter, and the statements
    /// that open the view body — every clone the sites read, then (for
    /// [`Source::Pattern`]) the pattern's own destructuring.
    pub(crate) fn view_binding(&self, pat: &syn::Pat) -> (TokenStream2, TokenStream2) {
        let clones = self.clones.borrow();
        let lets = clones
            .iter()
            .map(|(value, var)| quote! { let #var = ::std::clone::Clone::clone(&#value); });
        match &self.source {
            Source::Pattern { pat, whole } if !clones.is_empty() => {
                (quote! { #whole }, quote! { #(#lets)* let #pat = #whole; })
            }
            _ => (quote! { #pat }, quote! { #(#lets)* }),
        }
    }

    pub(crate) fn unbind(&mut self, name: &str) {
        if self.names.iter().any(|id| id == name) {
            match self.source {
                Source::Bindings => self.names.retain(|id| id != name),
                // Destructuring a clone at a later site would hide the `let`.
                Source::Pattern { .. } => self.names.clear(),
            }
        }
    }

    /// The prologue of a site that reads `names` from a clone. `replaced` are
    /// the names its base would have shadow-cloned at the site.
    fn clone_reads(&self, names: &[String], replaced: &[&syn::Ident]) -> TokenStream2 {
        let mut clones = self.clones.borrow_mut();
        let mut fresh = |value: &syn::Ident| {
            let var = format_ident!("__rinch_item{}_{}", self.view, clones.len());
            clones.push((value.clone(), var.clone()));
            var
        };
        let mut prologue = TokenStream2::new();
        match &self.source {
            Source::Bindings => {
                for binding in self
                    .names
                    .iter()
                    .filter(|id| names.contains(&id.to_string()))
                {
                    let var = fresh(binding);
                    // A binding the base cloned keeps the base's `let mut`.
                    prologue.extend(if replaced.contains(&binding) {
                        quote! { #[allow(unused_mut)] let mut #binding = #var; }
                    } else {
                        quote! { let #binding = #var; }
                    });
                }
            }
            Source::Pattern { pat, whole } => {
                let var = fresh(whole);
                prologue.extend(quote! { let #pat = #var; });
            }
        }
        // `let _ = &binding;`: the walk may over-report a site, and a pattern
        // binds names the site does not use; neither may warn at the pattern.
        let acks = self.names.iter().filter(|id| match self.source {
            Source::Bindings => names.contains(&id.to_string()),
            Source::Pattern { .. } => true,
        });
        prologue.extend(quote! { #( let _ = &#acks; )* });
        prologue
    }
}

/// Whether every binding of `pat` is a whole value `T: Clone` makes `Clone`:
/// an identifier bound by value, recursively inside a tuple. Pushes them.
fn whole_bindings(pat: &syn::Pat, out: &mut Vec<syn::Ident>) -> bool {
    match pat {
        syn::Pat::Ident(id) if id.by_ref.is_none() && id.subpat.is_none() => {
            out.push(id.ident.clone());
            true
        }
        syn::Pat::Tuple(t) => t.elems.iter().all(|p| whole_bindings(p, out)),
        syn::Pat::Paren(p) => whole_bindings(&p.pat, out),
        syn::Pat::Wild(_) => true,
        _ => false,
    }
}

/// Whether `pat` binds anything `mut`.
fn binds_mut(pat: &syn::Pat) -> bool {
    struct Muts(bool);
    impl<'ast> syn::visit::Visit<'ast> for Muts {
        fn visit_pat_ident(&mut self, id: &'ast syn::PatIdent) {
            self.0 |= id.mutability.is_some();
            syn::visit::visit_pat_ident(self, id);
        }
    }
    let mut muts = Muts(false);
    syn::visit::Visit::visit_pat(&mut muts, pat);
    muts.0
}

/// For each binding, walk the sites in order: one that overlaps no site kept
/// so far keeps reading the binding, any other reads a clone.
pub(crate) fn plan_for(sites: &[Vec<Place>]) -> ClonePlan {
    let mut plan: ClonePlan = vec![Vec::new(); sites.len()];
    let mut roots: Vec<&str> = Vec::new();
    for place in sites.iter().flatten() {
        if !roots.contains(&place.root.as_str()) {
            roots.push(&place.root);
        }
    }
    for root in roots {
        let mut kept: Vec<&Place> = Vec::new();
        for (i, site) in sites.iter().enumerate() {
            let mine: Vec<&Place> = site.iter().filter(|p| p.root == root).collect();
            if mine.iter().any(|p| kept.iter().any(|k| p.overlaps(k))) {
                plan[i].push(root.to_string());
            } else {
                kept.extend(mine);
            }
        }
    }
    plan
}

impl DomCodegenContext {
    /// Whether the code being generated is inside a `for` view.
    pub(crate) fn in_view(&self) -> bool {
        self.closure_frames
            .iter()
            .any(|frame| frame.items.is_some())
    }

    /// The shadow-clone prologue of one closure-construction site: `base`
    /// (the names the outer-capture and sibling rules clone at the site), and
    /// on a `for` view's frame the item bindings this site reads from a clone
    /// made at the top of the view. Records the site's item places.
    ///
    /// `site` is the closure the site builds, as it will be emitted.
    pub(crate) fn site_prologue(
        &self,
        site: &TokenStream2,
        base: Vec<&syn::Ident>,
    ) -> TokenStream2 {
        let Some(items) = self.closure_frames.last().and_then(|f| f.items.as_ref()) else {
            return shadow_clones(base);
        };
        let watched: HashSet<String> = items.names.iter().map(|id| id.to_string()).collect();
        let mut places = item_places(site, &watched);
        // A binding the base clones at the site is borrowed whole there.
        places.extend(
            base.iter()
                .map(|id| id.to_string())
                .filter(|name| watched.contains(name))
                .map(|name| Place::whole(&name)),
        );
        let index = {
            let mut sites = items.sites.borrow_mut();
            sites.push(places);
            sites.len() - 1
        };
        let from_clone = items.plan.get(index).cloned().unwrap_or_default();
        if from_clone.is_empty() {
            return shadow_clones(base);
        }
        let (replaced, kept): (Vec<&syn::Ident>, Vec<&syn::Ident>) =
            base.into_iter().partition(|id| match items.source {
                Source::Bindings => from_clone.contains(&id.to_string()),
                Source::Pattern { .. } => false,
            });
        // The clone first, so the base's shadows clone from it and the site
        // leaves the item itself alone.
        let mut prologue = items.clone_reads(&from_clone, &replaced);
        prologue.extend(shadow_clones(kept));
        prologue
    }
}

#[cfg(test)]
#[path = "view_items_tests.rs"]
mod tests;

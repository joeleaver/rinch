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
//! places, a second pass clones the narrowest contested place at every site
//! that names it ([`super::item_places`]). A place only one site names is
//! still moved.
//!
//! Why each clone compiles wherever the code compiled before:
//!
//! - **A contested field** (`chip.name` at two sites) is cloned as that field,
//!   which borrows nothing else of the item. Two sites moving it compiled only
//!   if it is `Copy`, hence `Clone`.
//! - **A contested whole binding** (`chip` at one site, `chip.id` at another)
//!   is cloned whole, so only a binding the `for_each_dom` bound proves `Clone`
//!   takes it: the plain item (`T: Clone`) and a tuple pattern's elements. A
//!   binding a struct pattern takes out of the item is left alone. A site that
//!   moved the whole binding already needed all of it in place, so no earlier
//!   partial move is in the way of the clone.
//! - **An enclosing view's item** named by a site in a deeper frame (an `if`
//!   inside the view), even inside a macro the outer-capture rule cannot read,
//!   is moved out of a repeatable body otherwise, which compiled only if the
//!   place is `Copy`. It is cloned as the narrowest place the site names.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};

use super::DomCodegenContext;
use super::captures::{shadow_clones, wrap_site};
use super::item_places::{Contest, Place, contest, item_places, rewrite_places};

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
    /// Every binding of the pattern, as the pattern's own token (hygiene
    /// intact), with whether `T: Clone` proves it `Clone`. A body `let` that
    /// rebinds one removes it.
    names: Vec<(syn::Ident, bool)>,
    /// What the first pass found contested. Empty on the first pass.
    contest: Contest,
    /// The places each site named, in the order the sites were generated.
    /// Interior mutability because a site's prologue is computed through a
    /// shared borrow of the context.
    sites: RefCell<Vec<Vec<Place>>>,
}

impl ViewItems {
    pub(crate) fn new(pat: &syn::Pat, contest: Contest) -> Self {
        let mut names = Vec::new();
        bindings(pat, true, &mut names);
        Self {
            names,
            contest,
            sites: RefCell::new(Vec::new()),
        }
    }

    /// What two or more of the recorded sites name overlapping places of. A
    /// whole binding that is not provably `Clone` is dropped: it is left as
    /// it was, fields and all.
    pub(crate) fn contest_after_first_pass(&self) -> Contest {
        let mut found = contest(&self.sites.borrow());
        let uncloneable: Vec<String> = found
            .roots
            .iter()
            .filter(|root| !self.names.iter().any(|(id, ok)| *ok && id == root.as_str()))
            .cloned()
            .collect();
        for root in &uncloneable {
            found.roots.remove(root);
        }
        found.fields.retain(|f| !uncloneable.contains(&f.root));
        found
    }

    pub(crate) fn unbind(&mut self, name: &str) {
        self.names.retain(|(id, _)| id != name);
    }

    fn token(&self, name: &str) -> Option<&syn::Ident> {
        self.names
            .iter()
            .find(|(id, _)| id == name)
            .map(|(id, _)| id)
    }
}

/// Every binding of a `for` pattern, with whether `T: Clone` makes it `Clone`:
/// an identifier at the top or inside tuples only.
fn bindings(pat: &syn::Pat, cloneable: bool, out: &mut Vec<(syn::Ident, bool)>) {
    use syn::Pat;
    match pat {
        Pat::Ident(id) => {
            let plain = id.by_ref.is_none() && id.subpat.is_none();
            out.push((id.ident.clone(), cloneable && plain));
            if let Some((_, sub)) = &id.subpat {
                bindings(sub, false, out);
            }
        }
        Pat::Tuple(t) => t.elems.iter().for_each(|p| bindings(p, cloneable, out)),
        Pat::Paren(p) => bindings(&p.pat, cloneable, out),
        Pat::Type(t) => bindings(&t.pat, cloneable, out),
        Pat::TupleStruct(t) => t.elems.iter().for_each(|p| bindings(p, false, out)),
        Pat::Struct(s) => s.fields.iter().for_each(|f| bindings(&f.pat, false, out)),
        Pat::Slice(s) => s.elems.iter().for_each(|p| bindings(p, false, out)),
        Pat::Reference(r) => bindings(&r.pat, false, out),
        Pat::Or(o) => o.cases.iter().for_each(|p| bindings(p, false, out)),
        _ => {}
    }
}

/// What one closure-construction site must do before it is built: its
/// shadow-clone prologue, and the places it must read from their clones.
pub(crate) struct SitePlan {
    shadows: TokenStream2,
    targets: Vec<(Place, syn::Ident)>,
}

impl SitePlan {
    /// The prologue, to emit before the site's closure.
    pub(crate) fn shadows(&self) -> &TokenStream2 {
        &self.shadows
    }

    /// `expr` reading each cloned place from its clone.
    pub(crate) fn apply_expr(&self, expr: &syn::Expr) -> syn::Expr {
        let mut expr = expr.clone();
        rewrite_places(&mut expr, &self.targets);
        expr
    }

    /// [`Self::apply_expr`] for generated tokens; unchanged when nothing is
    /// cloned as a place, or when they do not parse (then nothing named a place).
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
    /// The plan for one site: `base` (names the caller's rules already clone
    /// whole) plus what the item rules add for `site`. Records the site's
    /// places on the current view for the first pass.
    pub(crate) fn site_prologue(&self, site: &TokenStream2, base: Vec<&syn::Ident>) -> SitePlan {
        let Some((current, enclosing)) = self.closure_frames.split_last() else {
            return plan(base, Vec::new(), &self.item_vars);
        };
        let base_names: HashSet<String> = base.iter().map(|id| id.to_string()).collect();
        // An enclosing view's binding, unless a frame between rebinds it.
        let mut outer: Vec<&syn::Ident> = Vec::new();
        for (depth, frame) in enclosing.iter().enumerate() {
            let Some(items) = &frame.items else { continue };
            let later = &self.closure_frames[depth + 1..];
            for (id, _) in &items.names {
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
            watched.extend(own.names.iter().map(|(id, _)| id.to_string()));
        }
        let places = item_places(site, &watched);

        let mut wholes: Vec<syn::Ident> = Vec::new();
        let mut fields: Vec<(Place, syn::Ident)> = Vec::new();
        let mut own_places = Vec::new();
        for place in places {
            if let Some(own) = own
                && let Some(id) = own.token(&place.root)
            {
                if own.contest.roots.contains(&place.root) {
                    wholes.push(id.clone());
                } else if let Some(field) = own.contest.fields.iter().find(|f| place.within(f)) {
                    fields.push((field.clone(), id.clone()));
                }
                own_places.push(place);
            } else if !base_names.contains(&place.root)
                && let Some(id) = outer.iter().find(|id| **id == place.root.as_str())
            {
                if place.path.is_empty() {
                    wholes.push((*id).clone());
                } else {
                    fields.push((place, (*id).clone()));
                }
            }
        }
        if let Some(own) = own {
            own.sites.borrow_mut().push(own_places);
        }

        let mut all = base;
        for id in &wholes {
            if !all.contains(&id) {
                all.push(id);
            }
        }
        // A field inside a binding cloned whole reads the whole clone; of the
        // rest, each narrowest place once.
        let whole_names: HashSet<String> = all.iter().map(|id| id.to_string()).collect();
        fields.retain(|(p, _)| !whole_names.contains(&p.root));
        let narrowest: Vec<(Place, syn::Ident)> = fields
            .iter()
            .filter(|(p, _)| !fields.iter().any(|(q, _)| q != p && p.within(q)))
            .cloned()
            .collect();
        let mut unique: Vec<(Place, syn::Ident)> = Vec::new();
        for field in narrowest {
            if !unique.iter().any(|(p, _)| *p == field.0) {
                unique.push(field);
            }
        }
        plan(all, unique, &self.item_vars)
    }
}

/// The plan cloning `wholes` whole and each of `fields` as a place, each under
/// a fresh `__rinch_itemN` (unique in the expansion: a nested site's clone
/// must never take an enclosing site's name).
///
/// A place is cloned by method call on a borrow of it, `(&chip.name).clone()`,
/// not by `Clone::clone`: when the binding is a reference (`T = &'static Row`)
/// a `move` closure captured the reference, so two sites compiled even with a
/// field that is not `Clone`. Method lookup then takes `<&F as Clone>`, a copy
/// of the borrow, where `Clone::clone(&row.f)` would fail; for an owned item
/// it takes `<F as Clone>`, a clone of the field.
fn plan(
    wholes: Vec<&syn::Ident>,
    fields: Vec<(Place, syn::Ident)>,
    vars: &Cell<usize>,
) -> SitePlan {
    let whole = shadow_clones(wholes);
    let mut targets = Vec::new();
    let mut binds = Vec::new();
    for (place, root) in fields {
        let n = vars.get();
        vars.set(n + 1);
        let var = format_ident!("__rinch_item{}", n);
        let source = place.expr(&root);
        binds.push(quote! {
            #[allow(unused_mut)]
            let mut #var = (&#source).clone();
        });
        targets.push((place, var));
    }
    SitePlan {
        shadows: quote! { #whole #(#binds)* },
        targets,
    }
}

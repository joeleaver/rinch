//! Code generation for a native `for` loop in RSX.

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};

use crate::node::{RsxForLoop, RsxNode};

use super::generate_children_body_acking;
use super::key_prologue::{key_relevant_leading_stmt_refs, read_idents};
use crate::dom_codegen::DomCodegenContext;
use crate::dom_codegen::captures::{
    collect_body_captures, collect_capture_idents, collect_capture_idents_outside_macros,
    collect_pat_ident_tokens, collect_pat_idents, contested_names, wrap_site,
};
use crate::dom_codegen::view_items::ViewItems;

/// Generate DOM code for a native `for` loop in RSX.
///
/// Desugars to `for_each_dom_typed()`. The iterator expression is auto-wrapped
/// in a `move ||` closure. If a `key:` prop is found on the first child element,
/// it's extracted as the key function.
///
/// The collection, key and view closures are all constructed together and all
/// capture by value, so each gets its own shadow clone of what it shares with
/// the others (issue #223) on top of the iterator expression's unconditional one
/// (issue #26 part 3+4).
pub fn generate_for_loop(
    for_loop: &RsxForLoop,
    parent_var: &syn::Ident,
    ctx: &mut DomCodegenContext,
) -> TokenStream2 {
    let pattern = &for_loop.pattern;
    let iter_expr = &for_loop.iter_expr;

    // Try to extract key from first child element's `key:` prop
    let (key_fn, key_source, explicit_key) = extract_key_expr(for_loop);

    // Leading `let`s the key expression depends on, so `key:` can reference a
    // let-bound value. Deliberately filtered — see `key_relevant_leading_stmts`.
    let leading_stmts = key_relevant_leading_stmt_refs(for_loop, &key_fn);

    // The loop pattern binds the item for the key and view closures, so neither
    // captures it and neither may shadow-clone it.
    let mut item_bound = HashSet::new();
    collect_pat_idents(pattern, &mut item_bound);

    // Key closure: include leading let statements so key: can reference
    // let-bound values. Each kept `let` is followed by its acknowledgements of
    // what the view reads (below; issue #394): the filter keeps a `let` whose
    // name the key merely *spells* — `let id = item.id;` beside `key: item.id`
    // — so the key closure can bind a name only the view uses.
    let key_body_acking = |acks: &HashSet<String>| {
        let stmts = leading_stmts.iter().map(|stmt| {
            let acked = match stmt {
                syn::Stmt::Local(local) => acknowledgements(&local.pat, acks),
                _ => TokenStream2::new(),
            };
            quote! { #stmt #acked }
        });
        quote! { { #(#stmts)* ::std::string::ToString::to_string(&(#key_fn)) } }
    };
    let key_body = key_body_acking(&HashSet::new());

    // The key and view closures each bind the loop pattern (and the view every
    // leading `let`), so a name only one of them reads is unused in the other,
    // and rustc reports it at the author's own pattern (issue #394). Each
    // closure therefore acknowledges the names its sibling reads — and only
    // those, so a name that *neither* reads still warns. Not a blanket
    // `#[allow]`: that would hide the author's own unused bindings too.
    //
    // The view acknowledges what an **explicit** `key:` reads. A fabricated
    // key (`format!("{:?}", item)`) reads the whole item by construction, so
    // acknowledging it would silence a loop whose author never names the item.
    let key_reads = if explicit_key {
        read_idents(&key_body)
    } else {
        HashSet::new()
    };

    let NestedView {
        body,
        param: view_param,
        opening: view_opening,
        ..
    } = ctx.view_of(for_loop, &item_bound, &key_reads);

    // Over-approximate on purpose: `body` is generated code, so a pattern name
    // that happens to spell a scaffolding identifier is taken as read. That can
    // only silence the key closure's half of a warning the view still gives.
    let view_reads = read_idents(&body);
    let key_acks = acknowledgements(pattern, &view_reads);
    let view_acks = acknowledgements(pattern, &key_reads);
    let key_body = key_body_acking(&view_reads);

    // Collection closure: move || iter_expr.into_iter().collect::<Vec<_>>()
    let collection = quote! {
        move || (#iter_expr).into_iter().collect::<Vec<_>>()
    };

    let key_closure = quote! {
        move |#pattern| {
            #key_acks
            #key_body
        }
    };

    let view_closure = quote! {
        move |#view_param, __child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
            #view_opening
            #view_acks
            let __scope = __child_scope;
            #body
        }
    };

    // Issue #26 part 3: pre-clone identifiers referenced by `iter_expr` so the
    // `move ||` collection closure can construct cleanly when the enclosing
    // scope is itself a non-FnOnce closure (e.g. an `if`/`match` branch). The
    // outer closure stays untouched; each call constructs a fresh shadow that
    // the inner closure consumes. Copy types' `.clone()` is a no-op.
    let iter_caps = collect_capture_idents(iter_expr);
    let key_caps = without(collect_body_captures(&key_body), &item_bound);
    let view_caps = without(collect_body_captures(&body), &item_bound);
    let shared = contested_names(&[&iter_caps, &key_caps, &view_caps]);

    // A name the iterator names only inside a macro (#3574) is cloned only by
    // the rule every other site follows (contested, or an outer capture),
    // where the move is `Copy` today: the unconditional clone above would
    // newly ask `Clone` of a value the collection closure moved before, when
    // macro bodies were not read.
    let outside_macros: HashSet<String> = collect_capture_idents_outside_macros(iter_expr)
        .iter()
        .map(|id| id.to_string())
        .collect();
    let iter_base = iter_caps
        .iter()
        .filter(|id| {
            let name = id.to_string();
            outside_macros.contains(&name) || shared.contains(&name) || ctx.is_outer_capture(&name)
        })
        .collect();
    let collection = wrap_site(&ctx.site_prologue(&collection, iter_base), collection);

    // The key and view closures are each passed through a pin that takes the
    // collection first (issue #3126). A shadow-clone prologue makes a closure
    // the tail of a block, and rustc type-checks a block argument before the
    // closure arguments that would have told it the item type, so `item.0` in
    // the view failed with E0282. The collection is bound to a local first, so
    // its type is known when the pin is checked, and inside the pin the closure
    // is a direct argument whose parameter takes the collection's item type.
    let key_closure = quote! { rinch::core::for_key_of(&__rinch_for_items, #key_closure) };
    let key_closure = wrap_site(
        &ctx.site_shadows(&key_closure, &key_caps, &shared),
        key_closure,
    );
    let view_closure = quote! { rinch::core::for_view_of(&__rinch_for_items, #view_closure) };
    let view_closure = wrap_site(
        &ctx.site_shadows(&view_closure, &view_caps, &shared),
        view_closure,
    );

    quote! {
        {
            let __rinch_for_items = #collection;
            let __rinch_for_key = #key_closure;
            let __rinch_for_view = #view_closure;
            rinch::core::for_each_dom_typed_with_key_source(
                __scope,
                &#parent_var,
                __rinch_for_items,
                __rinch_for_key,
                __rinch_for_view,
                #key_source
            );
        }
    }
}

/// A `for` view's generated body and how its closure binds the item.
///
/// A view whose sites overlap on the item is generated twice (issue #3127),
/// and so is everything in it. A nested view's body does not depend on the
/// enclosing view's clone plan: the plan only changes the prologues of the
/// enclosing view's own sites, which wrap the nested `for`'s closures, while
/// the nested body's sites read its own frame. So the body the first pass
/// generated is kept for the second, and each view is generated at most twice
/// whatever its depth, where regenerating it made the work grow as `2^depth`
/// (issue #3577).
///
/// An entry lives only while a view enclosing its `for` is being generated,
/// the span in which the `rsx!` tree it points into is alive and its `for` is
/// generated again only by that view's second pass.
#[derive(Clone)]
pub(crate) struct NestedView {
    node: *const RsxForLoop,
    body: TokenStream2,
    param: TokenStream2,
    opening: TokenStream2,
}

impl DomCodegenContext {
    /// The body of `for_loop`'s view: the one a first pass of an enclosing
    /// view kept, or a newly generated one.
    ///
    /// A first pass records the item places each site names; if two sites
    /// name overlapping places, a second pass reads the item from a clone at
    /// all but one (issue #3127).
    fn view_of(
        &mut self,
        for_loop: &RsxForLoop,
        item_bound: &HashSet<String>,
        key_reads: &HashSet<String>,
    ) -> NestedView {
        if let Some(kept) = self
            .nested_views
            .iter()
            .find(|kept| std::ptr::eq(kept.node, for_loop))
        {
            return kept.clone();
        }
        let pattern = &for_loop.pattern;
        let mark = self.nested_views.len();
        let view = self.next_id();
        let whole = format_ident!("__rinch_row{}", view);
        let generate_view = |ctx: &mut DomCodegenContext, plan| {
            let items = ViewItems::new(pattern, whole.clone(), view, plan);
            ctx.push_view_frame(item_bound.clone(), items);
            let body = generate_children_body_acking(&for_loop.children, ctx, key_reads);
            (body, ctx.pop_view_frame())
        };
        let (mut body, mut items) = generate_view(self, Vec::new());
        if let Some(plan) = items.as_ref().and_then(ViewItems::plan) {
            (body, items) = generate_view(self, plan);
        }
        // The views nested in this one have served its second pass.
        self.nested_views.truncate(mark);
        let (param, opening) = match &items {
            Some(items) => items.view_binding(pattern),
            None => (quote! { #pattern }, TokenStream2::new()),
        };
        let generated = NestedView {
            node: for_loop,
            body,
            param,
            opening,
        };
        if self.in_view() {
            self.nested_views.push(generated.clone());
        }
        generated
    }
}

/// `let _ = &name;` for every name `pat` binds that is also in `reads`, in a
/// stable order.
///
/// A borrow dropped on the spot: it counts as a use for `unused_variables`, and
/// moves, copies and evaluates nothing. Emitted immediately after the binding
/// is introduced, before any statement could move it.
///
/// Each acknowledgement is the pattern's own identifier token, never a name
/// rebuilt from its string: inside a user's `macro_rules!` (`for $it in …`)
/// only the original token carries the hygiene that resolves to the binding.
///
/// `reads` is compared by **string**, which ignores hygiene: two different
/// `item`s from two syntax contexts count as one. That is safe in the one
/// direction it can err — it can only add an acknowledgement, and the
/// acknowledgement names the pattern's own token, so it always resolves to
/// this binding. It never misses one (a read of this binding has this
/// binding's string). The cost is a lost `unused variable` warning in that
/// case — the same kind of over-approximation `read_idents` makes for path
/// segments.
pub(super) fn acknowledgements(pat: &syn::Pat, reads: &HashSet<String>) -> TokenStream2 {
    let mut idents = Vec::new();
    collect_pat_ident_tokens(pat, &mut idents);
    idents.retain(|id| reads.contains(&id.to_string()));
    idents.sort_by_key(|id| id.to_string());
    idents.dedup_by_key(|id| id.to_string());
    quote! { #( let _ = &#idents; )* }
}

/// Drop the names `bound` introduces from a capture list — they are the
/// closure's own parameters, not values reaching it from the enclosing scope.
fn without(caps: Vec<syn::Ident>, bound: &HashSet<String>) -> Vec<syn::Ident> {
    caps.into_iter()
        .filter(|id| !bound.contains(&id.to_string()))
        .collect()
}

/// Extract a `key:` expression from the first child element of a for loop.
///
/// Returns the key expression token stream **and** a `rinch::core::KeySource`
/// expression saying who chose it. If no `key:` prop is found the key falls back
/// to Debug formatting what the loop pattern binds (the item, for a plain
/// name), and the `KeySource::Fallback` marker tells
/// `for_each_dom` that a repeat of such a key is not a user error: `for tag in
/// ["rust", "rust", "gui"]` is an ordinary list, so the fabricated key is
/// uniquified by occurrence ordinal rather than the row being dropped (issue
/// #185). The `bool` is `true` for an explicit `key:` — the same fact as the
/// marker, in a form codegen can branch on.
///
/// Note: The `key:` prop is left on the element. HTML codegen treats `key`
/// as a special attribute and skips it (it would just become a harmless
/// `set_attribute("key", ...)` otherwise).
fn extract_key_expr(for_loop: &RsxForLoop) -> (TokenStream2, TokenStream2, bool) {
    // Look for key: prop on the first child element (skip leading let statements)
    let first_element = for_loop
        .children
        .iter()
        .find(|c| !matches!(c, RsxNode::Statement(_)));

    if let Some(RsxNode::Element(el)) = first_element
        && let Some(key_prop) = el.props.iter().find(|p| p.name == "key")
    {
        let key_expr = &key_prop.value;
        return (
            quote! { #key_expr },
            quote! { rinch::core::KeySource::Explicit },
            true,
        );
    }

    // No key prop found: key the row by the `Debug` text of what the pattern
    // binds, which is all the view can tell rows apart by. Not the pattern
    // itself in expression position, which only a name or a tuple of names
    // is (issue #3576: `Chip { id, .. }`, `_`, `(n, _)`, `ref name`). A plain
    // name or a flat tuple of names gives the same text as before.
    let mut bound = Vec::new();
    collect_pat_ident_tokens(&for_loop.pattern, &mut bound);
    let mut seen = HashSet::new();
    bound.retain(|id| seen.insert(id.to_string())); // an or-pattern repeats them
    let value = match bound.as_slice() {
        [one] => quote! { #one },
        many => quote! { ( #(#many),* ) },
    };
    (
        quote! { format!("{:?}", #value) },
        quote! { rinch::core::KeySource::Fallback },
        false,
    )
}

#[cfg(test)]
#[path = "for_loop_tests.rs"]
mod tests;

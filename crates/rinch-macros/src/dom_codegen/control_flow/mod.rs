//! Control flow DOM code generation.
//!
//! Handles `Fragment` and native `if`/`for`/`match` control flow in RSX.

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

use crate::element::RsxElement;
use crate::node::{RsxElseBranch, RsxForLoop, RsxIfBlock, RsxMatchBlock, RsxNode};

/// Which leading `let`s of a `for` body its key closure needs (#394).
mod key_prologue;

use key_prologue::{key_relevant_leading_stmt_refs, read_idents};

use super::DomCodegenContext;
use super::captures::{
    collect_body_captures, collect_capture_idents, collect_pat_ident_tokens, collect_pat_idents,
    contested_names, shadow_clones, wrap_site,
};

/// Generate DOM code for a Fragment (just renders children in an invisible wrapper).
pub fn element_to_dom_fragment(element: &RsxElement, ctx: &mut DomCodegenContext) -> TokenStream2 {
    let container_var = ctx.next_var("fragment");

    // Generate children - Show/For use marker-based insertion
    let children_code: Vec<TokenStream2> = element
        .children
        .iter()
        .map(|child| super::generate_child_code(child, &container_var, ctx))
        .collect();

    // Use a span as a lightweight container
    quote! {
        {
            let #container_var = __scope.create_element("div");
            #container_var.set_attribute("data-fragment", "true");
            #(#children_code)*
            #container_var
        }
    }
}

// ============================================================================
// Native Control Flow Codegen (if / for / match)
// ============================================================================

/// Generate DOM code for a native `if` / `else if` / `else` block in RSX.
///
/// Desugars to `show_dom()` calls. The condition is auto-wrapped in a `move ||` closure
/// to make it reactive. `else if` chains become nested `show_dom` calls.
///
/// All three closures — condition, then, else — are constructed as arguments to
/// one `show_dom` call, whichever way the condition goes, so a value two of them
/// name is moved twice. Each site therefore gets its own shadow clone of what it
/// shares (issue #223); see [`super::captures`].
pub fn generate_if_block(
    if_block: &RsxIfBlock,
    parent_var: &syn::Ident,
    ctx: &mut DomCodegenContext,
) -> TokenStream2 {
    let condition = &if_block.condition;

    // Build the condition closure
    let when_closure = if if_block.is_if_let {
        // if let Some(x) = expr { ... }
        // Condition: move || matches!(expr, Pattern)
        //
        // `matches!` only asks whether the pattern fits, so every name the
        // pattern binds is unused *here* — and rustc would report it at the
        // author's own `if let`, even though the branch closure below
        // re-destructures and uses it (issue #391). The lint is allowed on this
        // statement alone: the branch's `let #pattern = …` carries none, so a
        // binding the branch genuinely never reads still warns, once, there.
        let pattern = if_block.pattern.as_ref().unwrap();
        quote! {
            move || {
                #[allow(unused_variables)]
                let __rsx_if_let_matched = matches!(#condition, #pattern);
                __rsx_if_let_matched
            }
        }
    } else {
        // Plain if: move || condition
        quote! { move || { #condition } }
    };
    let cond_caps = collect_capture_idents(condition);

    // Build then closure from children
    let (then_closure, then_caps) = generate_branch_closure(&if_block.then_children, if_block, ctx);

    // Build else closure
    let (else_closure, else_caps) = match &if_block.else_branch {
        Some(RsxElseBranch::Else(children)) => {
            let (closure, caps) = generate_children_closure(children, ctx);
            (Some(closure), caps)
        }
        Some(RsxElseBranch::ElseIf(inner_if)) => {
            // Nested else-if: the else branch renders a transparent wrapper
            // containing a nested show_dom
            let wrapper_var = ctx.next_var("elif_wrap");
            ctx.push_closure_frame(HashSet::new());
            let nested = generate_if_block(inner_if, &wrapper_var, ctx);
            ctx.pop_closure_frame();
            let body = quote! {
                let #wrapper_var = rinch::core::dom::create_contents_wrapper(__scope);
                #nested
                #wrapper_var
            };
            let caps = collect_body_captures(&body);
            let closure = quote! {
                move |__child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
                    let __scope = __child_scope;
                    #body
                }
            };
            (Some(closure), caps)
        }
        None => (None, Vec::new()),
    };

    let shared = contested_names(&[&cond_caps, &then_caps, &else_caps]);
    let when_closure = wrap_site(&ctx.site_shadows(&cond_caps, &shared), when_closure);
    let then_closure = wrap_site(&ctx.site_shadows(&then_caps, &shared), then_closure);
    let else_option = match else_closure {
        Some(closure) => {
            let closure = wrap_site(&ctx.site_shadows(&else_caps, &shared), closure);
            quote! { Some(#closure) }
        }
        None => {
            quote! { None::<fn(&mut rinch::core::dom::RenderScope) -> rinch::core::dom::NodeHandle> }
        }
    };

    // An `if let` whose pattern binds a name re-reads that value in its branch,
    // so the branch is rebuilt when the condition re-runs and still matches
    // (issue #2105). A plain `if`, or a pattern that binds nothing, keeps the
    // build-once-per-show `show_dom`, and so does `#[once]`.
    let show_fn = if if_block.is_if_let
        && !if_block.once
        && if_block
            .pattern
            .as_ref()
            .is_some_and(super::captures::pattern_binds_a_value)
    {
        quote! { rinch::core::show_dom_rebinding }
    } else {
        quote! { rinch::core::show_dom }
    };

    quote! {
        {
            #show_fn(
                __scope,
                &#parent_var,
                #when_closure,
                #then_closure,
                #else_option
            );
        }
    }
}

/// Generate a render closure for `if` then-branch children, and the values it
/// captures from the enclosing scope.
///
/// For `if let`, the closure re-destructures the expression to bind variables —
/// which is why an `if let` scrutinee is captured by the then closure as well as
/// by the condition closure.
fn generate_branch_closure(
    children: &[RsxNode],
    if_block: &RsxIfBlock,
    ctx: &mut DomCodegenContext,
) -> (TokenStream2, Vec<syn::Ident>) {
    // An `if let` pattern binds its names inside the branch, so a closure built
    // there may move them: they are fresh on every run of the branch.
    let mut bound = HashSet::new();
    if let Some(pattern) = if_block.pattern.as_ref() {
        collect_pat_idents(pattern, &mut bound);
    }

    ctx.push_closure_frame(bound);
    let children_body = generate_children_body(children, ctx);
    ctx.pop_closure_frame();

    let body = if if_block.is_if_let {
        // Re-destructure to bind variables in the then branch
        let pattern = if_block.pattern.as_ref().unwrap();
        let condition = &if_block.condition;
        quote! {
            #[allow(unreachable_patterns)]
            let #pattern = #condition else { unreachable!() };
            #children_body
        }
    } else {
        children_body
    };

    let caps = collect_body_captures(&body);
    let closure = quote! {
        move |__child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
            let __scope = __child_scope;
            #body
        }
    };
    (closure, caps)
}

/// Generate a render closure from a list of RSX children, and the values it
/// captures from the enclosing scope.
pub(super) fn generate_children_closure(
    children: &[RsxNode],
    ctx: &mut DomCodegenContext,
) -> (TokenStream2, Vec<syn::Ident>) {
    ctx.push_closure_frame(HashSet::new());
    let body = generate_children_body(children, ctx);
    ctx.pop_closure_frame();

    let caps = collect_body_captures(&body);
    let closure = quote! {
        move |__child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
            let __scope = __child_scope;
            #body
        }
    };
    (closure, caps)
}

/// Generate the body code for a list of RSX children, returning a single NodeHandle.
///
/// If there's one child, it's returned directly. Multiple children are wrapped
/// in a transparent wrapper (`create_contents_wrapper`: a `<g>` in SVG content,
/// else a `display:contents` div). Leading `let` statements are emitted before
/// the RSX content.
fn generate_children_body(children: &[RsxNode], ctx: &mut DomCodegenContext) -> TokenStream2 {
    generate_children_body_acking(children, ctx, &HashSet::new())
}

/// [`generate_children_body`], acknowledging the names in `acks` that a leading
/// `let` binds: each gets a `let _ = &name;` right after the `let` that binds
/// it, which counts as a use for `unused_variables` and does nothing else.
///
/// A `for` body's leading `let`s run in the view closure *and* — the ones the
/// key reads — in the key closure (issue #394): a `let` whose binding only
/// `key:` reads is used there and unused here. Right after its own `let` is
/// the one place the borrow is always legal: nothing later in the prologue can
/// have moved it yet.
fn generate_children_body_acking(
    children: &[RsxNode],
    ctx: &mut DomCodegenContext,
    acks: &HashSet<String>,
) -> TokenStream2 {
    // Partition into leading statements and trailing RSX nodes
    let mut statements = Vec::new();
    let mut rsx_children = Vec::new();
    let mut past_statements = false;

    for child in children {
        if !past_statements {
            if let RsxNode::Statement(stmt) = child {
                // A leading `let` binds a local of *this* body, fresh on every
                // run, so a closure built below may still move it (issue #223).
                ctx.bind_statement(stmt);
                statements.push(stmt);
                continue;
            }
            past_statements = true;
        }
        rsx_children.push(child);
    }

    let stmt_code: Vec<TokenStream2> = statements
        .iter()
        .map(|stmt| {
            let acked = match stmt {
                syn::Stmt::Local(local) => acknowledgements(&local.pat, acks),
                _ => TokenStream2::new(),
            };
            quote! { #stmt #acked }
        })
        .collect();

    if rsx_children.is_empty() {
        quote! {
            #(#stmt_code)*
            __scope.create_element("div")
        }
    } else if rsx_children.len() == 1 {
        // Single child — check if it's a control flow node that needs a parent
        match rsx_children[0] {
            RsxNode::IfBlock(_) | RsxNode::ForLoop(_) | RsxNode::MatchBlock(_) => {
                // Control flow nodes insert into a parent, so we need a wrapper
                let wrapper = ctx.next_var("cf_wrap");
                let child_code = super::generate_child_code(rsx_children[0], &wrapper, ctx);
                quote! {
                    {
                        #(#stmt_code)*
                        let #wrapper = rinch::core::dom::create_contents_wrapper(__scope);
                        #child_code
                        #wrapper
                    }
                }
            }
            _ => {
                let child_code = super::node_to_dom(rsx_children[0], ctx);
                quote! {
                    {
                        #(#stmt_code)*
                        #child_code
                    }
                }
            }
        }
    } else {
        let wrapper = ctx.next_var("branch_wrap");
        let children_code: Vec<TokenStream2> = rsx_children
            .iter()
            .map(|child| super::generate_child_code(child, &wrapper, ctx))
            .collect();
        quote! {
            {
                #(#stmt_code)*
                let #wrapper = rinch::core::dom::create_contents_wrapper(__scope);
                #(#children_code)*
                #wrapper
            }
        }
    }
}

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
        quote! { { #(#stmts)* ::std::string::ToString::to_string(&#key_fn) } }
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

    // Build the view closure body from children
    ctx.push_closure_frame(item_bound.clone());
    let body = generate_children_body_acking(&for_loop.children, ctx, &key_reads);
    ctx.pop_closure_frame();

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
        move |#pattern, __child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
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

    let collection = wrap_site(&shadow_clones(iter_caps.iter()), collection);
    let key_closure = wrap_site(&ctx.site_shadows(&key_caps, &shared), key_closure);
    let view_closure = wrap_site(&ctx.site_shadows(&view_caps, &shared), view_closure);

    quote! {
        {
            rinch::core::for_each_dom_typed_with_key_source(
                __scope,
                &#parent_var,
                #collection,
                #key_closure,
                #view_closure,
                #key_source
            );
        }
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
fn acknowledgements(pat: &syn::Pat, reads: &HashSet<String>) -> TokenStream2 {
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
/// to Debug formatting the item, and the `KeySource::Fallback` marker tells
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

    // No key prop found — use debug format of the item as key (fallback)
    let pattern = &for_loop.pattern;
    (
        quote! { format!("{:?}", #pattern) },
        quote! { rinch::core::KeySource::Fallback },
        false,
    )
}

/// Generate DOM code for a native `match` block in RSX.
///
/// Desugars to `match_dom()`. The scrutinee is evaluated in a discriminant closure
/// that returns a branch index. Each arm becomes a boxed render closure.
///
/// The scrutinee is emitted once per arm on top of the discriminant, and every
/// arm closure is constructed — so a `match` shares the `if`/`else` defect twice
/// over, and takes the same per-site shadow clones (issue #223).
pub fn generate_match_block(
    match_block: &RsxMatchBlock,
    parent_var: &syn::Ident,
    ctx: &mut DomCodegenContext,
) -> TokenStream2 {
    let scrutinee = &match_block.scrutinee;
    let num_arms = match_block.arms.len();

    // Build the discriminant closure: move || match scrutinee { pat => 0, pat => 1, ... }
    let discriminant_arms: Vec<TokenStream2> = match_block
        .arms
        .iter()
        .enumerate()
        .map(|(i, arm)| {
            let pat = &arm.pattern;
            let idx = i;
            if let Some(ref guard) = arm.guard {
                quote! { #pat if #guard => #idx, }
            } else {
                quote! { #pat => #idx, }
            }
        })
        .collect();

    // The discriminant only picks an arm, so every name an arm's pattern binds
    // is unused here; the arm's own closure below re-matches and is where a
    // binding is read or not. `unused_variables` is therefore allowed on this
    // match and NOT on the arm's, so a used binding stays silent and a binding
    // the arm never reads still warns, once, from the arm (issue #391's shape).
    let discriminant = quote! {
        move || -> usize {
            #[allow(unreachable_patterns, unused_variables)]
            match #scrutinee {
                #(#discriminant_arms)*
                _ => #num_arms, // out-of-range = no branch rendered
            }
        }
    };
    let discriminant_caps = collect_capture_idents(scrutinee);

    // Build branch bodies. Each one re-evaluates the scrutinee to bind pattern
    // variables, using `match` with the specific pattern + a catch-all
    // unreachable.
    let arm_bodies: Vec<(TokenStream2, Vec<syn::Ident>)> = match_block
        .arms
        .iter()
        .map(|arm| {
            let pat = &arm.pattern;
            let guard_check = arm.guard.as_ref().map(|g| quote! { if #g });

            // The arm pattern binds its names inside the arm body.
            let mut bound = HashSet::new();
            collect_pat_idents(pat, &mut bound);
            ctx.push_closure_frame(bound);
            let body = generate_children_body(&arm.children, ctx);
            ctx.pop_closure_frame();

            let arm_body = quote! {
                #[allow(unreachable_patterns, irrefutable_let_patterns)]
                match #scrutinee {
                    #pat #guard_check => { #body }
                    _ => unreachable!()
                }
            };
            let caps = collect_body_captures(&arm_body);
            (arm_body, caps)
        })
        .collect();

    let mut sites: Vec<&[syn::Ident]> = vec![&discriminant_caps];
    sites.extend(arm_bodies.iter().map(|(_, caps)| caps.as_slice()));
    let shared = contested_names(&sites);

    let discriminant = wrap_site(&ctx.site_shadows(&discriminant_caps, &shared), discriminant);
    let branch_closures: Vec<TokenStream2> = arm_bodies
        .iter()
        .map(|(arm_body, caps)| {
            let closure = quote! {
                move |__child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
                    let __scope = __child_scope;
                    #arm_body
                }
            };
            let closure = wrap_site(&ctx.site_shadows(caps, &shared), closure);
            quote! {
                Box::new(#closure) as Box<dyn Fn(&mut rinch::core::dom::RenderScope) -> rinch::core::dom::NodeHandle>
            }
        })
        .collect();

    // An arm whose pattern binds a name is rebuilt when the discriminant
    // re-runs and picks it again (issue #2105). When no arm binds, or `#[once]`
    // is on the `match` or on every arm that binds, the plain `match_dom` is
    // emitted, unchanged.
    let rebinding: Vec<bool> = match_block
        .arms
        .iter()
        .map(|arm| {
            !match_block.once && !arm.once && super::captures::pattern_binds_a_value(&arm.pattern)
        })
        .collect();
    if rebinding.iter().any(|b| *b) {
        return quote! {
            {
                rinch::core::match_dom_rebinding(
                    __scope,
                    &#parent_var,
                    #discriminant,
                    ::std::vec::Vec::from([#(#branch_closures),*]),
                    ::std::vec::Vec::from([#(#rebinding),*])
                );
            }
        };
    }

    quote! {
        {
            rinch::core::match_dom(
                __scope,
                &#parent_var,
                #discriminant,
                ::std::vec::Vec::from([#(#branch_closures),*])
            );
        }
    }
}

#[cfg(test)]
mod shadow_tests;

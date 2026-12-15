//! Control flow DOM code generation.
//!
//! Handles `Fragment` and native `if`/`for`/`match` control flow in RSX.

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

use crate::element::RsxElement;
use crate::node::{RsxElseBranch, RsxIfBlock, RsxMatchBlock, RsxNode};

/// The `for` loop: its collection, key and view closures.
mod for_loop;
/// Which leading `let`s of a `for` body its key closure needs (#394).
mod key_prologue;

pub(crate) use for_loop::NestedView;
use for_loop::acknowledgements;
pub use for_loop::generate_for_loop;

use super::DomCodegenContext;
use super::captures::{
    collect_body_captures, collect_capture_idents, collect_pat_idents, contested_names, wrap_site,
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
    let when_closure = wrap_site(
        &ctx.site_shadows(&when_closure, &cond_caps, &shared),
        when_closure,
    );
    let then_closure = wrap_site(
        &ctx.site_shadows(&then_closure, &then_caps, &shared),
        then_closure,
    );
    let else_option = match else_closure {
        Some(closure) => {
            let closure = wrap_site(&ctx.site_shadows(&closure, &else_caps, &shared), closure);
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

    let discriminant = wrap_site(
        &ctx.site_shadows(&discriminant, &discriminant_caps, &shared),
        discriminant,
    );
    let branch_closures: Vec<TokenStream2> = arm_bodies
        .iter()
        .map(|(arm_body, caps)| {
            let closure = quote! {
                move |__child_scope: &mut rinch::core::dom::RenderScope| -> rinch::core::dom::NodeHandle {
                    let __scope = __child_scope;
                    #arm_body
                }
            };
            let closure = wrap_site(&ctx.site_shadows(&closure, caps, &shared), closure);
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

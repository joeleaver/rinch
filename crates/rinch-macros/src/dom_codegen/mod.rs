//! DOM code generation for fine-grained reactive rendering.
//!
//! This module provides an alternative code generation path that creates
//! DOM nodes directly with Effects for reactive expressions.
//!
//! # Architecture
//!
//! Instead of generating HTML strings:
//! ```ignore
//! Element::Html(format!("<p>Count: {}</p>", count.get()))
//! ```
//!
//! This generates DOM construction code with Effects:
//! ```ignore
//! {
//!     let p = __scope.create_element("p");
//!     let text = __scope.create_text("Count: ");
//!     let value = __scope.create_text("");
//!
//!     // Reactive binding
//!     let value_handle = value.clone();
//!     let count_clone = count.clone();
//!     __scope.create_effect(move || {
//!         value_handle.set_text(&count_clone.get().to_string());
//!     });
//!
//!     p.append_child(&text);
//!     p.append_child(&value);
//!     p
//! }
//! ```
//!
//! # Usage
//!
//! This module is enabled when the `fine-grained` feature is active.
//! Components must accept a `&mut RenderScope` parameter and return a `NodeHandle`.

mod block_items;
pub(crate) mod captures;
mod component;
pub mod component_codegen;
mod component_props;
mod control_flow;
mod handler_owner;
pub mod helpers;
pub mod html;
mod html_events;
mod item_places;
mod macro_args;
mod view_items;
mod window_codegen;

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

use crate::element::RsxElement;
use crate::helpers::{get_closure_expr, is_literal_expr};
use crate::node::RsxNode;
use crate::tags;

use captures::{collect_capture_idents, is_move_closure, shadow_clones};
use control_flow::NestedView;
use view_items::{Frame, ViewItems};

/// Context for DOM code generation.
pub struct DomCodegenContext {
    /// Counter for generating unique variable names.
    var_counter: usize,
    /// Whether we're inside an effect (for nested reactive expressions).
    #[allow(dead_code)]
    in_effect: bool,
    /// One frame per enclosing generated closure body, innermost last, each
    /// holding the names that body binds for itself (`let` statements, the
    /// `for` pattern, the `if let` pattern, a `match` arm's pattern).
    ///
    /// `closure_frames[0]` is the `rsx!` root: code there runs once, so nothing
    /// it constructs can move out of a repeated capture. Every deeper frame is
    /// a body that runs more than once — a branch, an arm, a per-item view, an
    /// effect — which is what makes a name from *outside* it contested
    /// (issue #223). See [`captures`].
    closure_frames: Vec<Frame>,
    /// Whether the code being generated is in a **caller-owned region**
    /// (issue #3030): the children of a re-rendering component, down to the
    /// next `for`/`if`/`match` body — code the caller wrote but that runs
    /// inside one render of that component. Its handlers run under the
    /// caller's owner (`__rinch_caller_owner`, which the render body binds);
    /// see `handler_owner`. A nested re-rendering component extends the
    /// region; a control-flow body ends it, since a row or a branch is the
    /// creator of what is written inside it.
    caller_region: bool,
    /// `caller_region` as it was when each frame of `closure_frames` was
    /// pushed, restored when it pops.
    saved_regions: Vec<bool>,
    /// Set by [`generate_component_children`] for the one child it is about
    /// to generate, and taken by [`generate_child_code`]: that child is one of
    /// a component's `children`, not a child of an element.
    component_child: bool,
    /// The generated bodies of the `for` views nested in the views being
    /// generated, for those views' second pass (issue #3577; see
    /// `control_flow::for_loop`).
    nested_views: Vec<NestedView>,
}

impl DomCodegenContext {
    pub fn new() -> Self {
        Self {
            var_counter: 0,
            in_effect: false,
            closure_frames: vec![Frame::default()],
            caller_region: false,
            saved_regions: Vec::new(),
            component_child: false,
            nested_views: Vec::new(),
        }
    }

    /// Enter a generated closure body that may run more than once. `bound` is
    /// what the body binds for itself before any of its RSX is generated.
    ///
    /// Such a body (a `for` row, an `if` branch, a `match` arm) is the creator
    /// of the handlers written in it, so it ends any caller-owned region.
    pub(crate) fn push_closure_frame(&mut self, bound: HashSet<String>) {
        self.saved_regions
            .push(std::mem::take(&mut self.caller_region));
        self.closure_frames.push(Frame { bound, items: None });
    }

    /// [`Self::push_closure_frame`] for a `for` view, which also records the
    /// sites that name its item (issue #3127; see [`view_items`]).
    pub(crate) fn push_view_frame(&mut self, bound: HashSet<String>, items: ViewItems) {
        self.push_closure_frame(bound);
        if let Some(frame) = self.closure_frames.last_mut() {
            frame.items = Some(items);
        }
    }

    /// Leave a frame [`Self::push_view_frame`] entered, returning what it
    /// recorded about its item.
    pub(crate) fn pop_view_frame(&mut self) -> Option<ViewItems> {
        let items = self.closure_frames.last_mut().and_then(|f| f.items.take());
        self.pop_closure_frame();
        items
    }

    /// A fresh number, for names that must differ between generated scopes.
    pub(crate) fn next_id(&mut self) -> usize {
        self.var_counter += 1;
        self.var_counter
    }

    /// Enter the children of a re-rendering component: a closure frame that
    /// starts a caller-owned region, or extends the one it is already in
    /// (issue #3030).
    pub(crate) fn push_caller_frame(&mut self) {
        self.saved_regions.push(self.caller_region);
        self.caller_region = true;
        self.closure_frames.push(Frame::default());
    }

    /// Leave the frame the last `push_closure_frame` or `push_caller_frame`
    /// entered.
    pub(crate) fn pop_closure_frame(&mut self) {
        self.closure_frames.pop();
        self.caller_region = self.saved_regions.pop().unwrap_or(false);
    }

    /// Whether the code being generated is in a caller-owned region.
    pub(crate) fn in_caller_region(&self) -> bool {
        self.caller_region
    }

    /// Record the names a `let` statement of the current body binds, so a
    /// closure built later in that body may still move them: they are a fresh
    /// local on every run, not a capture from outside.
    pub(crate) fn bind_statement(&mut self, stmt: &syn::Stmt) {
        let syn::Stmt::Local(local) = stmt else {
            return;
        };
        if let Some(frame) = self.closure_frames.last_mut() {
            let mut names = HashSet::new();
            captures::collect_pat_idents(&local.pat, &mut names);
            // A `let` that rebinds an item name hides the item (issue #3127).
            if let Some(items) = &mut frame.items {
                names.iter().for_each(|name| items.unbind(name));
            }
            frame.bound.extend(names);
        }
    }

    /// Whether `name` reaches this site from outside the repeatable body that
    /// encloses it — i.e. building a `'static move` closure from it here would
    /// move out of an `Fn`/`FnMut` capture, which only compiles today when the
    /// value is `Copy`.
    fn is_outer_capture(&self, name: &str) -> bool {
        self.closure_frames.len() > 1
            && !self
                .closure_frames
                .last()
                .is_some_and(|frame| frame.bound.contains(name))
    }

    /// The shadow-clone prologue for one closure-construction site.
    ///
    /// `caps` is what the site's closure captures; `shared` is what sibling
    /// sites of the same construct also capture. A name is cloned when it is
    /// contested either way, and left alone otherwise — see [`captures`] for
    /// why both cases are provably `Copy` today.
    ///
    /// `site` is the closure the site builds, as it will be emitted: on a
    /// `for` view's frame, an item binding it names may be read from a clone
    /// made at the top of the view (issue #3127; see [`view_items`]).
    pub(crate) fn site_shadows(
        &self,
        site: &TokenStream2,
        caps: &[syn::Ident],
        shared: &HashSet<String>,
    ) -> TokenStream2 {
        let base = caps
            .iter()
            .filter(|id| {
                let name = id.to_string();
                shared.contains(&name) || self.is_outer_capture(&name)
            })
            .collect();
        self.site_prologue(site, base)
    }

    /// Generate a unique variable name.
    pub(crate) fn next_var(&mut self, prefix: &str) -> syn::Ident {
        let name = format!("__{}{}", prefix, self.var_counter);
        self.var_counter += 1;
        syn::Ident::new(&name, proc_macro2::Span::call_site())
    }
}

/// Nothing is contested with a sibling site — used where a construct has only
/// one closure to build.
pub(crate) fn no_siblings() -> HashSet<String> {
    HashSet::new()
}

impl Default for DomCodegenContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Generate the code that builds a component's `children` into `template`,
/// the `<template>` element the component later reads them from.
///
/// Each child written in the caller's `rsx!` stays **one** entry of the
/// component's `children` slice: a `{vec}` or `{option}` is one wrapper node
/// (`IntoNode::into_node`), as it always was. A component may split its
/// children by position — `ContextMenu` takes `children[0]` as its target and
/// the rest as menu items — so flattening a list there would hand it a
/// different set of children (review of #3274). Only an element's children
/// go in bare.
pub(crate) fn generate_component_children(
    children: &[RsxNode],
    template: &syn::Ident,
    ctx: &mut DomCodegenContext,
) -> Vec<TokenStream2> {
    children
        .iter()
        .map(|child| {
            ctx.component_child = true;
            generate_child_code(child, template, ctx)
        })
        .collect()
}

/// Generate child code for a parent element.
///
/// Control flow elements use marker-based rendering and insert directly
/// into the parent. Other children are appended normally.
pub(crate) fn generate_child_code(
    child: &RsxNode,
    parent_var: &syn::Ident,
    ctx: &mut DomCodegenContext,
) -> TokenStream2 {
    // Taken here, so the flag reaches this child only, never its descendants.
    let component_child = std::mem::take(&mut ctx.component_child);
    match child {
        RsxNode::IfBlock(if_block) => {
            // Native if/else inserts marker + content directly into parent
            control_flow::generate_if_block(if_block, parent_var, ctx)
        }
        RsxNode::ForLoop(for_loop) => {
            // Native for loop inserts marker + items directly into parent
            control_flow::generate_for_loop(for_loop, parent_var, ctx)
        }
        RsxNode::MatchBlock(match_block) => {
            // Native match inserts marker + content directly into parent
            control_flow::generate_match_block(match_block, parent_var, ctx)
        }
        RsxNode::Statement(stmt) => {
            // Emit statement directly (e.g., `let x = ...;`). Its bindings are
            // locals of the body being generated, so a closure built later in
            // that body may move them (issue #223).
            ctx.bind_statement(stmt);
            quote! { #stmt }
        }
        RsxNode::Element(element) if component_codegen::has_reactive_component_props(element) => {
            // Reactive components insert directly into parent (like control flow)
            // to avoid display:contents wrapper divs that Taffy can't layout
            component_codegen::generate_reactive_component_stmt(element, parent_var, ctx)
        }
        RsxNode::Expr(expr)
            if !component_child && !is_literal_expr(expr) && get_closure_expr(expr).is_none() =>
        {
            // An expression child goes straight into its parent element
            // (`IntoNode::append_into`): a `Vec`/`Option` of nodes takes no
            // wrapper, which inside an `<svg>` would be an unpainted HTML
            // `<div>` (#3274). While it is evaluated, its parent is declared
            // the destination, so a wrapper the expression itself builds (an
            // `rsx!` with control flow at its root) suits the parent.
            let dest = ctx.next_var("dest");
            quote! {
                let #dest = rinch::core::dom::build_into(__scope, &#parent_var);
                rinch::core::IntoNode::append_into(#expr, __scope, &#parent_var);
                ::core::mem::drop(#dest);
            }
        }
        RsxNode::Element(element) if !component_child && element.is_rinch_component() => {
            // A component built for this parent: a wrapper at its root (control
            // flow at the root of its `rsx!`) suits the parent (#3274). Not for
            // another component's child: its `<template>` is not where it ends up.
            let child_var = ctx.next_var("child");
            let dest = ctx.next_var("dest");
            let child_dom = node_to_dom(child, ctx);
            quote! {
                let #dest = rinch::core::dom::build_into(__scope, &#parent_var);
                let #child_var = #child_dom;
                ::core::mem::drop(#dest);
                #parent_var.append_child(&#child_var);
            }
        }
        _ => {
            let child_var = ctx.next_var("child");
            let child_dom = node_to_dom(child, ctx);
            quote! {
                let #child_var = #child_dom;
                #parent_var.append_child(&#child_var);
            }
        }
    }
}

/// Generate DOM construction code for an RSX element.
pub fn element_to_dom(element: &RsxElement, ctx: &mut DomCodegenContext) -> TokenStream2 {
    let name = element.name.to_string();

    // Special handling for Fragment - just wraps children in a span
    if name == "Fragment" {
        return control_flow::element_to_dom_fragment(element, ctx);
    }

    // Special handling for ThemeProvider - wraps children with reactive theme
    if name == "ThemeProvider" {
        return component::element_to_dom_theme_provider(element, ctx);
    }

    // A window of the app, its children built in its own document (#2416).
    if name == "Window" {
        return window_codegen::element_to_dom_window(element, ctx);
    }

    // Check if this is a rinch component (handled differently)
    if element.is_rinch_component() {
        return component::element_to_dom_component(element, ctx);
    }

    // A lowercase name that is not a tag is almost always a lowercase
    // `#[component]` function, which `rsx!` cannot recognise: it decides
    // component-or-tag from the *case* of the name, so `todo_input {}` used to
    // become an empty `<todo_input>` element and the function was never called
    // (issue #528). Every symptom pointed away from the cause — it compiled
    // with no warning, it rendered a real DOM node so the tree looked
    // structural rather than missing, and the node was empty and unstyled so
    // it read as a CSS problem. Now it says so, and names both ways out.
    if !tags::is_known_tag(&name) {
        return unknown_element_error(element).to_compile_error();
    }

    // Generate HTML element
    html::element_to_dom_html(element, ctx)
}

/// The diagnostic for an element name `rsx!` can make no sense of.
///
/// Two audiences, and the message has to serve both without guessing wrong
/// about which one is reading. A snake_case name is a lowercase `#[component]`
/// function — `#[component]` documents lowercase and PascalCase as
/// interchangeable ways to *define* one, so the asymmetry at the call site is
/// not something a reader would think to check — and it gets the two fixes.
/// A near-miss on a real tag is an ordinary typo and gets the suggestion
/// instead. `closest_tag` deliberately declines to suggest anything for a
/// snake_case name, so these cases do not blur into each other: telling
/// someone that `todo_input` might be a misspelt `output` sends them looking
/// for a typo that is not there.
fn unknown_element_error(element: &RsxElement) -> syn::Error {
    let name = element.name.to_string();

    let help = match tags::closest_tag(&name) {
        Some(tag) => format!("help: did you mean `{tag}`?"),
        None => format!(
            "note: `rsx!` reads an element name's case to tell markup from a \
             component, so a lowercase name is only ever an HTML or SVG tag\n\
             help: rename it to PascalCase — `#[component] fn {pascal}(…)` \
             invoked as `{pascal} {{ … }}` — which also gives it props and \
             children\n\
             help: or call it as a plain function in an expression position: \
             `{{ {name}(__scope) }}`",
            pascal = to_pascal_case(&name),
        ),
    };

    syn::Error::new_spanned(
        &element.name,
        format!("`{name}` is not a known HTML or SVG element\n{help}"),
    )
}

/// `todo_input` -> `TodoInput`, for naming the rename in the diagnostic.
fn to_pascal_case(name: &str) -> String {
    name.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Generate DOM construction code for an RSX node.
pub fn node_to_dom(node: &RsxNode, ctx: &mut DomCodegenContext) -> TokenStream2 {
    match node {
        RsxNode::Element(element) => element_to_dom(element, ctx),
        RsxNode::Text(lit) => {
            // Text nodes contain raw text - no HTML escaping needed
            // (HTML escaping is only for raw HTML string generation)
            let text = lit.value();
            quote! {
                __scope.create_text(#text)
            }
        }
        RsxNode::Expr(expr) => {
            // Check if this is a simple literal expression
            if is_literal_expr(expr) {
                let text = crate::helpers::expr_to_string(expr);
                quote! {
                    __scope.create_text(#text)
                }
            } else if let Some(closure) = get_closure_expr(expr) {
                // Reactive closure: create an EMPTY text node and let an effect
                // fill it. `create_effect` runs the effect immediately (Effect::new),
                // so the initial value is set right away — the same single-emission
                // pattern the attribute codegen uses. Emitting the user closure
                // once (not once for the initial value and again in the effect)
                // avoids running its body twice on mount (double-firing side
                // effects) and keeps reactive text consistent with reactive
                // attributes (issue #102).
                let text_var = ctx.next_var("text");
                // The effect is a `move` closure that rebuilds `#closure` on
                // every fire, so it competes twice for what that closure names:
                // once with the body it is built in (the site shadow), and once
                // with itself on the next fire (the per-fire shadow) — issue
                // #223. A borrowing closure is not rebuilt destructively — it
                // reads through the effect's own capture — so it takes the site
                // shadow but no per-fire one.
                let caps = collect_capture_idents(closure);
                let fire_shadows = if is_move_closure(closure) {
                    shadow_clones(caps.iter())
                } else {
                    quote! {}
                };
                let site_shadows = ctx.site_shadows(
                    &quote! { move || { #fire_shadows (#closure)() } },
                    &caps,
                    &no_siblings(),
                );
                quote! {
                    {
                        let #text_var = __scope.create_text("");
                        let __text_clone = #text_var.clone();
                        #site_shadows
                        __scope.create_effect(rinch::core::leftovers::own_kind(move || {
                            #fire_shadows
                            // Formatted without a `String` of its own (#3275).
                            rinch::core::dom::with_formatted(&(#closure)(), |__v| {
                                __text_clone.set_text(__v)
                            });
                        }));
                        #text_var
                    }
                }
            } else {
                // Non-closure expression - evaluate once and convert to NodeHandle via IntoNode
                // This handles both NodeHandle returns (from component functions) and text values
                quote! {
                    rinch::core::IntoNode::into_node(#expr, __scope)
                }
            }
        }
        // Native control flow at top level: wrap in a transparent wrapper (a
        // `<g>` in SVG content, else a `display:contents` div, #3274)
        // since these need a parent to insert into.
        RsxNode::IfBlock(if_block) => {
            let wrapper_var = ctx.next_var("cf_wrapper");
            let inner = control_flow::generate_if_block(if_block, &wrapper_var, ctx);
            quote! {
                {
                    let #wrapper_var = rinch::core::dom::create_contents_wrapper(__scope);
                    #inner
                    #wrapper_var
                }
            }
        }
        RsxNode::ForLoop(for_loop) => {
            let wrapper_var = ctx.next_var("cf_wrapper");
            let inner = control_flow::generate_for_loop(for_loop, &wrapper_var, ctx);
            quote! {
                {
                    let #wrapper_var = rinch::core::dom::create_contents_wrapper(__scope);
                    #inner
                    #wrapper_var
                }
            }
        }
        RsxNode::MatchBlock(match_block) => {
            let wrapper_var = ctx.next_var("cf_wrapper");
            let inner = control_flow::generate_match_block(match_block, &wrapper_var, ctx);
            quote! {
                {
                    let #wrapper_var = rinch::core::dom::create_contents_wrapper(__scope);
                    #inner
                    #wrapper_var
                }
            }
        }
        RsxNode::Statement(stmt) => {
            // Statements at top level just emit the code (unusual but valid)
            quote! { { #stmt __scope.create_element("div") } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::helpers::is_likely_reactive;
    use super::*;
    use syn::{Expr, parse_quote, parse_str};

    /// Generate an element and return the code as a string.
    fn codegen(src: &str) -> String {
        let element: RsxElement = parse_str(src).expect("parses");
        let mut ctx = DomCodegenContext::new();
        element_to_dom(&element, &mut ctx).to_string()
    }

    // ── Unknown element names (issue #528) ───────────────────────────────

    /// The bug: a lowercase `#[component]` function in element position became
    /// an empty element of that name and the function was never called. It
    /// compiled, it rendered a real node, and the node was empty — so every
    /// symptom pointed at CSS. Now it is a compile error.
    #[test]
    fn a_lowercase_component_name_is_a_compile_error() {
        let out = codegen("todo_input {}");
        assert!(
            out.contains("compile_error"),
            "`todo_input {{}}` must not silently become an element: {out}"
        );
        assert!(
            !out.contains("create_element"),
            "and must not generate one either: {out}"
        );
    }

    /// The diagnostic has to name both ways out, because which one is right
    /// depends on what the reader wanted — a real component with props and
    /// children, or a one-off helper called inline.
    #[test]
    fn the_diagnostic_names_both_fixes() {
        let element: RsxElement = parse_str("todo_input {}").expect("parses");
        let msg = unknown_element_error(&element).to_string();
        assert!(
            msg.contains("TodoInput"),
            "must name the PascalCase rename: {msg}"
        );
        assert!(
            msg.contains("todo_input(__scope)"),
            "must name the plain-function call: {msg}"
        );
    }

    /// An ordinary typo gets the suggestion instead — and, importantly, a
    /// snake_case component does *not*, so the two cases never blur.
    #[test]
    fn a_typo_suggests_a_tag_and_a_component_name_does_not() {
        let typo: RsxElement = parse_str("dvi {}").expect("parses");
        let msg = unknown_element_error(&typo).to_string();
        assert!(msg.contains("did you mean `div`"), "{msg}");

        let component: RsxElement = parse_str("todo_input {}").expect("parses");
        let msg = unknown_element_error(&component).to_string();
        assert!(
            !msg.contains("did you mean"),
            "a snake_case component must not be reported as a misspelt tag — \
             it sends the reader after a typo that is not there: {msg}"
        );
    }

    /// The other half: real tags must still generate elements. Without this,
    /// rejecting *everything* would pass the tests above.
    #[test]
    fn known_tags_still_generate_elements() {
        for tag in ["div", "span", "input", "svg", "path", "textarea", "video"] {
            let out = codegen(&format!("{tag} {{}}"));
            assert!(
                out.contains("create_element") && !out.contains("compile_error"),
                "`{tag}` must still be markup: {out}"
            );
        }
    }

    /// And PascalCase components are untouched by the new check.
    #[test]
    fn pascal_case_components_are_unaffected() {
        let out = codegen("Button {}");
        assert!(!out.contains("compile_error"), "{out}");
    }

    #[test]
    fn test_is_likely_reactive_method_call() {
        let expr: Expr = parse_quote!(count.get());
        assert!(is_likely_reactive(&expr));
    }

    #[test]
    fn test_is_likely_reactive_literal() {
        let expr: Expr = parse_quote!(42);
        assert!(!is_likely_reactive(&expr));
    }

    #[test]
    fn test_is_likely_reactive_binary() {
        let expr: Expr = parse_quote!(count.get() + 1);
        assert!(is_likely_reactive(&expr));
    }
}

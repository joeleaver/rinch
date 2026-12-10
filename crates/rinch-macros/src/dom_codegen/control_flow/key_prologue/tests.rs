//! The key prologue of a `for` loop (issue #394).

use super::key_relevant_leading_stmts;
use crate::node::RsxForLoop;
use quote::quote;

/// Render the statements `key_relevant_leading_stmts` would copy into the
/// key closure, as one whitespace-free string.
fn prologue(for_body: proc_macro2::TokenStream, key: proc_macro2::TokenStream) -> String {
    let for_loop: RsxForLoop = syn::parse2(for_body).expect("parse for loop");
    key_relevant_leading_stmts(&for_loop, &key)
        .iter()
        .map(|ts| ts.to_string())
        .collect::<String>()
        .replace(' ', "")
}

/// The documented per-item-state idiom must not be re-executed by the key
/// closure: `Signal::new` there mints a throwaway signal per item per
/// reconcile pass, attributed to the scope enclosing the `for` (issue #141).
#[test]
fn per_item_state_is_not_copied_into_the_key_closure() {
    let copied = prologue(
        quote! {
            for todo in todos.get() {
                let editing = Signal::new(false);
                div { key: todo.id, "x" }
            }
        },
        quote! { todo.id },
    );
    assert_eq!(
        copied, "",
        "the key reads only `todo`, so nothing needs re-running"
    );
}

/// The reason the prologue is copied at all still works: a key that reads a
/// let-bound value keeps the binding that produced it.
#[test]
fn a_binding_the_key_reads_is_kept() {
    let copied = prologue(
        quote! {
            for todo in todos.get() {
                let composite = format!("{}-{}", todo.id, todo.rev);
                div { key: composite, "x" }
            }
        },
        quote! { composite },
    );
    assert!(
        copied.contains("letcomposite"),
        "the key depends on `composite`, so its binding must survive: {copied}"
    );
}

/// A key built with a macro keeps its dependencies.
///
/// This is why the analysis is token-level: `syn` models a macro body as an
/// opaque `TokenStream`, so an expression walk sees *no* identifiers in
/// `format!("{}", part)` at all and would drop `part` — turning the filter
/// from an optimisation into a compile error in user code.
#[test]
fn a_key_built_by_a_macro_keeps_its_dependencies() {
    let positional = prologue(
        quote! {
            for todo in todos.get() {
                let part = todo.id.to_string();
                let editing = Signal::new(false);
                div { key: format!("{}-x", part), "x" }
            }
        },
        quote! { format!("{}-x", part) },
    );
    assert!(positional.contains("letpart"), "{positional}");
    assert!(!positional.contains("letediting"), "{positional}");

    // The same, with an inline format arg — the identifier lives inside a
    // string literal and is not a token anywhere.
    let inline = prologue(
        quote! {
            for todo in todos.get() {
                let part = todo.id.to_string();
                let editing = Signal::new(false);
                div { key: format!("{part}-x"), "x" }
            }
        },
        quote! { format!("{part}-x") },
    );
    assert!(inline.contains("letpart"), "{inline}");
    assert!(!inline.contains("letediting"), "{inline}");
}

/// Dependencies are traced backwards through a chain, and unrelated
/// bindings interleaved with it are still dropped.
#[test]
fn a_dependency_chain_is_kept_and_unrelated_bindings_are_not() {
    let copied = prologue(
        quote! {
            for todo in todos.get() {
                let prefix = todo.group.clone();
                let editing = Signal::new(false);
                let composite = format!("{prefix}-{}", todo.id);
                div { key: composite, "x" }
            }
        },
        quote! { composite },
    );
    assert!(copied.contains("letcomposite"), "{copied}");
    assert!(
        copied.contains("letprefix"),
        "`composite` reads `prefix`, so the chain must survive: {copied}"
    );
    assert!(
        !copied.contains("letediting"),
        "`editing` is not on the chain and must be dropped: {copied}"
    );
}

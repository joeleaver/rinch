//! The key prologue of a `for` loop: which of the body's leading `let`s the
//! `key:` expression reads, so only those are copied into the key closure
//! (issue #394).

use std::collections::HashSet;

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

use crate::dom_codegen::captures::collect_pat_idents;
use crate::node::{RsxForLoop, RsxNode};

/// The leading `let` statements of a `for` body that the key expression
/// actually depends on, in source order.
///
/// The key closure runs once per item on **every** reconcile pass, and is a
/// separate closure from the view. Copying the whole leading-`let` prologue into
/// it therefore re-executes each statement per item per pass — and the
/// documented per-item-state idiom puts a `Signal::new(..)` in exactly that
/// prologue:
///
/// ```ignore
/// for todo in todos.get() {
///     let editing = Signal::new(false);   // per-item state, for the *view*
///     div { key: todo.id, /* ... */ }     // the key needs `todo`, not `editing`
/// }
/// ```
///
/// Unfiltered, that mints a throwaway signal per item per reconcile, attributed
/// to the scope *enclosing* the `for` (the reconcile effect re-enters its
/// creation-time owner), so they accumulate until the whole component dies —
/// an invisible leak before #141, and an unbounded `Owned::signals` for the
/// dispose fixpoint to walk after it. Keeping only what the key reads removes
/// the allocation rather than re-homing it.
///
/// Traced backwards so a chain survives intact: if the key needs `b` and `b`'s
/// initialiser reads `a`, both are kept. Non-`let` statements are kept
/// unconditionally — they bind nothing to trace and may carry side effects the
/// key relies on.
#[cfg(test)]
fn key_relevant_leading_stmts(for_loop: &RsxForLoop, key_fn: &TokenStream2) -> Vec<TokenStream2> {
    key_relevant_leading_stmt_refs(for_loop, key_fn)
        .into_iter()
        .map(|stmt| quote! { #stmt })
        .collect()
}

/// The statements `key_relevant_leading_stmts` keeps, unrendered, so the
/// caller can follow each kept `let` with its acknowledgements (issue #394).
pub(super) fn key_relevant_leading_stmt_refs<'a>(
    for_loop: &'a RsxForLoop,
    key_fn: &TokenStream2,
) -> Vec<&'a syn::Stmt> {
    let leading: Vec<&syn::Stmt> = for_loop
        .children
        .iter()
        .take_while(|c| matches!(c, RsxNode::Statement(_)))
        .filter_map(|c| match c {
            RsxNode::Statement(stmt) => Some(stmt),
            _ => None,
        })
        .collect();

    let mut needed = token_idents(key_fn);

    let mut keep = vec![false; leading.len()];
    for (i, stmt) in leading.iter().enumerate().rev() {
        let syn::Stmt::Local(local) = stmt else {
            keep[i] = true;
            continue;
        };
        let mut bound = HashSet::new();
        collect_pat_idents(&local.pat, &mut bound);
        if bound.iter().any(|name| needed.contains(name)) {
            keep[i] = true;
            if let Some(init) = &local.init {
                let expr = &init.expr;
                needed.extend(token_idents(&quote! { #expr }));
                // `let x = a else { ... }` — the divergent block can reference
                // bindings too.
                if let Some((_, diverge)) = &init.diverge {
                    needed.extend(token_idents(&quote! { #diverge }));
                }
            }
        }
    }

    leading
        .into_iter()
        .zip(keep)
        .filter(|&(_, keep)| keep)
        .map(|(stmt, _)| stmt)
        .collect()
}

/// The identifiers `tokens` may *read*: [`token_idents`], minus the names a
/// `let` pattern binds, the `let _ = &name;` acknowledgements codegen emits, and
/// field and method names (`row.id`).
///
/// Used to decide which of a `for` loop's bindings one closure should
/// acknowledge on its sibling's behalf (issue #394). Every generated body
/// contains its own leading `let`s, so a plain token scan would find every
/// let-bound name "read" by the very statement that binds it — and a
/// codegen-emitted acknowledgement would feed back as a read of its own.
/// Still an over-approximation otherwise (path segments, struct-literal field
/// names, scaffolding, closure parameters), which can only make a closure stay
/// silent about a name its sibling still reports.
pub(super) fn read_idents(tokens: &TokenStream2) -> HashSet<String> {
    use proc_macro2::TokenTree;

    fn is_punct(tree: Option<&TokenTree>, ch: char) -> bool {
        matches!(tree, Some(TokenTree::Punct(p)) if p.as_char() == ch)
    }

    let mut out = HashSet::new();
    let mut stack: Vec<TokenStream2> = vec![tokens.clone()];
    while let Some(stream) = stack.pop() {
        let trees: Vec<TokenTree> = stream.into_iter().collect();
        let mut i = 0;
        while i < trees.len() {
            match &trees[i] {
                TokenTree::Ident(id) if id == "let" => {
                    // `let _ = &name;` — an acknowledgement, not a read.
                    if matches!(trees.get(i + 1), Some(TokenTree::Ident(u)) if u == "_")
                        && is_punct(trees.get(i + 2), '=')
                        && is_punct(trees.get(i + 3), '&')
                        && matches!(trees.get(i + 4), Some(TokenTree::Ident(_)))
                        && is_punct(trees.get(i + 5), ';')
                    {
                        i += 6;
                        continue;
                    }
                    // Skip the pattern (and any type ascription) up to `=`/`;`.
                    i += 1;
                    while i < trees.len()
                        && !is_punct(trees.get(i), '=')
                        && !is_punct(trees.get(i), ';')
                    {
                        i += 1;
                    }
                }
                TokenTree::Ident(id) => {
                    // `row.id` / `row.len()` name a field or a method, never a
                    // local — unless the dot is the second of `..` (`0..n`).
                    let field = i >= 1
                        && is_punct(trees.get(i - 1), '.')
                        && !(i >= 2 && is_punct(trees.get(i - 2), '.'));
                    if !field {
                        out.insert(id.to_string());
                    }
                    i += 1;
                }
                TokenTree::Group(g) => {
                    stack.push(g.stream());
                    i += 1;
                }
                TokenTree::Literal(lit) => {
                    collect_inline_format_args(&lit.to_string(), &mut out);
                    i += 1;
                }
                TokenTree::Punct(_) => i += 1,
            }
        }
    }
    out
}

/// Every identifier that *might* be referenced by `tokens`.
///
/// Deliberately a token-level over-approximation rather than the scope-aware
/// [`collect_capture_idents`](crate::dom_codegen::captures::collect_capture_idents): this drives a decision about what to **discard**,
/// so the only acceptable error is keeping too much. Two things a `syn::Expr`
/// walk misses outright, both of which would silently drop a binding the key
/// needs and turn it into a compile error in user code:
///
/// - **Macro arguments.** `syn` models a macro invocation's body as an opaque
///   `TokenStream`, so `key: format!("{}-{}", a, b)` yields no identifiers at all.
/// - **Inline format args.** In `format!("{prefix}-{}", id)`, `prefix` lives
///   inside a string *literal* and is not a token anywhere.
///
/// Field names and method names are collected too. Harmless: at worst a `let`
/// whose binding happens to share a name with a field is kept unnecessarily.
fn token_idents(tokens: &TokenStream2) -> HashSet<String> {
    use proc_macro2::TokenTree;

    let mut out = HashSet::new();
    let mut stack: Vec<TokenStream2> = vec![tokens.clone()];
    while let Some(stream) = stack.pop() {
        for tree in stream {
            match tree {
                TokenTree::Ident(id) => {
                    out.insert(id.to_string());
                }
                TokenTree::Group(g) => stack.push(g.stream()),
                TokenTree::Literal(lit) => collect_inline_format_args(&lit.to_string(), &mut out),
                TokenTree::Punct(_) => {}
            }
        }
    }
    out
}

/// Pull identifiers out of a string literal's `{...}` placeholders, so an inline
/// format arg such as the `prefix` in `format!("{prefix}-{}", id)` is seen.
///
/// Takes the leading identifier of each placeholder, stopping at `:` (the format
/// spec) — `{width$}`/`{0}`/`{}` contribute nothing. `{{` is an escaped brace and
/// is skipped. Over-collecting from an unrelated string literal is harmless.
fn collect_inline_format_args(literal: &str, out: &mut HashSet<String>) {
    let bytes: Vec<char> = literal.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != '{' {
            i += 1;
            continue;
        }
        if bytes.get(i + 1) == Some(&'{') {
            i += 2; // escaped `{{`
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < bytes.len() && (bytes[end].is_alphanumeric() || bytes[end] == '_') {
            end += 1;
        }
        if end > start && !bytes[start].is_ascii_digit() {
            out.insert(bytes[start..end].iter().collect());
        }
        i = end.max(start + 1);
    }
}

#[cfg(test)]
mod tests;

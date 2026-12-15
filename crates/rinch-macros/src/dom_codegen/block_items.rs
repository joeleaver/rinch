//! What the items of a block declare, for the walks that tell a captured
//! variable from a path (issue #3585).
//!
//! An item written inside a block (`static counter: AtomicU32 = …;`, `const
//! limit: usize = 3;`, `fn helper() {}`, `use crate::state::counter;`) names
//! something that is not a variable: a `move` closure does not capture it, and
//! a `let counter = Clone::clone(&counter);` shadow of a static is E0530 ("let
//! bindings cannot shadow statics") whatever its type. Such a name is in scope
//! in the **whole** block, before its declaration too, and it hides a variable
//! of the same name from outside the block.
//!
//! A `macro_rules!` written in a block is different: it is in scope only from
//! its definition on, so the walks record it as they reach it
//! ([`macro_rules_name`]).

use std::collections::HashSet;

/// The names `block`'s own items put in the value namespace: statics,
/// constants, functions, unit and tuple structs, and whatever a `use` imports
/// by name. None of them is a variable.
pub(crate) fn value_item_names(block: &syn::Block) -> HashSet<String> {
    let mut names = HashSet::new();
    for stmt in &block.stmts {
        let syn::Stmt::Item(item) = stmt else {
            continue;
        };
        match item {
            syn::Item::Static(item) => {
                names.insert(item.ident.to_string());
            }
            syn::Item::Const(item) => {
                names.insert(item.ident.to_string());
            }
            syn::Item::Fn(item) => {
                names.insert(item.sig.ident.to_string());
            }
            syn::Item::Struct(item) if !matches!(item.fields, syn::Fields::Named(_)) => {
                names.insert(item.ident.to_string());
            }
            syn::Item::Use(item) => use_tree_names(&item.tree, &mut names),
            _ => {}
        }
    }
    names
}

/// The names a `use` tree brings into scope (`a::b`, `a::b as c`, `a::{b,
/// c}`); a glob brings in nothing the walk could name.
fn use_tree_names(tree: &syn::UseTree, out: &mut HashSet<String>) {
    match tree {
        syn::UseTree::Path(path) => use_tree_names(&path.tree, out),
        syn::UseTree::Name(name) if name.ident != "self" => {
            out.insert(name.ident.to_string());
        }
        syn::UseTree::Rename(rename) => {
            out.insert(rename.rename.to_string());
        }
        syn::UseTree::Group(group) => {
            for tree in &group.items {
                use_tree_names(tree, out);
            }
        }
        syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
    }
}

/// The name of the macro `stmt` defines, if it is a `macro_rules!`.
pub(crate) fn macro_rules_name(stmt: &syn::Stmt) -> Option<String> {
    let syn::Stmt::Item(syn::Item::Macro(item)) = stmt else {
        return None;
    };
    if !item.mac.path.is_ident("macro_rules") {
        return None;
    }
    item.ident.as_ref().map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use super::{macro_rules_name, value_item_names};

    fn block(src: &str) -> syn::Block {
        syn::parse_str(src).expect("parse block")
    }

    #[test]
    fn value_items_are_named() {
        let names = value_item_names(&block(
            "{ static counter: u32 = 0; const limit: u32 = 1; fn helper() {} \
               struct unit; struct pair(u8); struct named { a: u8 } \
               use crate::{a::b, c as d, e::*, f::{self}}; let local = 1; }",
        ));
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort();
        assert_eq!(
            names,
            ["b", "counter", "d", "helper", "limit", "pair", "unit"]
        );
    }

    #[test]
    fn only_macro_rules_defines_a_macro() {
        let b = block("{ macro_rules! format { () => {} } my_macro! { x } format!(\"\"); }");
        let defined: Vec<_> = b.stmts.iter().filter_map(macro_rules_name).collect();
        assert_eq!(defined, ["format"]);
    }
}

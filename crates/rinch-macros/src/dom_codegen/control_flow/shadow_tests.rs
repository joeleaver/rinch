//! Shadow clones of the names an `if`/`for`/`match` site shares (issue #223).

use super::{generate_for_loop, generate_if_block, generate_match_block};
use crate::dom_codegen::DomCodegenContext;
use crate::node::{RsxForLoop, RsxIfBlock, RsxMatchBlock};
use quote::quote;

fn parent() -> syn::Ident {
    syn::Ident::new("__parent", proc_macro2::Span::call_site())
}

/// The generated code for one `rsx!` construct, whitespace-free so the
/// shadow bindings can be matched as substrings.
fn if_code(src: proc_macro2::TokenStream) -> String {
    let block: RsxIfBlock = syn::parse2(src).expect("parse if");
    generate_if_block(&block, &parent(), &mut DomCodegenContext::new())
        .to_string()
        .replace(' ', "")
}

fn for_code(src: proc_macro2::TokenStream) -> String {
    let block: RsxForLoop = syn::parse2(src).expect("parse for");
    generate_for_loop(&block, &parent(), &mut DomCodegenContext::new())
        .to_string()
        .replace(' ', "")
}

fn match_code(src: proc_macro2::TokenStream) -> String {
    let block: RsxMatchBlock = syn::parse2(src).expect("parse match");
    generate_match_block(&block, &parent(), &mut DomCodegenContext::new())
        .to_string()
        .replace(' ', "")
}

/// `let mut #name = Clone::clone(&#name);` as it appears in the output.
fn shadow(name: &str) -> String {
    format!("letmut{name}=::std::clone::Clone::clone(&{name});")
}

/// The headline case: a value both branches name is cloned once per branch,
/// so each closure owns a copy and the enclosing scope keeps the original.
#[test]
fn a_value_two_branches_share_is_cloned_at_each_site() {
    let code = if_code(quote! {
        if shown.get() {
            p { {label.clone()} }
        } else {
            span { {label.clone()} }
        }
    });
    assert_eq!(
        code.matches(&shadow("label")).count(),
        2,
        "one shadow per branch: {code}"
    );
}

/// The condition is a third closure, constructed with the branches.
#[test]
fn a_value_the_condition_shares_with_a_branch_is_cloned() {
    let code = if_code(quote! {
        if label.is_empty() {
            p { {label.clone()} }
        }
    });
    assert_eq!(
        code.matches(&shadow("label")).count(),
        2,
        "condition and branch each get one: {code}"
    );
}

/// The over-cloning guard, stated in the codegen rather than in rustc: a
/// value only one site names is moved, not cloned — including a `Signal`,
/// which is `Copy` precisely so users never have to clone it.
#[test]
fn a_value_only_one_site_names_is_not_cloned() {
    let code = if_code(quote! {
        if shown.get() {
            p { {only_then.clone()} }
        } else {
            span { {only_else.clone()} }
        }
    });
    assert!(!code.contains(&shadow("only_then")), "{code}");
    assert!(!code.contains(&shadow("only_else")), "{code}");
    assert!(!code.contains(&shadow("shown")), "{code}");
}

/// Two signals in two branches are two distinct names, so nothing is
/// contested and nothing is cloned — `Signal` and `Memo` are `Copy`
/// precisely so users never write `.clone()` on them.
#[test]
fn distinct_signals_in_sibling_branches_are_not_cloned() {
    let code = if_code(quote! {
        if toggled.get() {
            p { {left.get().to_string()} }
        } else {
            p { {right.get().to_string()} }
        }
    });
    assert!(!code.contains(&shadow("left")), "{code}");
    assert!(!code.contains(&shadow("right")), "{code}");
    assert!(!code.contains(&shadow("toggled")), "{code}");
}

/// A reactive binding *inside* a branch is a different matter: the effect
/// is a `'static move` closure rebuilt on every render of that branch, so
/// it does take a shadow — one, from the branch's own copy. On a `Copy`
/// `Signal` that clone is a copy; on a `String` it is the difference
/// between compiling and not.
#[test]
fn an_effect_inside_a_branch_shadows_what_it_captures() {
    let code = if_code(quote! {
        if toggled.get() {
            p { {|| left.get().to_string()} }
        }
    });
    assert_eq!(code.matches(&shadow("left")).count(), 1, "{code}");
    assert!(!code.contains(&shadow("toggled")), "{code}");
}

/// A `match` scrutinee is re-emitted by the discriminant and by every arm.
#[test]
fn a_match_scrutinee_is_cloned_for_the_discriminant_and_each_arm() {
    let code = match_code(quote! {
        match label.as_str() {
            "a" => p { "first" },
            _ => span { "rest" },
        }
    });
    assert_eq!(
        code.matches(&shadow("label")).count(),
        3,
        "discriminant + two arms: {code}"
    );
}

/// An arm's own pattern binding is not a capture and is never cloned.
#[test]
fn a_match_arm_binding_is_not_cloned() {
    let code = match_code(quote! {
        match slot.clone() {
            Some(name) => p { {name} },
            None => span { "none" },
        }
    });
    assert!(!code.contains(&shadow("name")), "{code}");
}

/// The iterator expression keeps its unconditional shadow (issue #26), and
/// a value the per-item view shares with it gets one of its own.
#[test]
fn a_for_clones_its_iterator_source_and_anything_the_view_shares() {
    let code = for_code(quote! {
        for name in names.clone() {
            p { key: name.clone(), {names.len().to_string()} }
        }
    });
    assert_eq!(
        code.matches(&shadow("names")).count(),
        2,
        "collection closure + view closure: {code}"
    );
}

/// A `match` nested inside a `match` arm: the outer arms must see the value
/// the inner arms capture, or the outer arm that mentions it moves it and
/// the inner one is left with nothing (a plain E0382 from inside `rsx!`).
///
/// They only see it because the branch list is built without `vec![…]`: a
/// macro body is an opaque token stream to `syn`, so every closure inside
/// one is invisible to the enclosing capture scan.
#[test]
fn a_match_nested_in_a_match_arm_is_visible_to_the_outer_capture_scan() {
    let code = match_code(quote! {
        match outer.get() {
            0 => span { {label.clone()} },
            _ => div {
                match inner.get() {
                    0 => span { {label.clone()} },
                    _ => span { {label.clone()} "!" },
                }
            },
        }
    });
    assert_eq!(
        code.matches(&shadow("label")).count(),
        4,
        "two outer arms and two inner arms each need their own: {code}"
    );
}

/// The loop pattern binds the item; shadow-cloning it would name a binding
/// the enclosing scope does not have.
#[test]
fn a_for_never_clones_its_own_item() {
    let code = for_code(quote! {
        for item in items.get() {
            p { key: item.id, {item.name.clone()} }
        }
    });
    assert!(!code.contains(&shadow("item")), "{code}");
}

// ---- issue #2105: which branches follow their bound value ----

#[test]
fn an_if_let_that_binds_emits_the_rebinding_show() {
    let code = if_code(quote! {
        if let Some(name) = user.get() { p { {name} } }
    });
    assert!(code.contains("rinch::core::show_dom_rebinding("), "{code}");
}

#[test]
fn an_if_let_that_binds_nothing_and_a_plain_if_emit_the_plain_show() {
    for code in [
        if_code(quote! { if let Some(_) = user.get() { p { "x" } } }),
        if_code(quote! { if let None = user.get() { p { "x" } } }),
        if_code(quote! { if user.get().is_some() { p { "x" } } }),
    ] {
        assert!(code.contains("rinch::core::show_dom("), "{code}");
        assert!(!code.contains("show_dom_rebinding"), "{code}");
    }
}

#[test]
fn an_else_if_let_that_binds_gets_its_own_rebinding_show() {
    let code = if_code(quote! {
        if flag.get() { p { "a" } } else if let Some(v) = other.get() { p { {v} } }
    });
    assert!(code.contains("rinch::core::show_dom("), "outer: {code}");
    assert!(
        code.contains("rinch::core::show_dom_rebinding("),
        "inner: {code}"
    );
}

#[test]
fn a_match_marks_the_arms_that_bind() {
    let code = match_code(quote! {
        match sel.get() {
            Some(n) if n > 3 => p { {n.to_string()} },
            Some(_) => p { "small" },
            None => p { "none" },
        }
    });
    assert!(code.contains("rinch::core::match_dom_rebinding("), "{code}");
    assert!(
        code.contains("::std::vec::Vec::from([true,false,false])"),
        "{code}"
    );
}

#[test]
fn a_match_whose_arms_bind_nothing_emits_the_plain_match() {
    let code = match_code(quote! {
        match tab.get() {
            0 => p { "home" },
            Tab::About => p { "about" },
            _ => p { "other" },
        }
    });
    assert!(code.contains("rinch::core::match_dom("), "{code}");
    assert!(!code.contains("match_dom_rebinding"), "{code}");
}

// ---- issue #2105: the `#[once]` opt-out ----

#[test]
fn once_on_an_if_let_emits_the_plain_show_for_the_whole_chain() {
    let code = if_code(quote! {
        #[once]
        if let Some(a) = x.get() { p { {a} } } else if let Some(b) = y.get() { p { {b} } }
    });
    assert!(code.contains("rinch::core::show_dom("), "{code}");
    assert!(!code.contains("show_dom_rebinding"), "{code}");
}

#[test]
fn once_on_a_match_or_on_an_arm_clears_its_flag() {
    let whole = match_code(quote! {
        #[once]
        match sel.get() {
            Some(n) => p { {n.to_string()} },
            None => p { "none" },
        }
    });
    assert!(whole.contains("rinch::core::match_dom("), "{whole}");
    assert!(!whole.contains("match_dom_rebinding"), "{whole}");

    let one_arm = match_code(quote! {
        match sel.get() {
            #[once]
            Ok(n) => p { {n.to_string()} },
            Err(e) => p { {e} },
        }
    });
    assert!(
        one_arm.contains("::std::vec::Vec::from([false,true])"),
        "{one_arm}"
    );
}

#[test]
fn once_is_seen_through_a_transparent_brace() {
    let node: crate::node::RsxNode = syn::parse2(quote! {
        { #[once] match sel.get() { Some(n) => p { {n.to_string()} }, None => p { "-" } } }
    })
    .expect("parse");
    match node {
        crate::node::RsxNode::MatchBlock(m) => assert!(m.once),
        _ => panic!("a braced `#[once] match` is still a reactive match"),
    }
}

#[test]
fn an_attribute_other_than_once_is_an_error() {
    let err = syn::parse2::<crate::node::RsxNode>(quote! {
        #[cached] if let Some(n) = sel.get() { p { "x" } }
    })
    .err()
    .expect("unknown attribute");
    assert!(err.to_string().contains("`#[once]`"), "{err}");

    let err = syn::parse2::<crate::node::RsxNode>(quote! {
        #[once] div { "x" }
    })
    .err()
    .expect("`#[once]` on an element");
    assert!(err.to_string().contains("`if`, a `match`"), "{err}");
}

// ============================================================
// Issue #3127: sites of one `for` view naming the item
// ============================================================

/// `let __rinch_itemV_N = { …search… };` for `place`, at the top of a view.
fn copy_search(var: &str, place: &str) -> String {
    format!(
        "let{var}={{#[allow(unused_imports)]userinch::core::for_item_place::{{PickCopyas_,PickOtheras_}};let__s=rinch::core::for_item_place::start(&{place}"
    )
}

/// The first of two sites of one view naming the same item field reads it
/// from a copy the view makes at its top; the last site still reads the item.
#[test]
fn of_two_view_sites_naming_one_item_field_the_first_reads_a_copy() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button {
                aria-label: format!("Remove {}", chip.name),
                onclick: move || announce.set(chip.name.clone()),
                "x"
            }
        }
    });
    assert!(!code.contains(&shadow("chip")), "{code}");
    assert!(
        code.contains(&copy_search("__rinch_item1_0", "chip,|__p|&__p.name)")),
        "{code}"
    );
    // Every proper prefix is tried, shortest first: here only the item itself.
    assert!(
        code.contains("prefix(__s,|__p|__p,|__v|&__v.name)).pick();rinch::core::for_item_place::Finish::finish(__s)}"),
        "{code}"
    );
    // The search comes first in the view body, before any site.
    let view = code.find("let__scope=__child_scope;").expect("view body");
    assert!(
        code[view..].starts_with("let__scope=__child_scope;let__rinch_item1_0="),
        "{code}"
    );
    assert!(code.contains(&shadow("__rinch_item1_0")), "{code}");
    assert!(
        code.contains("format!(\"Remove{}\",(*__rinch_item1_0))"),
        "{code}"
    );
    assert!(code.contains("announce.set(chip.name.clone())"), "{code}");
}

/// A deeper place is searched through each proper prefix, shortest first.
#[test]
fn a_nested_place_tries_each_prefix_shortest_first() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button {
                data-n: chip.inner.hits.get().to_string(),
                onclick: move || chip.inner.hits.set(1),
                "x"
            }
        }
    });
    assert!(
        code.contains("start(&chip,|__p|&__p.inner.hits);let__s=(&&rinch::core::for_item_place::leaf(__s)).pick();let__s=(&&rinch::core::for_item_place::prefix(__s,|__p|__p,|__v|&__v.inner.hits)).pick();let__s=(&&rinch::core::for_item_place::prefix(__s,|__p|&__p.inner,|__v|&__v.hits)).pick();"),
        "{code}"
    );
    assert!(code.contains("(*__rinch_item1_0).get()"), "{code}");
}

/// A site naming the item whole reads the whole item from a copy when a later
/// site names a field of it, by shadowing the binding's name (a format string
/// may name it inline).
#[test]
fn a_whole_item_site_before_a_field_site_shadows_the_binding_with_its_copy() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button {
                title: format!("{chip:?}"),
                onclick: move || pick(chip.id),
                "x"
            }
        }
    });
    assert!(
        code.contains(&copy_search("__rinch_item1_0", "chip,|__p|__p)")),
        "{code}"
    );
    assert!(
        code.contains("letmutchip=rinch::core::for_item_place::Value::value(::std::clone::Clone::clone(&__rinch_item1_0),);"),
        "{code}"
    );
    assert!(code.contains("pick(chip.id)"), "{code}");
}

/// A field site before a whole-item site reads the field from a copy; the
/// whole-item site, the last, still moves the item.
#[test]
fn a_whole_item_site_after_a_field_site_copies_only_the_field() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button {
                title: chip.name.clone(),
                onclick: move || pick(chip),
                "x"
            }
        }
    });
    assert!(
        code.contains(&copy_search("__rinch_item1_0", "chip,|__p|&__p.name)")),
        "{code}"
    );
    assert!(code.contains("pick(chip)"), "{code}");
}

/// No copy is searched for when no two sites name overlapping places.
#[test]
fn a_view_with_no_overlap_makes_no_copy() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button { title: chip.name.clone(), onclick: move || pick(chip.id), "x" }
        }
    });
    assert!(!code.contains("for_item_place"), "{code}");
}

/// A partial move in the view body comes after the searches, so it does not
/// stop them, and the place it moved is not searched.
#[test]
fn a_partial_move_in_the_view_body_follows_the_searches() {
    let code = for_code(quote! {
        for chip in chips.get() {
            let name = chip.name;
            button {
                data-id: chip.id.to_string(),
                title: name.clone(),
                onclick: move || picked.set(chip.id),
                "x"
            }
        }
    });
    let search = code.find("let__rinch_item1_0=").expect("a search");
    let moved = code.find("letname=chip.name;").expect("the partial move");
    assert!(search < moved, "{code}");
    assert!(!code.contains("|__p|&__p.name"), "{code}");
}

/// A `mut` binding is left as it was: a copy at the top of the view could
/// miss a write before the site.
#[test]
fn a_mut_item_binding_is_not_copied() {
    let code = for_code(quote! {
        for mut chip in chips.get() {
            button { title: chip.name.clone(), onclick: move || pick(chip.name), "x" }
        }
    });
    assert!(!code.contains("for_item_place"), "{code}");
}

/// Disjoint fields compile today, each moved by its own site: no clone.
#[test]
fn view_sites_naming_disjoint_item_fields_clone_nothing() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button {
                aria-label: format!("Remove {}", chip.name),
                onclick: move || remove(chip.id),
                "x"
            }
        }
    });
    assert!(!code.contains(&shadow("chip")), "{code}");
}

/// A field one site names is still moved there.
#[test]
fn an_item_field_one_site_names_is_moved_not_cloned() {
    let code = for_code(quote! {
        for chip in chips.get() {
            button { onclick: move || announce.set(chip.name.clone()), {chip.name.clone()} }
        }
    });
    assert!(!code.contains(&shadow("chip")), "{code}");
}

/// A binding a struct pattern takes out of the item is not provably `Clone`.
#[test]
fn a_struct_pattern_binding_is_never_cloned_for_two_sites() {
    let code = for_code(quote! {
        for Wrap { inner } in rows.get() {
            button {
                data-id: inner.id.to_string(),
                onclick: move || picked.set(inner.id),
                "x"
            }
        }
    });
    assert!(!code.contains(&shadow("inner")), "{code}");
}

/// In an `if` inside the view, a place of the item a site names, even only
/// inside a format macro, is read from a copy the view makes; the branch takes
/// its own copy of it, and the site its own again.
#[test]
fn an_enclosing_item_named_inside_a_macro_is_read_from_a_copy_in_a_branch() {
    let code = for_code(quote! {
        for chip in chips.get() {
            div {
                if show.get() {
                    button { onclick: move || announce.set(format!("{}", chip.name)), "x" }
                }
            }
        }
    });
    assert!(
        code.contains(&copy_search("__rinch_item0_0", "chip,|__p|&__p.name)")),
        "{code}"
    );
    assert!(
        code.matches(&shadow("__rinch_item0_0")).count() >= 2,
        "{code}"
    );
    assert!(
        code.contains("format!(\"{}\",(*__rinch_item0_0))"),
        "{code}"
    );
}

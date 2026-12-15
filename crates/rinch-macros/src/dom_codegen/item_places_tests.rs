//! The place walk of `item_places` (issue #3127).

use super::{Place, item_places};
use quote::quote;
use std::collections::HashSet;

fn items(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn place(root: &str, path: &[&str]) -> Place {
    Place {
        root: root.into(),
        path: path.iter().map(|p| p.to_string()).collect(),
    }
}

#[test]
fn fields_methods_and_whole_uses_are_places() {
    let site = quote! { move || f(chip.name.len(), chip.label(), chip.0, other.x) };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [
            place("chip", &["name"]),
            place("chip", &[]),
            place("chip", &["0"])
        ]
    );
}

#[test]
fn a_format_macro_is_read_including_inline_arguments() {
    let site = quote! { move || announce.set(format!("{} {chip:?} {{chip}}", chip.name)) };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [place("chip", &[]), place("chip", &["name"])]
    );
}

/// `write!`'s first argument is the writer, not a format string.
#[test]
fn only_the_format_string_is_scanned_for_inline_arguments() {
    let site = quote! { move || write!(out, "{}", "{chip}") };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
}

/// Any other macro whose body parses as expressions is walked like code.
#[test]
fn an_expression_macro_body_is_walked() {
    let site = quote! { move || { custom!(chip.a); vec![chip.b] } };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [place("chip", &["a"]), place("chip", &["b"])]
    );
}

/// A body that is not expressions names the whole binding wherever its name
/// is a bare token: never after `.` or `::`.
#[test]
fn an_unparsable_macro_body_names_the_whole_binding() {
    let site = quote! { move || custom!(chip => other.chip; m::chip) };
    assert_eq!(item_places(&site, &items(&["chip"])), [place("chip", &[])]);
}

#[test]
fn a_parenthesized_base_is_seen_through() {
    let site = quote! { move || (chip).name.len() };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [place("chip", &["name"])]
    );
}

#[test]
fn a_name_the_site_binds_is_not_the_item() {
    let site = quote! {
        move |chip| { let name = 1; v.iter().map(|name| name + chip.id).sum::<u64>() + name }
    };
    assert!(item_places(&site, &items(&["chip", "name"])).is_empty());
}

#[test]
fn an_if_let_binding_hides_the_item_in_its_branch_only() {
    let site = quote! {
        move || if let Some(chip) = other { chip.a } else { chip.b }
    };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [place("chip", &["b"])]
    );
}

/// A shadow clone in the site's prologue borrows the whole binding.
#[test]
fn a_shadow_clone_takes_the_whole_binding() {
    let site = quote! { { let chip = ::std::clone::Clone::clone(&chip); move || chip.id } };
    assert_eq!(item_places(&site, &items(&["chip"])), [place("chip", &[])]);
}

#[test]
fn overlap_is_a_shared_prefix() {
    let name = place("chip", &["name"]);
    assert!(name.overlaps(&place("chip", &["name", "len"])));
    assert!(name.overlaps(&place("chip", &[])));
    assert!(!name.overlaps(&place("chip", &["id"])));
    assert!(!name.overlaps(&place("other", &["name"])));
}

/// A block's item of the item's name hides the item in the whole block,
/// before its declaration too (issue #3585).
#[test]
fn a_block_item_hides_the_item() {
    let site = quote! { move || { let n = chip.len(); const chip: &str = "x"; n } };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
    let site = quote! { move || { use crate::rows::chip; chip.id } };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
    let site = quote! { move || (chip.id, { static chip: u8 = 0; chip }) };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [place("chip", &["id"])]
    );
}

//! The place walk, the copied places and the rewrite of `item_places` (issue #3127).

use super::{Place, copied_places, item_places, outermost, rewrite_places};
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
fn a_macro_body_is_read_including_inline_format_arguments() {
    let site = quote! { move || announce.set(format!("{} {chip:?} {{chip}}", chip.name)) };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [place("chip", &[]), place("chip", &["name"])]
    );
}

#[test]
fn an_unparsable_macro_names_nothing() {
    let site = quote! { move || format!(chip => name; chip) };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
}

/// A macro that is not one of std's formatting macros is not read: it may print
/// its arguments' source (`stringify!`, `assert!`'s message), or not take
/// expressions at all, so a rewrite there could change what it does.
#[test]
fn only_formatting_macros_are_read() {
    let site = quote! {
        move || { custom!(chip.a); stringify!(chip.b); assert!(chip.c); dbg!(chip.d); }
    };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
    let site = quote! { move || { vec![chip.a]; writeln!(out, "{chip}", chip.b) } };
    assert_eq!(
        item_places(&site, &items(&["chip"])),
        [
            place("chip", &["a"]),
            place("chip", &[]),
            place("chip", &["b"])
        ]
    );
}

/// `write!`'s first argument is the writer, not a format string.
#[test]
fn only_the_format_string_is_scanned_for_inline_arguments() {
    let site = quote! { move || write!(out, "{}", "{chip}") };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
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

#[test]
fn a_site_reads_a_copy_only_of_what_a_later_site_also_names() {
    let name = vec![place("chip", &["name"])];
    let id = vec![place("chip", &["id"])];
    let whole = vec![place("chip", &[])];
    let none: Vec<Vec<Place>> = vec![Vec::new(), Vec::new()];
    assert_eq!(copied_places(&[name.clone(), id.clone()]), none);
    // The last site keeps reading the item.
    assert_eq!(
        copied_places(&[name.clone(), name.clone()]),
        [name.clone(), Vec::new()]
    );
    assert_eq!(
        copied_places(&[id.clone(), whole.clone()]),
        [id, Vec::new()]
    );
    assert_eq!(copied_places(&[whole.clone(), name]), [whole, Vec::new()]);
    // One site naming a place twice is not a conflict with itself.
    let twice = vec![place("chip", &["name"]), place("chip", &["name"])];
    assert_eq!(copied_places(&[twice]), [Vec::<Place>::new()]);
}

#[test]
fn a_site_copies_the_outermost_contested_place() {
    let site = vec![place("chip", &["a", "b"]), place("chip", &["a"])];
    let later = vec![place("chip", &["a", "b"])];
    assert_eq!(copied_places(&[site, later])[0], [place("chip", &["a"])]);
    assert_eq!(
        outermost(&[
            place("c", &["x", "y"]),
            place("c", &["x"]),
            place("c", &["x"])
        ]),
        [place("c", &["x"])]
    );
}

#[test]
fn a_rewrite_reads_the_copy_for_places_within_the_target() {
    let target = syn::Ident::new("__rinch_item0_0", proc_macro2::Span::call_site());
    let mut expr: syn::Expr = syn::parse_quote! {
        move || announce.set(format!("{} {} {}", chip.name.len(), chip.id, stringify!(chip.name)))
    };
    rewrite_places(&mut expr, &[(place("chip", &["name"]), target)]);
    let got = quote! { #expr }.to_string().replace(' ', "");
    assert!(
        got.contains("format!(\"{}{}{}\",(*__rinch_item0_0).len(),chip.id,stringify!(chip.name))"),
        "{got}"
    );
}

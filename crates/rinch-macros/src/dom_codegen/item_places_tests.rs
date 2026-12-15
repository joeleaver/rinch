//! The place walk, the contest and the rewrite of `item_places` (issue #3127).

use super::{Contest, Place, contest, item_places, rewrite_places};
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
    let site = quote! { move || custom!(chip => name; chip) };
    assert!(item_places(&site, &items(&["chip"])).is_empty());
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
fn only_overlapping_places_of_two_sites_are_contested() {
    let name = vec![place("chip", &["name"])];
    let id = vec![place("chip", &["id"])];
    let whole = vec![place("chip", &[])];
    assert!(contest(&[name.clone(), id.clone()]).is_empty());
    assert_eq!(
        contest(&[name.clone(), name.clone()]),
        Contest {
            roots: HashSet::new(),
            fields: vec![place("chip", &["name"])],
        }
    );
    assert_eq!(
        contest(&[id.clone(), whole]),
        Contest {
            roots: items(&["chip"]),
            fields: Vec::new(),
        }
    );
    // One site naming a place twice is not a conflict with itself.
    let twice = vec![place("chip", &["name"]), place("chip", &["name"])];
    assert!(contest(&[twice]).is_empty());
}

#[test]
fn the_narrowest_overlap_is_the_contested_place() {
    let deep = vec![place("chip", &["a", "b"])];
    let shallow = vec![place("chip", &["a"])];
    assert_eq!(
        contest(&[deep.clone(), deep.clone(), shallow]).fields,
        [place("chip", &["a"])]
    );
}

#[test]
fn a_rewrite_reads_the_clone_for_places_within_the_target() {
    let target = syn::Ident::new("__rinch_item0", proc_macro2::Span::call_site());
    let mut expr: syn::Expr = syn::parse_quote! {
        move || announce.set(format!("{} {}", chip.name.len(), chip.id))
    };
    rewrite_places(&mut expr, &[(place("chip", &["name"]), target)]);
    let got = quote! { #expr }.to_string().replace(' ', "");
    assert!(
        got.contains("format!(\"{}{}\",__rinch_item0.len(),chip.id)"),
        "{got}"
    );
}

#[test]
fn a_place_expression_names_the_binding_and_its_members() {
    let root = syn::Ident::new("row", proc_macro2::Span::call_site());
    let got = place("row", &["inner", "0"]).expr(&root).to_string();
    assert_eq!(got.replace(' ', ""), "row.inner.0");
}

//! The clone plan of a `for` view and the code it generates (issue #3127).

use super::plan_for;
use crate::dom_codegen::DomCodegenContext;
use crate::dom_codegen::control_flow::generate_for_loop;
use crate::dom_codegen::item_places::Place;
use crate::node::RsxForLoop;

fn place(root: &str, path: &[&str]) -> Place {
    Place {
        root: root.into(),
        path: path.iter().map(|p| p.to_string()).collect(),
    }
}

fn plan(sites: &[&[Place]]) -> Vec<Vec<String>> {
    plan_for(&sites.iter().map(|s| s.to_vec()).collect::<Vec<_>>())
}

const NONE: Vec<String> = Vec::new();

fn chip() -> Vec<String> {
    vec!["chip".to_string()]
}

#[test]
fn disjoint_places_keep_the_binding() {
    let name = place("chip", &["name"]);
    let id = place("chip", &["id"]);
    assert_eq!(plan(&[&[name], &[id]]), [NONE, NONE]);
}

#[test]
fn the_first_of_two_overlapping_sites_keeps_the_binding() {
    let name = place("chip", &["name"]);
    let whole = place("chip", &[]);
    let same = [name.clone(), name.clone()];
    assert_eq!(plan(&[&same[..1], &same[1..]]), [NONE, chip()]);
    assert_eq!(plan(&[&[whole], &[name]]), [NONE, chip()]);
}

/// Kept sites name pairwise disjoint places: the second `name` site and the
/// second `id` site read clones, the first of each keeps the binding.
#[test]
fn every_kept_site_is_disjoint_from_the_others() {
    let name = place("chip", &["name"]);
    let id = place("chip", &["id"]);
    assert_eq!(
        plan(&[
            std::slice::from_ref(&name),
            std::slice::from_ref(&id),
            std::slice::from_ref(&name),
            std::slice::from_ref(&id)
        ]),
        [NONE, NONE, chip(), chip()]
    );
}

/// One site naming a place twice does not contest it with itself.
#[test]
fn one_site_is_never_contested_alone() {
    let name = place("chip", &["name"]);
    assert_eq!(plan(&[&[name.clone(), name]]), [NONE]);
}

#[test]
fn bindings_are_planned_apart() {
    let a = place("a", &[]);
    let b = place("b", &[]);
    assert_eq!(
        plan(&[&[a.clone(), b.clone()], &[a], &[b]]),
        [NONE, vec!["a".to_string()], vec!["b".to_string()]]
    );
}

fn codegen(src: &str) -> String {
    let block: RsxForLoop = syn::parse_str(src).expect("parses");
    let parent = syn::Ident::new("__parent", proc_macro2::Span::call_site());
    generate_for_loop(&block, &parent, &mut DomCodegenContext::new())
        .to_string()
        .replace(' ', "")
}

/// The issue's repro: the attribute's effect keeps `chip`, the handler reads
/// a clone made at the top of the view.
#[test]
fn the_second_site_reads_a_clone_made_at_the_top_of_the_view() {
    let out = codegen(
        r#"for chip in chips.get() {
            button {
                key: chip.id,
                aria-label: format!("Remove {}", chip.name),
                onclick: move || announce.set(format!("Removed {}", chip.name)),
            }
        }"#,
    );
    assert_eq!(
        out.matches("::std::clone::Clone::clone(&chip)").count(),
        1,
        "{out}"
    );
    let top = out
        .find("::std::clone::Clone::clone(&chip)")
        .expect("cloned");
    let scope = out.find("let__scope=__child_scope").expect("view body");
    assert!(top < scope, "the clone precedes the view's own code: {out}");
    assert_eq!(out.matches("letchip=__rinch_item").count(), 1, "{out}");
}

#[test]
fn disjoint_fields_clone_nothing() {
    let out = codegen(
        r#"for chip in chips.get() {
            button {
                key: chip.id,
                data-id: chip.id.to_string(),
                onclick: move || announce.set(chip.name),
            }
        }"#,
    );
    assert!(!out.contains("__rinch_item"), "{out}");
}

/// A `mut` binding and a `let` that rebinds the item are not tracked:
/// nothing is cloned for them. Nor for a struct pattern a body `let` rebinds.
#[test]
fn untracked_bindings_clone_nothing() {
    for src in [
        r#"for mut chip in chips.get() {
            button { key: chip.id, data-id: chip.id.to_string(), onclick: move || picked.set(chip.id) }
        }"#,
        r#"for chip in chips.get() {
            let chip = Inner { id: chip.id };
            button { key: chip.id, data-id: chip.id.to_string(), onclick: move || picked.set(chip.id) }
        }"#,
        r#"for Wrap { inner } in rows.clone() {
            let inner = Inner { id: inner.id };
            button { key: inner.id, data-id: inner.id.to_string(), onclick: move || picked.set(inner.id) }
        }"#,
    ] {
        let out = codegen(src);
        assert!(!out.contains("__rinch_item"), "{out}");
        assert!(!out.contains("__rinch_row"), "{out}");
    }
}

/// A struct pattern's bindings need not be `Clone`: the view takes the whole
/// item, destructures it first thing, and a contested site destructures a
/// clone of the item made before that.
#[test]
fn a_struct_pattern_destructures_a_clone_of_the_item() {
    let out = codegen(
        r#"for Row { id, name } in rows.clone() {
            button { key: id, title: name.clone(), onclick: move || announce.set(name) }
        }"#,
    );
    let row = out
        .find("move|__rinch_row")
        .expect("the view takes the item whole");
    let clone = out
        .find("=::std::clone::Clone::clone(&__rinch_row")
        .expect("one clone of the item");
    let destructure = out
        .find("letRow{id,name}=__rinch_row")
        .expect("destructured");
    let scope = out.find("let__scope=__child_scope").expect("view body");
    assert!(
        row < clone && clone < destructure && destructure < scope,
        "{out}"
    );
    assert_eq!(out.matches("Clone::clone(&__rinch_row").count(), 1, "{out}");
    assert_eq!(
        out.matches("letRow{id,name}=__rinch_item").count(),
        1,
        "{out}"
    );
    // The key closure still takes the pattern itself.
    assert!(
        out.contains("for_key_of(&__rinch_for_items,move|Row{id,name}|"),
        "{out}"
    );
}

/// Each element of a tuple pattern is tracked on its own.
#[test]
fn a_tuple_element_is_cloned_alone() {
    let out = codegen(
        r#"for (id, name) in rows.clone() {
            button { key: id, title: name.clone(), onclick: move || announce.set(format!("{name}")) }
        }"#,
    );
    assert_eq!(
        out.matches("::std::clone::Clone::clone(&name)").count(),
        1,
        "{out}"
    );
    assert!(!out.contains("::std::clone::Clone::clone(&id)"), "{out}");
}

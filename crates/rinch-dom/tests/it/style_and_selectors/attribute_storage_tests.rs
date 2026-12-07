//! Attributes stored as interned pairs (`rinch_dom::Attributes`): what the
//! document's writes leave behind, and that Stylo's selectors see the same
//! attributes after a replace, a remove and a re-add. Stylo reads them through
//! `attr_matches` (by interned name), `each_attr_name` (the stored names),
//! `id()` (the interned id) and `has_class`, so each has a selector here.
//!
//! `* { margin-bottom: 17px }` is every fixture's positive control.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const VW: f32 = 800.0;
const VH: f32 = 600.0;

fn margin_top(doc: &RinchDocument, n: NodeId) -> f32 {
    doc.tree.get(n.0).unwrap().computed_style.margin_top.to_px()
}

fn margin_bottom(doc: &RinchDocument, n: NodeId) -> f32 {
    doc.tree
        .get(n.0)
        .unwrap()
        .computed_style
        .margin_bottom
        .to_px()
}

fn one_div(css: &str, attrs: &[(&str, &str)]) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("{css} * {{ margin-bottom: 17px; }}"));
    let body = doc.body();
    let n = doc.create_element("div");
    for (k, v) in attrs {
        doc.set_attribute(n, k, v);
    }
    doc.append_child(body, n);
    doc.resolve_layout(VW, VH);
    (doc, n)
}

#[test]
fn writes_replace_in_place_and_keep_insertion_order() {
    let (mut doc, n) = one_div("", &[("class", "a"), ("data-k", "1"), ("title", "t")]);
    doc.set_attribute(n, "data-k", "2");
    doc.remove_attribute(n, "class");
    doc.set_attribute(n, "class", "b");
    let pairs: Vec<(&str, &str)> = doc.tree.get(n.0).unwrap().attributes().iter().collect();
    assert_eq!(
        pairs,
        [("data-k", "2"), ("title", "t"), ("class", "b")],
        "a replaced value keeps its place; a removed and re-added one goes last"
    );
}

#[test]
fn attribute_selectors_follow_replace_remove_and_readd() {
    let css = r#"[data-state="open"] { margin-top: 5px; } [data-flag] { margin-top: 9px; }"#;
    let (mut doc, n) = one_div(css, &[("data-state", "closed")]);
    assert_eq!(margin_bottom(&doc, n), 17.0, "positive control");
    assert_eq!(margin_top(&doc, n), 0.0, "neither rule matches yet");

    doc.set_attribute(n, "data-state", "open");
    doc.resolve_layout(VW, VH);
    assert_eq!(margin_top(&doc, n), 5.0, "the replaced value matches");

    doc.set_attribute(n, "data-flag", "");
    doc.resolve_layout(VW, VH);
    assert_eq!(margin_top(&doc, n), 9.0, "an empty value is present");

    doc.remove_attribute(n, "data-flag");
    doc.remove_attribute(n, "data-state");
    doc.resolve_layout(VW, VH);
    assert_eq!(margin_top(&doc, n), 0.0, "removed: neither matches");

    doc.set_attribute(n, "data-state", "open");
    doc.resolve_layout(VW, VH);
    assert_eq!(margin_top(&doc, n), 5.0, "re-added: matches again");
}

#[test]
fn id_and_class_selectors_follow_writes() {
    let css = r#"#main { margin-top: 3px; } .wide.tall { margin-top: 8px; }"#;
    let (mut doc, n) = one_div(css, &[("id", "main")]);
    assert_eq!(margin_bottom(&doc, n), 17.0, "positive control");
    assert_eq!(margin_top(&doc, n), 3.0, "the interned id matches");
    let node = doc.tree.get(n.0).unwrap();
    assert_eq!(node.id_atom().map(|a| &**a), Some("main"));

    doc.set_attribute(n, "id", "other");
    doc.set_attribute(n, "class", "tall wide");
    doc.resolve_layout(VW, VH);
    assert_eq!(margin_top(&doc, n), 8.0, "the class list matches");
    let node = doc.tree.get(n.0).unwrap();
    assert_eq!(node.id_atom().map(|a| &**a), Some("other"));

    doc.remove_attribute(n, "id");
    doc.remove_attribute(n, "class");
    doc.resolve_layout(VW, VH);
    assert_eq!(margin_top(&doc, n), 0.0);
    assert_eq!(doc.tree.get(n.0).unwrap().id_atom(), None);
}

/// SVG names keep their case (#688) and are matched as stored.
#[test]
fn svg_attribute_names_keep_their_case() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let svg = doc.create_element("svg");
    doc.set_attribute(svg, "viewBox", "0 0 24 24");
    doc.set_attribute(svg, "stroke-width", "2");
    doc.append_child(body, svg);
    let attrs = doc.tree.get(svg.0).unwrap().attributes();
    assert_eq!(attrs.get("viewBox"), Some("0 0 24 24"));
    assert_eq!(attrs.get("viewbox"), None);
    assert_eq!(
        attrs.keys().collect::<Vec<_>>(),
        ["viewBox", "stroke-width"]
    );
}

/// Icons repeat their attributes on every instance: the values are interned,
/// so two icons' path data is one string.
#[test]
fn repeated_values_are_shared_between_elements() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let d = "M3.5 5.5l1.5 1.5l2.5 -2.5M11 6l9 0M11 12l9 0M11 18l9 0";
    let paths: Vec<NodeId> = (0..2)
        .map(|_| {
            let p = doc.create_element("path");
            doc.set_attribute(p, "d", d);
            doc.append_child(body, p);
            p
        })
        .collect();
    let ptr = |n: NodeId| doc.tree.get(n.0).unwrap().attributes()["d"].as_ptr();
    assert_eq!(ptr(paths[0]), ptr(paths[1]));
}

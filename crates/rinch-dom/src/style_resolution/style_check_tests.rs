//! The style check reports a stored Taffy style that is not its box's base
//! with its overrides, and only that: its positive controls.

use rinch_core::dom::{DomContent, DomTree, NodeId};

use crate::RinchDocument;
use crate::node::OverrideSource;

fn laid_out(html: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(800.0, 600.0);
    let target = doc.query_selector("#t").expect("the fixture has #t");
    (doc, target)
}

fn taffy_id(doc: &RinchDocument, node: NodeId) -> taffy::NodeId {
    doc.tree
        .taffy
        .taffy_of_node(node.0)
        .expect("an element box")
}

#[test]
fn a_laid_out_document_holds_every_box_at_its_base_with_its_overrides() {
    let (doc, _) = laid_out(
        "<div id=t style='width: calc(50% - 10px)'>a <span>b</span>\
         <div style='display:inline-block; width: 50%'>c</div></div>\
         <div style='position:relative'><div style='position:absolute; inset: 5px'></div></div>\
         <table><tr><td>x</td></tr></table>\
         <div style='display:grid'> <p>g</p> </div>",
    );
    assert_eq!(doc.taffy_style_violations(), Vec::<String>::new());
}

#[test]
fn a_pin_left_in_place_is_reported_with_the_field_it_moved() {
    let (mut doc, t) = laid_out("<div id=t style='width: 100px'>a</div>");
    let id = taffy_id(&doc, t);
    let mut pinned = doc.tree.taffy.style(id).unwrap().clone();
    pinned.size.width = taffy::Dimension::length(37.0);
    doc.tree.taffy.set_pinned_style(id, pinned).unwrap();

    let found = doc.taffy_style_violations();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("S style <div>") && found[0].ends_with("size differ"),
        "{}",
        found[0]
    );
    assert_eq!(
        doc.tree_check_verdict().fatal,
        found,
        "the tree check fails on it"
    );

    // Put back, nothing is reported.
    let mut declared = doc.tree.taffy.style(id).unwrap().clone();
    declared.size.width = taffy::Dimension::length(100.0);
    doc.tree.taffy.restore_pinned_style(id, declared).unwrap();
    assert_eq!(doc.taffy_style_violations(), Vec::<String>::new());
}

#[test]
fn the_same_write_as_an_override_is_not_reported() {
    let (mut doc, t) = laid_out("<div id=t style='width: 100px'>a</div>");
    let id = taffy_id(&doc, t);
    let mut wider = doc.tree.taffy.style(id).unwrap().clone();
    wider.size.width = taffy::Dimension::length(37.0);
    doc.tree
        .taffy
        .override_style(id, OverrideSource::Calc, wider)
        .unwrap();
    assert_eq!(doc.taffy_style_violations(), Vec::<String>::new());
}

#[test]
fn a_base_input_changed_without_a_restyle_is_reported() {
    // The base reads the node's computed style; change it behind the
    // cascade's back and the stored style is stale.
    let (mut doc, t) = laid_out("<div id=t style='width: 100px'>a</div>");
    doc.tree.nodes[t.0].estimated_height = Some(12.0);
    let found = doc.taffy_style_violations();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("size differ"), "{}", found[0]);
}

#[test]
fn a_webkit_box_gaining_a_line_clamp_keeps_its_runs_at_their_base() {
    // An anonymous box's base reads its container's `-webkit-box` and
    // `line-clamp` (#2581): a run is a legacy flex item only while the box
    // is not clamped.
    let (mut doc, t) = laid_out(
        "<div id=t style='display: -webkit-box; -webkit-box-orient: vertical'>a run<div>b</div>another</div>",
    );
    assert_eq!(doc.taffy_style_violations(), Vec::<String>::new());
    let unclamped = run_styles(&doc, t);
    assert!(!unclamped.is_empty(), "the fixture has anonymous runs");
    doc.set_style(t, "-webkit-line-clamp", "2");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.taffy_style_violations(), Vec::<String>::new());
    assert_ne!(
        run_styles(&doc, t),
        unclamped,
        "a clamped box's runs are blocks, not legacy flex items"
    );
    doc.set_style(t, "-webkit-line-clamp", "none");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.taffy_style_violations(), Vec::<String>::new());
}

/// The Taffy styles of the anonymous block boxes in `container`.
fn run_styles(doc: &RinchDocument, container: NodeId) -> Vec<taffy::Style> {
    doc.tree
        .nodes
        .iter()
        .filter(|(_, n)| n.is_anonymous_block_box && n.parent == Some(container.0))
        .filter_map(|(_, n)| {
            doc.tree
                .taffy
                .style(doc.tree.taffy.taffy_of_node(n.id)?)
                .ok()
                .cloned()
        })
        .collect()
}

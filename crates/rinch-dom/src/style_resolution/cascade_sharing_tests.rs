//! Elements whose cascades had the same inputs share one Stylo
//! `ComputedValues`, and elements whose inputs differ in anything the cascade
//! reads do not (`cascade_sharing`, `DeclarationBlocks`).

use rinch_core::dom::{DomContent, DomTree, NodeId};
use servo_arc::Arc as ServoArc;
use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::LengthPercentageValue;

/// One row: `li.row > div.inner[style] > span.label > text`.
struct Row {
    li: NodeId,
    inner: NodeId,
    label: NodeId,
}

/// A document with `css` and a `ul` of `count` rows, each inner `div` with
/// inline style `inner_style(i)`, laid out at 800x600.
fn rows(
    css: &str,
    count: usize,
    inner_style: impl Fn(usize) -> String,
) -> (RinchDocument, Vec<Row>) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let style_el = doc.create_element("style");
    let sheet = doc.create_text(css);
    doc.append_child(style_el, sheet);
    doc.append_child(body, style_el);
    let list = doc.create_element("ul");
    doc.append_child(body, list);
    let rows = (0..count)
        .map(|i| {
            let li = doc.create_element("li");
            doc.set_attribute(li, "class", "row");
            let inner = doc.create_element("div");
            doc.set_attribute(inner, "class", "inner");
            doc.set_attribute(inner, "style", &inner_style(i));
            let label = doc.create_element("span");
            doc.set_attribute(label, "class", "label");
            let text = doc.create_text(&format!("row {i}"));
            doc.append_child(label, text);
            doc.append_child(inner, label);
            doc.append_child(li, inner);
            doc.append_child(list, li);
            Row { li, inner, label }
        })
        .collect();
    doc.resolve_layout(800.0, 600.0);
    (doc, rows)
}

fn same_indent(_: usize) -> String {
    "padding-left: 8px".into()
}

fn stylo(doc: &RinchDocument, id: NodeId) -> ServoArc<ComputedValues> {
    doc.tree.nodes[id.0]
        .stylo_element_data
        .borrow()
        .and_then(|d| d.styles.primary.clone())
        .expect("a styled element")
}

fn shared(doc: &RinchDocument, a: NodeId, b: NodeId) -> bool {
    ServoArc::ptr_eq(&stylo(doc, a), &stylo(doc, b))
}

/// The element's colour as rinch computed it, `(r, g, b)`.
fn color(doc: &RinchDocument, id: NodeId) -> (u8, u8, u8) {
    let c = doc.tree.nodes[id.0]
        .computed_style
        .color
        .unwrap()
        .to_rgba8();
    (c.r, c.g, c.b)
}

const CSS: &str = ".row { display: block; } .inner { display: flex; color: rgb(10, 20, 30); }
    .label { font-size: 13px; }";

#[test]
fn identical_rows_share_one_style_per_element_kind() {
    let (doc, r) = rows(CSS, 200, same_indent);
    for row in &r[1..] {
        assert!(shared(&doc, r[0].li, row.li));
        assert!(shared(&doc, r[0].inner, row.inner));
        assert!(shared(&doc, r[0].label, row.label));
    }
    let s = doc.stylo_style_sharing();
    assert!(
        s.computed_values < 20,
        "{s:?}: 600 row elements should hold three styles between them"
    );
}

#[test]
fn equal_inline_style_text_parses_to_one_block() {
    let (doc, r) = rows(CSS, 3, same_indent);
    let block = |id: NodeId| doc.tree.nodes[id.0].style_attribute_cache.clone().unwrap();
    assert!(ServoArc::ptr_eq(&block(r[0].inner), &block(r[2].inner)));
}

#[test]
fn a_different_inline_style_does_not_share() {
    let (doc, r) = rows(CSS, 4, |i| format!("padding-left: {}px", 8 + 16 * (i % 2)));
    assert!(shared(&doc, r[0].inner, r[2].inner));
    assert!(!shared(&doc, r[0].inner, r[1].inner));
    let padding = |id: NodeId| doc.tree.nodes[id.0].computed_style.padding_left;
    assert_eq!(padding(r[0].inner), LengthPercentageValue::Length(8.0));
    assert_eq!(padding(r[1].inner), LengthPercentageValue::Length(24.0));
    // Their children inherit from different parents, so do not share either.
    assert!(!shared(&doc, r[0].label, r[1].label));
    assert!(shared(&doc, r[1].label, r[3].label));
}

#[test]
fn a_different_class_does_not_share_and_sharing_returns_when_it_goes() {
    let css = format!("{CSS} .inner.picked {{ color: rgb(200, 0, 0); }}");
    let (mut doc, r) = rows(&css, 3, same_indent);
    doc.set_attribute(r[1].inner, "class", "inner picked");
    doc.resolve_layout(800.0, 600.0);
    assert!(!shared(&doc, r[0].inner, r[1].inner));
    assert_eq!(color(&doc, r[1].inner), (200, 0, 0));
    assert_eq!(color(&doc, r[1].label), (200, 0, 0), "inherited");
    assert_eq!(color(&doc, r[0].label), (10, 20, 30));
    doc.set_attribute(r[1].inner, "class", "inner");
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, r[0].inner, r[1].inner));
    assert!(shared(&doc, r[0].label, r[1].label));
}

#[test]
fn a_hovered_row_does_not_share_with_the_others() {
    let css = format!("{CSS} .inner:hover {{ color: rgb(0, 0, 200); }}");
    let (mut doc, r) = rows(&css, 3, same_indent);
    let mut changed = false;
    doc.update_hover(Some(r[1].label.0), &mut changed);
    doc.resolve_layout(800.0, 600.0);
    assert!(!shared(&doc, r[0].inner, r[1].inner));
    assert_eq!(color(&doc, r[1].inner), (0, 0, 200));
    assert_eq!(color(&doc, r[0].inner), (10, 20, 30));
    assert!(shared(&doc, r[0].inner, r[2].inner));
    doc.update_hover(None, &mut changed);
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, r[0].inner, r[1].inner));
}

#[test]
fn nth_child_rows_share_only_with_their_own_parity() {
    let css = format!("{CSS} .row:nth-child(even) {{ color: rgb(0, 120, 0); }}");
    let (doc, r) = rows(&css, 4, same_indent);
    assert!(shared(&doc, r[0].li, r[2].li));
    assert!(shared(&doc, r[1].li, r[3].li));
    assert!(!shared(&doc, r[0].li, r[1].li));
    assert_eq!(color(&doc, r[1].li), (0, 120, 0));
    assert_eq!(color(&doc, r[0].li), (0, 0, 0));
}

#[test]
fn a_different_tag_with_the_same_rules_does_not_share() {
    // `span` and `time` match exactly the same rules here (one UA rule
    // lists both, and nothing else names either), so they reach one rule
    // node. Stylo adjusts some tags apart (`a` as a link for visited styles,
    // `select` in Gecko), which rinch never computes today; the key holds the
    // tag anyway, defensively, and this pins that it does.
    let (mut doc, r) = rows(CSS, 1, same_indent);
    let a = doc.create_element("span");
    let b = doc.create_element("time");
    doc.append_child(r[0].inner, a);
    doc.append_child(r[0].inner, b);
    doc.resolve_layout(800.0, 600.0);
    // The precondition that makes this about the tag alone.
    assert!(
        stylo(&doc, a).rules() == stylo(&doc, b).rules(),
        "span and time should reach one rule node"
    );
    assert!(!shared(&doc, a, b));
}

#[test]
fn styles_reading_the_viewport_or_font_metrics_are_not_shared() {
    // (`sibling-index()` and `attr()` outside `content` are behind prefs
    // rinch leaves off; `shareable` refuses their flags all the same.)
    let css = format!("{CSS} .vw {{ width: 10vw; }} .ex {{ width: 2ex; }} .ch {{ width: 3ch; }}");
    for class in ["vw", "ex", "ch"] {
        let (mut doc, r) = rows(&css, 2, same_indent);
        for row in &r {
            doc.set_attribute(row.label, "class", &format!("label {class}"));
        }
        doc.resolve_layout(800.0, 600.0);
        assert!(!shared(&doc, r[0].label, r[1].label), ".{class}");
    }
}

#[test]
fn a_stylesheet_change_reaches_every_shared_row() {
    let (mut doc, r) = rows(CSS, 3, same_indent);
    assert!(shared(&doc, r[0].label, r[2].label));
    doc.load_css(".label { color: rgb(1, 2, 3); }");
    doc.resolve_layout(800.0, 600.0);
    for row in &r {
        assert_eq!(color(&doc, row.label), (1, 2, 3));
    }
    assert!(shared(&doc, r[0].label, r[2].label));
}

#[test]
fn a_root_font_size_change_reaches_rem_lengths_in_shared_rows() {
    let css = format!("{CSS} .label {{ padding-left: 1rem; }}");
    let (mut doc, r) = rows(&css, 3, same_indent);
    let padding =
        |doc: &RinchDocument, id: NodeId| doc.tree.nodes[id.0].computed_style.padding_left;
    assert_eq!(
        padding(&doc, r[1].label),
        LengthPercentageValue::Length(16.0)
    );
    doc.load_css("html { font-size: 20px; }");
    doc.resolve_layout(800.0, 600.0);
    for row in &r {
        assert_eq!(
            padding(&doc, row.label),
            LengthPercentageValue::Length(20.0)
        );
    }
}

#[test]
fn a_row_inserted_later_shares_the_existing_rows_styles() {
    let (mut doc, r) = rows(CSS, 2, same_indent);
    let list = doc.tree.nodes[r[0].li.0].parent.unwrap();
    let li = doc.create_element("li");
    doc.set_attribute(li, "class", "row");
    let inner = doc.create_element("div");
    doc.set_attribute(inner, "class", "inner");
    doc.set_style(inner, "padding-left", "8px");
    doc.append_child(li, inner);
    doc.append_child(NodeId(list), li);
    doc.resolve_layout(800.0, 600.0);
    assert!(shared(&doc, r[0].li, li));
    assert!(shared(&doc, r[0].inner, inner));
}

#[test]
fn removed_rows_let_their_styles_go() {
    let (mut doc, r) = rows(CSS, 300, |i| format!("padding-left: {i}px"));
    assert!(doc.tree.cascade_sharing.len() >= 300);
    assert!(doc.tree.declaration_blocks.len() >= 300);
    for row in &r {
        doc.discard_node(row.li);
    }
    doc.resolve_layout(800.0, 600.0);
    assert!(
        doc.tree.cascade_sharing.len() < 50,
        "{} styles kept for rows no longer in the document",
        doc.tree.cascade_sharing.len()
    );
}

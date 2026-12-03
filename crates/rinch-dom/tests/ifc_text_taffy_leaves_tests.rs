//! Text inside an inline formatting context has no Taffy node.
//!
//! Taffy never lays out a text node that an IFC holds: the IFC root shapes it
//! with Parley and Taffy measures the root. Each such node used to keep a
//! detached Taffy leaf anyway (a slot in Taffy's slotmap, its `NodeContext`
//! and a copy of the text in its `TextMeasure`), about half of every
//! text-heavy document's Taffy nodes. Only a text node Taffy itself places —
//! a flex or grid item's own text — has one now (`text_leaf.rs`).
//!
//! These tests pin the counts on the memory probe's text page, and that a
//! text node gains and loses its leaf as its container's display moves it in
//! and out of an IFC, with the same layout as a document built fresh.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const VP: (f32, f32) = (800.0, 600.0);

/// `examples/mem-probe`'s text page: 3000 paragraphs (every 40th an `h2`),
/// one text node each, in five font styles.
fn text_page(doc: &mut RinchDocument) {
    let body = doc.body();
    for i in 0..3000 {
        let p = doc.create_element(if i % 40 == 0 { "h2" } else { "p" });
        let style = match i % 5 {
            0 => "font-size: 14px;",
            1 => "font-size: 16px; font-weight: bold;",
            2 => "font-size: 13px; font-style: italic; color: #445;",
            3 => "font-size: 18px; font-family: serif;",
            _ => "font-size: 15px; font-family: monospace;",
        };
        doc.set_attribute(p, "style", style);
        let t = doc.create_text(&format!("paragraph {i} of the memory probe's text page"));
        doc.append_child(p, t);
        doc.append_child(body, p);
    }
}

fn has_leaf(doc: &RinchDocument, id: NodeId) -> bool {
    doc.tree.nodes[id.0].taffy_id.is_some()
}

/// The text page holds one Taffy node per element (the document's `<html>`,
/// `<body>` and root, and the 3000 paragraphs) and none for its 3000 text
/// nodes: 3003, where it was 6003 with a leaf per text node.
#[test]
fn the_text_page_has_no_taffy_node_per_text_node() {
    let mut doc = RinchDocument::new();
    text_page(&mut doc);
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(doc.tree.taffy.total_node_count(), 3003);
    let text_nodes = doc.tree.nodes.iter().filter(|(_, n)| n.is_text()).count();
    assert_eq!(text_nodes, 3000);
    assert!(
        doc.tree
            .nodes
            .iter()
            .filter(|(_, n)| n.is_text())
            .all(|(_, n)| n.taffy_id.is_none() && n.ifc_root.is_some()),
        "every paragraph's text is its IFC's and has no leaf"
    );
}

/// Every element of the editor scene's document (paragraphs, headings, lists,
/// `strong`/`em`) has a Taffy node; none of its text does.
#[test]
fn rich_text_has_no_taffy_node_per_text_node() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let mut html = String::new();
    for i in 0..200 {
        match i % 25 {
            0 => html.push_str("<h2>a heading</h2>"),
            7 => html.push_str("<ul><li><p>one item</p></li><li><p>another</p></li></ul>"),
            13 => html.push_str("<p>some <strong>strong</strong> <em>emphasis</em> text</p>"),
            _ => html.push_str("<p>a plain paragraph of words</p>"),
        }
    }
    doc.set_inner_html(body, &html);
    doc.resolve_layout(VP.0, VP.1);
    let elements = doc
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| n.is_element())
        .count();
    let with_leaf = doc
        .tree
        .nodes
        .iter()
        .filter(|(_, n)| n.is_text() && n.taffy_id.is_some())
        .count();
    assert_eq!(with_leaf, 0, "no text node keeps a leaf");
    // One Taffy node per element, plus the document root's.
    assert_eq!(doc.tree.taffy.total_node_count(), elements + 1);
}

/// Every node's box under `<body>`, in DOM order, with what the node is.
fn boxes(doc: &RinchDocument) -> Vec<(String, [f32; 4])> {
    let mut out = Vec::new();
    let mut stack = vec![doc.body().0];
    while let Some(id) = stack.pop() {
        let node = &doc.tree.nodes[id];
        let what = node
            .tag()
            .map(str::to_string)
            .or_else(|| node.text_content().map(|t| format!("#text {t:?}")))
            .unwrap_or_default();
        let l = node.layout;
        out.push((what, [l.x, l.y, l.width, l.height]));
        stack.extend(node.children.iter().rev().copied());
    }
    out
}

fn settle(doc: &mut RinchDocument) {
    doc.resolve_layout(VP.0, VP.1);
    let fatal = doc.tree_check_verdict().fatal;
    assert!(fatal.is_empty(), "tree check: {fatal:#?}");
}

/// `<div style=CONTAINER>one <b>two</b> three</div>` and the text nodes.
fn mixed(doc: &mut RinchDocument, container: &str) -> (NodeId, [NodeId; 3]) {
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", container);
    let one = doc.create_text("one ");
    let b = doc.create_element("b");
    let two = doc.create_text("two");
    let three = doc.create_text(" three");
    doc.append_child(div, one);
    doc.append_child(b, two);
    doc.append_child(div, b);
    doc.append_child(div, three);
    doc.append_child(body, div);
    (div, [one, two, three])
}

const FLEX: &str = "display: flex; width: 300px; font-size: 16px;";
const BLOCK: &str = "display: block; width: 300px; font-size: 16px;";

fn fresh(container: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    mixed(&mut doc, container);
    settle(&mut doc);
    doc
}

/// A flex container's own text is an anonymous flex item: Taffy lays it out
/// through its leaf. The `<b>`'s text is the `<b>`'s IFC's.
#[test]
fn a_flex_items_text_keeps_its_leaf() {
    let mut doc = RinchDocument::new();
    let (_, [one, two, three]) = mixed(&mut doc, FLEX);
    assert!(!has_leaf(&doc, one), "text is born without a leaf");
    settle(&mut doc);
    assert!(has_leaf(&doc, one) && has_leaf(&doc, three));
    assert!(!has_leaf(&doc, two));
    assert!(doc.tree.nodes[one.0].layout.width > 0.0);
}

/// Flipping the container between `block` and `flex` gives its text a leaf
/// and takes it away again, and every box is where a document built in the
/// end state puts it.
#[test]
fn a_display_flip_gives_and_takes_the_leaf() {
    let mut doc = RinchDocument::new();
    let (div, [one, two, three]) = mixed(&mut doc, BLOCK);
    settle(&mut doc);
    assert!(!has_leaf(&doc, one) && !has_leaf(&doc, three));
    for (style, leafy) in [(FLEX, true), (BLOCK, false), (FLEX, true)] {
        doc.set_attribute(div, "style", style);
        settle(&mut doc);
        assert_eq!(has_leaf(&doc, one), leafy, "{style}");
        assert_eq!(has_leaf(&doc, three), leafy, "{style}");
        assert!(!has_leaf(&doc, two), "{style}");
        assert_eq!(boxes(&doc), boxes(&fresh(style)), "{style}");
    }
}

/// Moving text from a paragraph into a flex container and back.
#[test]
fn a_moved_text_node_follows_its_container() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let p = doc.create_element("p");
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", "display: flex;");
    let t = doc.create_text("moving");
    doc.append_child(p, t);
    doc.append_child(body, p);
    doc.append_child(body, flex);
    settle(&mut doc);
    assert!(!has_leaf(&doc, t));
    doc.append_child(flex, t);
    settle(&mut doc);
    assert!(has_leaf(&doc, t));
    assert!(doc.tree.nodes[t.0].layout.width > 0.0);
    doc.append_child(p, t);
    settle(&mut doc);
    assert!(!has_leaf(&doc, t));
    assert!(doc.tree.nodes[p.0].layout.height > 0.0);
}

/// Text a `display: contents` wrapper splices into a flex container is a
/// flex item, and `set_text_content`'s new text node in a flex container
/// gets its leaf on the next layout.
#[test]
fn contents_and_set_text_content_in_a_flex_container() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let flex = doc.create_element("div");
    doc.set_attribute(flex, "style", "display: flex;");
    let wrap = doc.create_element("span");
    doc.set_attribute(wrap, "style", "display: contents;");
    let t = doc.create_text("spliced");
    doc.append_child(wrap, t);
    doc.append_child(flex, wrap);
    doc.append_child(body, flex);
    settle(&mut doc);
    assert!(has_leaf(&doc, t));
    assert!(doc.tree.nodes[t.0].layout.width > 0.0);

    let other = doc.create_element("div");
    doc.set_attribute(other, "style", "display: flex;");
    doc.append_child(body, other);
    doc.set_text_content(other, "replaced");
    settle(&mut doc);
    let text = doc.tree.nodes[other.0].children[0];
    assert!(doc.tree.nodes[text].taffy_id.is_some());
    assert!(doc.tree.nodes[text].layout.width > 0.0);
}

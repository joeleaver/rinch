//! A block in normal flow whose float reaches the blocks after it places that
//! float again each time its parent lays out, cached or not (#3339).
//!
//! A clean block was answered from its Taffy cache, which holds its size but
//! not the floats it places in the block formatting context: a relayout of
//! its parent for any other reason (a later text write, a colour restyle)
//! left its float out, and the blocks after it were placed as if the float
//! were not there. Each test compares the incremental layout with a fresh
//! document of the same content.

use crate::perf_regression_scenarios::doc_with;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const VP: (f32, f32) = (520.0, 900.0);
const CSS: &str = "body { margin: 0; font-size: 14px; line-height: 18px; }
    .fl { float: left; width: 50px; }
    .row { display: flex; }";
const TALL: &str = "one two three four five six seven eight nine ten";

fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, class: &str) -> NodeId {
    let e = doc.create_element(tag);
    if !class.is_empty() {
        doc.set_attribute(e, "class", class);
    }
    doc.append_child(parent, e);
    e
}

fn text(doc: &mut RinchDocument, parent: NodeId, s: &str) -> NodeId {
    let t = doc.create_text(s);
    doc.append_child(parent, t);
    t
}

/// The document's writable text nodes, and the boxes compared.
struct Doc {
    doc: RinchDocument,
    texts: Vec<NodeId>,
    boxes: Vec<NodeId>,
}

/// `div > (div.fl + text)`, twice, each float taller than its parent, then a
/// flex row and a paragraph that the floats reach, then a paragraph below.
fn build(texts: &[&str]) -> Doc {
    let mut doc = doc_with(CSS);
    let body = doc.body();
    let mut out = Vec::new();
    let mut boxes = Vec::new();
    for t in &texts[..2] {
        let p = el(&mut doc, body, "div", "");
        let f = el(&mut doc, p, "div", "fl");
        out.push(text(&mut doc, f, t));
        text(&mut doc, p, "a");
        boxes.extend([p, f]);
    }
    let row = el(&mut doc, body, "div", "row");
    text(&mut doc, row, "row");
    let q = el(&mut doc, body, "p", "");
    out.push(text(&mut doc, q, texts[2]));
    let last = el(&mut doc, body, "p", "");
    out.push(text(&mut doc, last, texts[3]));
    boxes.extend([row, q, last]);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    Doc {
        doc,
        texts: out,
        boxes,
    }
}

/// Whether the block holding float `i` (0 or 1) places it in the body's
/// block formatting context, and so is laid out afresh there.
fn places_floats(d: &Doc, i: usize) -> bool {
    let holder = d.boxes[2 * i];
    let id = d.doc.tree.taffy.taffy_of_node(holder.0).expect("a box");
    d.doc.tree.taffy.places_floats(id)
}

fn rects(d: &Doc) -> Vec<(f32, f32, f32, f32)> {
    d.boxes
        .iter()
        .map(|i| {
            let l = &d.doc.tree.nodes[i.0].layout;
            (l.x, l.y, l.width, l.height)
        })
        .collect()
}

/// Write `to` into text `which` (an index into `Doc::texts`), lay out, and
/// compare every box with a fresh document holding the same texts.
fn write_and_compare(d: &mut Doc, current: &mut [&'static str; 4], which: usize, to: &'static str) {
    current[which] = to;
    d.doc.set_text_content(d.texts[which], to);
    d.doc.resolve_layout(VP.0, VP.1);
    let fresh = build(current);
    assert_eq!(
        rects(d),
        rects(&fresh),
        "after writing {to:?} into text {which}: laid out unlike a fresh document"
    );
}

/// A write after the floats lays out their parent again while the blocks
/// holding them are clean: their floats must still reach the row.
#[test]
fn a_later_write_keeps_a_clean_blocks_float_beside_the_row() {
    let mut current = ["x", TALL, "para", "end"];
    let mut d = build(&current);
    let row = d.boxes[4];
    // The second float reaches the row: it stands beside it.
    assert_eq!(
        d.doc.tree.nodes[row.0].layout.x, 50.0,
        "the fixture's row is not beside the float"
    );
    assert!(
        places_floats(&d, 0) && places_floats(&d, 1),
        "both blocks place their floats"
    );
    write_and_compare(&mut d, &mut current, 3, "a longer end that still fits");
    assert_eq!(d.doc.tree.nodes[row.0].layout.x, 50.0);
}

/// A float's text that changes its height, with the other block's float
/// clean, places both again; a write elsewhere after it too.
#[test]
fn a_float_whose_text_changes_height_moves_the_blocks_after_it() {
    let mut current = ["x", TALL, "para", "end"];
    let mut d = build(&current);
    write_and_compare(&mut d, &mut current, 0, TALL);
    write_and_compare(
        &mut d,
        &mut current,
        2,
        "a paragraph with more words in it than before",
    );
    write_and_compare(&mut d, &mut current, 1, "x");
    write_and_compare(&mut d, &mut current, 3, "end");
    write_and_compare(&mut d, &mut current, 0, "x");
    write_and_compare(&mut d, &mut current, 2, "para");
}

/// A block whose float is taken away stops placing floats, and is answered
/// from its cache again.
#[test]
fn a_block_that_loses_its_float_is_cached_again() {
    let current = ["x", TALL, "para", "end"];
    let mut d = build(&current);
    assert!(places_floats(&d, 0) && places_floats(&d, 1));
    let second_float = d.boxes[3];
    d.doc.remove_attribute(second_float, "class");
    d.doc.resolve_layout(VP.0, VP.1);
    assert!(
        !places_floats(&d, 1),
        "the block whose float went is still laid out afresh"
    );
    assert!(
        places_floats(&d, 0),
        "the other block still places its float"
    );
    assert_eq!(d.doc.tree.nodes[d.boxes[4].0].layout.x, 0.0);
}

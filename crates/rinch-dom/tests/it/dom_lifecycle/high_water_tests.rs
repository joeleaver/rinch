//! A document gives back the memory of the nodes it frees (issue #3231).
//!
//! Until #3231 the node slab was a `slab::Slab<Node>`: a freed slot stayed as
//! large as a `Node` (688 bytes) and the slab never shrank, so a window that
//! once built a big tree (a long list, a large document opened and closed)
//! kept the slab's peak, up to twice the nodes it ever held, for as long as it
//! lived. The scrollbar's kept walks (`paint/scrollbar/deep_slots.rs`) did the
//! same with their slot index and records. Postrinch measured ~118 MiB held
//! at idle for rows long gone.
//!
//! The bytes measured are `NodeTree::node_storage_bytes`: the slab (its
//! slots, free list, generations and the nodes' boxes) and the tables indexed
//! by slab slot. Taffy's storage and the layout tree's `LayoutBoxes` are not
//! in it; they move to rinch's own layout tree in the Taffy port (stages 3
//! and 4), which takes the same rule.

use rinch_core::dom::{DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

/// Rows of `li > span > text`: about the 50,000 nodes the issue names.
const ROWS: usize = 17_000;

const CSS: &str = "
    ul { overflow: auto; height: 300px; margin: 0; padding: 0; }
    li { display: block; height: 10px; font-size: 10px; line-height: 10px; }
";

/// Lay `doc` out and paint it once, which fills the kept scrollbar walks of
/// the scrolling list.
fn frame(doc: &mut RinchDocument, painter: &mut TinySkiaPainter) {
    doc.resolve_layout(400.0, 300.0);
    rinch_dom::paint::paint_document(
        &doc.tree,
        painter,
        1.0,
        (400.0, 300.0),
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
}

fn new_list(doc: &mut RinchDocument) -> NodeId {
    let list = doc.create_element("ul");
    let body = doc.body();
    doc.append_child(body, list);
    list
}

fn add_rows(doc: &mut RinchDocument, list: NodeId) {
    for i in 0..ROWS {
        let li = doc.create_element("li");
        let span = doc.create_element("span");
        let text = doc.create_text(&format!("row {i}"));
        doc.append_child(span, text);
        doc.append_child(li, span);
        doc.append_child(list, li);
    }
}

/// A document with an empty scrolling list, laid out and painted, and its
/// node storage's bytes.
fn fresh() -> (RinchDocument, TinySkiaPainter, NodeId, usize) {
    let mut doc = RinchDocument::new();
    doc.load_css(CSS);
    let mut painter = TinySkiaPainter::new(400, 300);
    let list = new_list(&mut doc);
    frame(&mut doc, &mut painter);
    let bytes = doc.tree.node_storage_bytes();
    (doc, painter, list, bytes)
}

/// The bytes the rows' nodes themselves take in the slab, at the least: the
/// positive control that the measure sees them at all.
fn rows_floor() -> usize {
    ROWS * 3 * std::mem::size_of::<rinch_dom::Node>()
}

/// Build the rows, free them (the list swapped for an empty one, as a view
/// going away does), and the document holds within 16 KiB of what it held
/// before they were built, but for the slots' generations: the slab keeps
/// each slot's generation (four bytes, up to eight with the `Vec`'s growth
/// room) after the slot goes, so a handle kept from before stays stale.
#[test]
fn a_freed_big_tree_gives_its_node_storage_back() {
    let (mut doc, mut painter, list, before) = fresh();

    add_rows(&mut doc, list);
    frame(&mut doc, &mut painter);
    let peak = doc.tree.node_storage_bytes();
    let peak_slots = doc.tree.nodes.slot_bound();
    assert!(
        peak >= before + rows_floor(),
        "positive control: the measure sees the rows ({before} -> {peak} bytes)"
    );

    doc.discard_node(list);
    new_list(&mut doc);
    frame(&mut doc, &mut painter);
    let after = doc.tree.node_storage_bytes();
    eprintln!("node storage: {before} -> {peak} -> {after} bytes");
    let generations = 8 * peak_slots;
    assert!(
        after <= before + generations + 16 * 1024,
        "#3231: the freed rows' storage comes back ({before} before, {peak} at the \
         peak, {after} after, {peak_slots} slots at the peak; a vacant slot used to \
         cost a whole node and the slab never shrank)"
    );
    assert!(
        doc.tree.nodes.slot_bound() < 64,
        "the slots at the end go with their nodes ({} slots)",
        doc.tree.nodes.slot_bound()
    );
}

/// A node made while the rows lived outlives them, so the slots under it
/// cannot go (ids are slot indices). Each of those vacant slots costs a
/// pointer, its generation and its bit in the free list, plus the
/// scrollbar walks' four-byte index: 16 bytes and a bit, up to twice that
/// with the `Vec`s' growth room (measured 20). Not a node.
#[test]
fn a_vacant_slot_under_a_live_node_costs_a_pointer_not_a_node() {
    let (mut doc, mut painter, list, before) = fresh();

    add_rows(&mut doc, list);
    let status = doc.create_element("div");
    let body = doc.body();
    doc.append_child(body, status);
    frame(&mut doc, &mut painter);

    doc.discard_node(list);
    frame(&mut doc, &mut painter);
    let after = doc.tree.node_storage_bytes();
    let slots = doc.tree.nodes.slot_bound();
    assert!(
        slots > ROWS * 3,
        "precondition: the status line holds the slots above the rows ({slots})"
    );
    let per_slot = after.saturating_sub(before) / (ROWS * 3);
    eprintln!("node storage: {before} -> {after} bytes, {slots} slots, {per_slot} a freed node");
    assert!(
        per_slot <= 32,
        "#3231: a vacant slot costs {per_slot} bytes; it used to cost a whole node \
         ({} bytes)",
        std::mem::size_of::<rinch_dom::Node>()
    );

    // The next tree fills the holes from the bottom, so the slab does not
    // grow past where it is.
    let list = new_list(&mut doc);
    add_rows(&mut doc, list);
    frame(&mut doc, &mut painter);
    assert!(
        doc.tree.nodes.slot_bound() <= slots,
        "the lowest free slots are reused first: the rows fit under the status line \
         ({} slots, {slots} before)",
        doc.tree.nodes.slot_bound()
    );
}

//! `--high-water ROWS`: what a document keeps of the nodes it once held
//! (issue #3231), headless.
//!
//! Builds the `--nodes` list (`nodes::build_rows`, nine nodes a row), lays it
//! out and paints it (software; the list scrolls, as an app's does), frees it (`discard_node` on the list, as a view being swapped out
//! does, with an empty list put in its place) and lays the document out
//! again. Then it does the same a second time, to show that a document which
//! has reached the peak once does not grow past it. One JSON line:
//!
//! - `peak_kb`: the heap the rows took, laid out;
//! - `retained_kb`: what the document still holds after they are freed,
//!   over the same document before they were built (the high-water cost);
//! - `retained_again_kb`: the same after the second round;
//! - `retained_pinned_kb`: the same after a third round in which one node
//!   created while the rows lived (a status line) outlives them, so the
//!   slots above theirs stay in use;
//! - `slot_bound` / `slot_bound_after` / `slot_bound_pinned`: the node
//!   slab's slot count at the peak, after the free, and after the third.
//!
//! All heap figures are the counting allocator's live bytes, deterministic
//! for one build. Under `dhat-heap` the run stops after the first free, so
//! the end of `dhat-heap.json` is the retained state.

use crate::heap;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

/// The list is a scroller, as an app's long list is, so painting it fills
/// the kept scrollbar walks (`paint/scrollbar`) for its rows.
const LIST_STYLE: &str = "overflow: auto; height: 600px";

/// Lay `doc` out and paint it once with the software painter.
fn frame(doc: &mut RinchDocument, painter: &mut TinySkiaPainter) {
    doc.resolve_layout(1280.0, 800.0);
    rinch_dom::paint::paint_document(
        &doc.tree,
        painter,
        1.0,
        (1280.0, 800.0),
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
}

/// Swap `list` for an empty `ul` under `body`, freeing it and its rows.
fn swap_out(
    doc: &mut RinchDocument,
    painter: &mut TinySkiaPainter,
    body: NodeId,
    list: NodeId,
) -> NodeId {
    doc.discard_node(list);
    let fresh = new_list(doc, body);
    frame(doc, painter);
    fresh
}

/// An empty scrolling `ul` appended to `body`.
fn new_list(doc: &mut RinchDocument, body: NodeId) -> NodeId {
    let list = doc.create_element("ul");
    doc.set_attribute(list, "class", "tree");
    doc.set_attribute(list, "style", LIST_STYLE);
    doc.append_child(body, list);
    list
}

pub fn run(rows: usize) {
    let mut doc = RinchDocument::new();
    let mut painter = TinySkiaPainter::new(1280, 800);
    let body = doc.body();
    let mut list = new_list(&mut doc, body);
    frame(&mut doc, &mut painter);
    // Swap once with nothing in it, so the baseline has paid for every
    // one-off table a swap touches.
    list = swap_out(&mut doc, &mut painter, body, list);
    let (before, _) = heap::live_and_peak();
    let kb = |bytes: usize| bytes.saturating_sub(before) as f64 / 1024.0;

    crate::nodes::build_rows(&mut doc, list, rows);
    frame(&mut doc, &mut painter);
    let (peak, _) = heap::live_and_peak();
    let slot_bound = doc.tree.nodes.slot_bound();

    list = swap_out(&mut doc, &mut painter, body, list);
    let (after, _) = heap::live_and_peak();
    let slot_bound_after = doc.tree.nodes.slot_bound();
    if cfg!(feature = "dhat-heap") {
        // dhat's `t-end` is when the profiler stops: stop it here, with the
        // document alive, so dhat-heap.json's end names who holds
        // `retained_kb` (`dhat-top.py`).
        heap::finish();
        println!(
            "{{\"probe\":\"high_water\",\"rows\":{rows},\"retained_kb\":{:.0}}}",
            kb(after)
        );
        std::process::exit(0);
    }

    crate::nodes::build_rows(&mut doc, list, rows);
    frame(&mut doc, &mut painter);
    list = swap_out(&mut doc, &mut painter, body, list);
    let (again, _) = heap::live_and_peak();

    // Third round: a node created while the rows live (a status line, a
    // tooltip) outlives them, so the slots above the rows' are not free.
    crate::nodes::build_rows(&mut doc, list, rows);
    let status = doc.create_element("div");
    doc.append_child(body, status);
    frame(&mut doc, &mut painter);
    swap_out(&mut doc, &mut painter, body, list);
    let (pinned, _) = heap::live_and_peak();
    let slot_bound_pinned = doc.tree.nodes.slot_bound();

    println!(
        "{{\"probe\":\"high_water\",\"rows\":{rows},\"size_of_node\":{},\"peak_kb\":{:.0},\
         \"retained_kb\":{:.0},\"retained_again_kb\":{:.0},\"retained_pinned_kb\":{:.0},\"slot_bound\":{slot_bound},\
         \"slot_bound_after\":{slot_bound_after},\"slot_bound_pinned\":{slot_bound_pinned}}}",
        std::mem::size_of::<rinch_dom::Node>(),
        kb(peak),
        kb(after),
        kb(again),
        kb(pinned),
    );
    drop(doc);
}

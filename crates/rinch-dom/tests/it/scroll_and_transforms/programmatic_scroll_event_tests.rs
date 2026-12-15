//! A programmatic scroll fires the box's `onscroll`, as a browser fires
//! `scroll` whatever moved the box (review of #3209): a `scrollTop` /
//! `scrollLeft` / `scrollTo` write that moves it queues one event
//! (`NodeTree::queue_scroll_event`, drained by the runtime with layout's
//! clamps), and a write that moves nothing queues none, so a handler that
//! writes back the offset it was told cannot loop. The scroll into view's
//! half is in `rinch/src/app/tests/scroll_into_view_event_tests.rs`.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId, ScrollBehavior};
use rinch_dom::RinchDocument;

/// A 100x100 scroller over 500x500 of content, laid out.
fn scroller(style: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        &format!("width: 100px; height: 100px; overflow: auto; {style}"),
    );
    doc.append_child(body, s);
    let content = doc.create_element("div");
    doc.set_attribute(content, "style", "width: 500px; height: 500px");
    doc.append_child(s, content);
    doc.resolve_layout(800.0, 600.0);
    assert!(doc.drain_scroll_clamps().is_empty(), "nothing moved yet");
    (doc, s)
}

#[test]
fn a_scroll_top_write_that_moves_the_box_fires_once() {
    let (mut doc, s) = scroller("");
    doc.set_scroll_top(s, 120.0);
    assert_eq!(doc.drain_scroll_clamps(), vec![(s, 120.0)]);
    // Two writes before the drain: one event, at the last offset.
    doc.set_scroll_top(s, 130.0);
    doc.set_scroll_top(s, 140.0);
    assert_eq!(doc.drain_scroll_clamps(), vec![(s, 140.0)]);
    // The layout that follows clamps nothing: no second event.
    doc.resolve_layout(800.0, 600.0);
    assert!(doc.drain_scroll_clamps().is_empty());
}

#[test]
fn a_write_that_moves_nothing_fires_nothing() {
    let (mut doc, s) = scroller("");
    doc.set_scroll_top(s, 0.0);
    doc.set_scroll_left(s, 0.0);
    assert!(doc.drain_scroll_clamps().is_empty(), "already at 0");
    doc.set_scroll_top(s, 50.0);
    doc.drain_scroll_clamps();
    // A handler writing back the offset its event carried.
    doc.set_scroll_top(s, 50.0);
    assert!(doc.drain_scroll_clamps().is_empty(), "no loop");
}

#[test]
fn a_horizontal_write_and_scroll_to_fire_too() {
    let (mut doc, s) = scroller("");
    doc.set_scroll_left(s, 30.0);
    // The queue carries the vertical offset; the runtime reads both axes
    // off the box when it fires.
    assert_eq!(doc.drain_scroll_clamps(), vec![(s, 0.0)]);
    assert_eq!(doc.scroll_left(s), 30.0);
    doc.scroll_to_with(s, Some(40.0), Some(60.0), ScrollBehavior::Instant);
    assert_eq!(doc.drain_scroll_clamps(), vec![(s, 60.0)]);
}

#[test]
fn a_smooth_write_fires_when_it_lands() {
    let (mut doc, s) = scroller("scroll-behavior: smooth");
    doc.resolve_layout(800.0, 600.0);
    doc.set_scroll_top(s, 200.0);
    // Not moved yet: the animator moves it, firing as it goes.
    assert_eq!(doc.scroll_top(s), 0.0);
    assert!(doc.drain_scroll_clamps().is_empty());
    // A host with no animator lands it at once, which fires.
    doc.tree.flush_smooth_scroll_requests();
    assert_eq!(doc.scroll_top(s), 200.0);
    assert_eq!(doc.drain_scroll_clamps(), vec![(s, 200.0)]);
    // A request that lands where the box is fires nothing.
    doc.set_scroll_top(s, 200.0);
    doc.tree.flush_smooth_scroll_requests();
    assert!(doc.drain_scroll_clamps().is_empty());
}

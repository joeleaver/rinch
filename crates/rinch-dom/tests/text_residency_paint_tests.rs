//! Text out of view (`rinch_dom::text_residency`) against what paint draws.
//! Residency keeps what paint reads and evicts what it stopped reading, so it
//! cannot disagree with paint about what is seen: whatever paint applies (a
//! sticky offset, a one-axis clip, a transform), a root paint draws frame
//! after frame is never evicted between those frames, and so never shaped
//! again on the spot by the next one. A root paint culls is not kept.
//!
//! Each frame is driven the way the desktop loop drives it: scroll, layout,
//! paint with the software painter, settle residency.
#![cfg(feature = "software-renderer")]

#[path = "support/text_residency.rs"]
mod support;

use peniko::kurbo::Rect;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::perf::Counter;
use rinch_dom::text_residency::{EVICT_AFTER, evicted_count};
use std::collections::BTreeSet;
use support::*;

/// One frame at scroll offset `top` of `#sc`: layout, paint, settle. Calls
/// `check` after the layout, after the paint and after the settle.
fn frame(doc: &mut RinchDocument, top: f64, check: impl FnMut(&RinchDocument, &str)) {
    scroll_to(doc, top);
    frame_with(doc, check);
}

/// A sticky paragraph at the top of a long scroller stays on screen however
/// far the scroller is scrolled, so it is never evicted, and paint never has
/// to shape it again. The rest of the scroller is blocks without text, so the
/// document's counters are the sticky paragraph's own.
#[test]
fn a_sticky_root_on_screen_is_never_evicted_while_scrolling() {
    let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa ".repeat(3);
    let mut doc = mount(
        "#st { position: sticky; top: 0; background: white; } \
         .gap { height: 400px; }",
        &format!(
            "<div id=\"sc\"><p id=\"st\">{text}</p>{}</div>",
            "<div class=\"gap\"></div>".repeat(20)
        ),
    );
    let st = id(&doc, "#st");
    assert!(resident(&doc, st));
    for f in 1..=30 {
        let top = f as f64 * 70.0;
        frame(&mut doc, top, |doc, when| {
            assert!(
                resident(doc, st),
                "the sticky paragraph was evicted {when}, frame {f} (scrolled {top}px)"
            );
        });
    }
    let sc = id(&doc, "#sc");
    assert!(
        doc.tree.get(sc).unwrap().scroll_offset.1 >= 2000.0,
        "the scroller really scrolled past two views of the window"
    );
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsEvicted), 0);
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsRestored), 0);
}

/// A page painted once, then left alone: the one frame is enough to drop
/// the text it did not draw, and what it drew is kept. Frames may not come
/// again for a long time, so the text below the scroller's view must not
/// wait for them.
#[test]
fn one_painted_frame_drops_the_text_it_did_not_draw() {
    let mut doc = mount("", &paragraphs(400));
    frame_with(&mut doc, |_, _| {});
    assert!(resident(&doc, id(&doc, "#p0")), "drawn: kept");
    assert!(
        evicted_count(&doc.tree) > 380,
        "evicted after one frame: {}",
        evicted_count(&doc.tree)
    );
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsRestored), 0);
    // A paragraph appended below the view after that frame's pass is shaped
    // by the next layout; the next frame, which does not draw it, drops it.
    let sc = NodeId(id(&doc, "#sc"));
    let p = doc.create_element("p");
    doc.set_attribute(p, "id", "late");
    let t = doc.create_text(&words(7));
    doc.append_child(p, t);
    doc.append_child(sc, p);
    doc.resolve_layout(VW, VH);
    let late = id(&doc, "#late");
    assert!(resident(&doc, late), "shaped by layout");
    frame_with(&mut doc, |_, _| {});
    assert!(
        !resident(&doc, late),
        "not drawn by the frame after: evicted"
    );
}

/// The IFC roots whose glyphs are here.
fn resident_set(doc: &RinchDocument) -> BTreeSet<RawNodeId> {
    doc.tree
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.text_layout
                .as_ref()
                .is_some_and(|l| l.layout.is_resident())
        })
        .map(|(id, _)| id)
        .collect()
}

/// Scrolling a long scroller of plain paragraphs down, then back up: what
/// scrolls out is evicted and what scrolls back in is shaped again by the
/// paint that draws it, but no root paint shaped is evicted again within
/// [`EVICT_AFTER`] frames — the pass never undoes paint's work.
#[test]
fn a_root_paint_shapes_again_is_not_evicted_while_it_is_drawn() {
    let mut doc = mount("", &paragraphs(400));
    settle(&mut doc);
    assert!(evicted_count(&doc.tree) > 300, "far paragraphs are evicted");
    let tops = (0..=40)
        .map(|f| f as f64 * 150.0)
        .chain((0..40).rev().map(|f| f as f64 * 150.0));
    // The roots paint shaped again in each of the last frames.
    let mut shaped_by_paint: Vec<BTreeSet<RawNodeId>> = Vec::new();
    for top in tops {
        scroll_to(&mut doc, top);
        doc.resolve_layout(VW, VH);
        let before = resident_set(&doc);
        paint(&mut doc);
        let painted = resident_set(&doc);
        doc.settle_text_residency();
        let after = resident_set(&doc);
        let evicted: BTreeSet<_> = painted.difference(&after).collect();
        shaped_by_paint.push(painted.difference(&before).copied().collect());
        for (back, shaped) in shaped_by_paint.iter().rev().take(EVICT_AFTER).enumerate() {
            let undone: Vec<_> = shaped.iter().filter(|r| evicted.contains(r)).collect();
            assert!(
                undone.is_empty(),
                "at scroll {top}, the pass evicted {undone:?}, which paint shaped {back} frames ago"
            );
        }
    }
    // The scroll really moved roots both ways.
    assert!(doc.tree.perf.get(Counter::TextLayoutsEvicted) > 300);
    assert!(doc.tree.perf.get(Counter::TextLayoutsRestored) > 0);
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// Frames of `#sc` held near `top` (alternating `top` and `top + 1`, so
/// every frame scrolls and repaints): after a few frames to settle, paint
/// never shapes a root again on the spot and the pass evicts nothing, frame
/// after frame. Each root of `on_screen` is drawn by paint: it stays
/// resident.
fn assert_steady(doc: &mut RinchDocument, top: f64, on_screen: &[&str]) {
    const FRAMES: usize = 20;
    for f in 0..=2 * EVICT_AFTER {
        frame(doc, top + (f % 2) as f64, |_, _| {});
    }
    let restored = doc.tree.perf.get(Counter::TextLayoutsRestored);
    let evicted = doc.tree.perf.get(Counter::TextLayoutsEvicted);
    for f in 0..FRAMES {
        frame(doc, top + (f % 2) as f64, |_, _| {});
        assert_eq!(
            doc.tree.perf.get(Counter::TextLayoutsRestored) - restored,
            0,
            "paint shaped an evicted root again at steady frame {f}"
        );
        assert_eq!(
            doc.tree.perf.get(Counter::TextLayoutsEvicted) - evicted,
            0,
            "the pass evicted a root paint draws, at steady frame {f}"
        );
    }
    for sel in on_screen {
        assert!(resident(doc, id(doc, sel)), "{sel} is on screen and shaped");
    }
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

/// #535's one-axis clip: `#cl` clips only horizontally, so its paragraphs
/// overflow it downwards into the scroller's view while `#cl` itself is
/// scrolled 1000px out of it. Paint draws them every frame; residency must
/// not evict them every frame (it did when it measured them against `#cl`'s
/// box on both axes). A far paragraph is evicted, so eviction is at work.
#[test]
fn text_overflowing_a_one_axis_clip_into_view_stays_resident() {
    let html: String = (0..120)
        .map(|i| format!("<p id=\"q{i}\">{}</p>", words(i)))
        .collect();
    let mut doc = mount(
        "#cl { overflow-x: clip; height: 20px; } .gap { height: 9000px; }",
        &format!("<div id=\"sc\"><div id=\"cl\">{html}</div><div class=\"gap\"></div></div>"),
    );
    // The paragraphs at 1010..1190px of the scroller's content.
    let in_view: Vec<String> = (0..120)
        .filter(|i| {
            let n = doc.tree.get(id(&doc, &format!("#q{i}"))).unwrap();
            let (y, h) = (n.layout.y as f64, n.layout.height as f64);
            y < 1190.0 && y + h > 1010.0
        })
        .map(|i| format!("#q{i}"))
        .collect();
    assert!(in_view.len() >= 3, "{in_view:?}");
    let refs: Vec<&str> = in_view.iter().map(String::as_str).collect();
    assert_steady(&mut doc, 1000.0, &refs);
    assert!(
        !resident(&doc, id(&doc, "#q110")),
        "a far paragraph is evicted"
    );
}

/// A transformed ancestor brings paragraphs laid out 3000px down the
/// scroller up into its view: paint draws them where the transform puts
/// them, and they stay resident; one the transform leaves far is evicted.
#[test]
fn text_a_transform_moves_into_view_stays_resident() {
    let html: String = (0..120)
        .map(|i| format!("<p id=\"t{i}\">{}</p>", words(i)))
        .collect();
    let mut doc = mount(
        ".gap { height: 3000px; } #tf { transform: translateY(-3000px); }",
        &format!(
            "<div id=\"sc\"><div class=\"gap\"></div><div id=\"tf\">{html}</div>\
             <div class=\"gap\"></div></div>"
        ),
    );
    assert_steady(&mut doc, 0.0, &["#t0", "#t1"]);
    assert!(
        !resident(&doc, id(&doc, "#t110")),
        "a far paragraph is evicted"
    );
}

/// A partial frame repainting `damage`, then the settle after it.
fn partial_frame(doc: &mut RinchDocument, damage: Rect) {
    doc.resolve_layout(VW, VH);
    rinch_dom::paint::set_dirty_rects(Some(&[damage]));
    paint(doc);
    rinch_dom::paint::set_dirty_region(None);
    doc.settle_text_residency();
}

/// Partial frames: one whose damage leaves a root's text alone says nothing
/// about it, however many go by (a caret blinking elsewhere must not evict
/// the page); one whose damage holds all of where the root was drawn, and
/// which does not reach it, means it left the view.
#[test]
fn only_a_partial_frame_that_repaints_a_root_can_evict_it() {
    let mut doc = mount("", &paragraphs(400));
    settle(&mut doc);
    // `p0`, and `p1`, the paragraph the scroller's bottom edge cuts: paint
    // draws only its part inside the scroller, which a damage of the
    // scroller's box holds.
    let p0 = id(&doc, "#p0");
    let p1 = (1..20)
        .map(|i| id(&doc, &format!("#p{i}")))
        .find(|&p| {
            let l = &doc.tree.get(p).unwrap().layout;
            l.y < 200.0 && l.y + l.height > 200.0
        })
        .expect("a paragraph crossing the scroller's bottom edge");
    assert!(resident(&doc, p0) && resident(&doc, p1));
    // Damage in the window's corner, outside the scroller.
    let corner = Rect::new(410.0, 280.0, 420.0, 300.0);
    for f in 0..4 * EVICT_AFTER {
        partial_frame(&mut doc, corner);
        assert!(
            resident(&doc, p0) && resident(&doc, p1),
            "a frame repainting only the corner evicted text it did not repaint, frame {f}"
        );
    }
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsRestored), 0);
    // Damage over the scroller, which scrolls `p0` and `p1` out of it.
    let scroller = Rect::new(0.0, 0.0, 400.0, 200.0);
    scroll_to(&mut doc, 1500.0);
    for _ in 0..=EVICT_AFTER {
        partial_frame(&mut doc, scroller);
    }
    assert!(
        !resident(&doc, p0) && !resident(&doc, p1),
        "frames repainting the scroller evict what scrolled out of it"
    );
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

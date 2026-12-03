//! Text out of view (`rinch_dom::text_residency`) where paint shows text
//! without walking to it, or walks to it to draw it somewhere other than the
//! frame. Residency keeps what paint reads; these are the paths where what
//! paint reads and what is on screen part:
//!
//! - **A kept filter raster** (`filter: blur()`, #2719): a frame that reuses
//!   it draws the kept image and does not walk the box's subtree, yet the text
//!   in it is on screen. Reusing the raster counts as reading every IFC root
//!   drawn into it, where it was drawn.
//! - **The raster itself** is painted with the window and the clips grown by
//!   the blur's reach; where its text is seen is still where the frame's
//!   window and clips let it be.
//! - **A drag ghost** (`paint_subtree`) draws a subtree into a scene of its
//!   own, at its own origin: that read says nothing about where on the frame
//!   the text is.
//!
//! Each frame is driven the way the desktop loop drives it: layout, the
//! change lists drained, paint with the software painter, settle residency.
#![cfg(feature = "software-renderer")]

#[path = "support/text_residency.rs"]
mod support;

use peniko::Brush;
use peniko::kurbo::Rect;
use rinch_core::dom::{DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::Counter;
use rinch_dom::text_residency::EVICT_AFTER;
use support::*;

/// One frame as the shell paints it: layout, the change lists drained (which
/// drops a kept raster a change inside its box made stale), paint of
/// `damage` (`None`: the whole window), settle.
fn frame(doc: &mut RinchDocument, damage: Option<Rect>) {
    doc.resolve_layout(VW, VH);
    doc.tree.consume_paint_dirty();
    rinch_dom::paint::set_dirty_region(damage);
    paint(doc);
    rinch_dom::paint::set_dirty_region(None);
    doc.settle_text_residency();
}

/// Two paragraphs in a blurred box at the top of the window.
const BLURRED: &str = "<div id=\"blur\" style=\"filter: blur(2px)\">\
     <p id=\"a\">alpha beta gamma delta epsilon</p>\
     <p id=\"b\">zeta eta theta iota kappa</p></div>";

/// Append an empty block to `#blur`: a change inside the box, so the next
/// frame rasterises it again, and draws its paragraphs again.
fn touch(doc: &mut RinchDocument) {
    let blur = NodeId(id(doc, "#blur"));
    let d = doc.create_element("div");
    doc.append_child(blur, d);
}

/// The text in a blurred box stays resident over many frames while the
/// frames reuse the box's kept raster, and is not shaped again when a change
/// inside the box makes the next frame rasterise it again. Before a reused
/// raster counted as a read, both paragraphs were evicted [`EVICT_AFTER`]
/// frames in, and every change inside the box shaped them again.
#[test]
fn text_in_a_kept_filter_raster_stays_resident() {
    let mut doc = mount("", BLURRED);
    let (a, b) = (id(&doc, "#a"), id(&doc, "#b"));
    doc.tree.perf.reset();
    for f in 1..=20 {
        if f % 5 == 0 {
            touch(&mut doc);
        }
        frame(&mut doc, None);
        assert!(
            resident(&doc, a) && resident(&doc, b),
            "the blurred box's text was evicted, frame {f}"
        );
    }
    let perf = &doc.tree.perf;
    assert!(
        perf.get(Counter::FilterCacheHits) >= 12,
        "the frames reused the kept raster: {} hits",
        perf.get(Counter::FilterCacheHits)
    );
    assert!(
        perf.get(Counter::FilterRasters) >= 4,
        "the changes rasterised the box again: {} rasters",
        perf.get(Counter::FilterRasters)
    );
    assert_eq!(perf.get(Counter::TextLayoutsEvicted), 0);
    assert_eq!(perf.get(Counter::TextLayoutsRestored), 0);
}

/// A reused raster keeps its text only while paint reaches the box: once the
/// box is scrolled out of view, its text goes like any other.
#[test]
fn text_in_a_kept_filter_raster_goes_once_the_box_is_out_of_view() {
    let mut doc = mount(
        ".gap { height: 1200px; }",
        &format!("<div id=\"sc\">{BLURRED}<div class=\"gap\"></div></div>"),
    );
    let (a, b) = (id(&doc, "#a"), id(&doc, "#b"));
    for _ in 0..=EVICT_AFTER {
        frame(&mut doc, None);
    }
    assert!(resident(&doc, a) && resident(&doc, b));
    scroll_to(&mut doc, 800.0);
    for _ in 0..=EVICT_AFTER {
        frame(&mut doc, None);
    }
    assert!(
        !resident(&doc, a) && !resident(&doc, b),
        "scrolled out of view: evicted"
    );
}

/// Partial frames over a blurred box reuse its raster: they count as reading
/// its text, where the raster drew it, so they do not evict it however many
/// go by. Frames whose damage is elsewhere say nothing about it.
#[test]
fn partial_frames_reusing_a_raster_keep_its_text() {
    let mut doc = mount("", BLURRED);
    let (a, b) = (id(&doc, "#a"), id(&doc, "#b"));
    frame(&mut doc, None);
    doc.tree.perf.reset();
    let over_the_box = Rect::new(0.0, 0.0, VW as f64, 60.0);
    let corner = Rect::new(400.0, 280.0, VW as f64, VH as f64);
    for f in 0..4 * EVICT_AFTER {
        let damage = if f % 2 == 0 { over_the_box } else { corner };
        frame(&mut doc, Some(damage));
        assert!(
            resident(&doc, a) && resident(&doc, b),
            "a partial frame evicted the blurred box's text, frame {f}"
        );
    }
    assert!(doc.tree.perf.get(Counter::FilterCacheHits) > 0);
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsRestored), 0);
}

/// The raster is painted with the window and clips grown by the blur's
/// reach, but where its text is seen is where the frame's clips let it be:
/// a paragraph in a blurred box that the scroller's bottom edge cuts is
/// recorded as drawn inside the scroller, so frames repainting the scroller
/// evict it once it is scrolled out. Recorded with the grown clip, no damage
/// of the scroller's box held it, and only a full frame could ever age it.
#[test]
fn text_a_raster_draws_is_recorded_where_the_frame_shows_it() {
    let mut doc = mount(
        ".top { height: 190px; } .gap { height: 1200px; } \
         #blur { filter: blur(4px); }",
        "<div id=\"sc\"><div class=\"top\"></div>\
         <div id=\"blur\"><p id=\"cut\">alpha beta gamma delta epsilon zeta</p></div>\
         <div class=\"gap\"></div></div>",
    );
    let cut = id(&doc, "#cut");
    frame(&mut doc, None);
    let r = rinch_dom::paint::painted_border_box(&doc.tree, cut, 1.0);
    assert!(
        r.y0 < 200.0 && r.y1 > 200.0,
        "the paragraph crosses the scroller's bottom edge: {r:?}"
    );
    let scroller = Rect::new(0.0, 0.0, 400.0, 200.0);
    scroll_to(&mut doc, 800.0);
    for _ in 0..=EVICT_AFTER {
        frame(&mut doc, Some(scroller));
    }
    assert!(
        !resident(&doc, cut),
        "frames repainting the scroller evict what scrolled out of it"
    );
}

/// The same for a backdrop, which paints its backdrop root again from the
/// root down, so without the clips of the boxes around that root: a
/// paragraph the scroller's bottom edge cuts, in a translucent box (the
/// backdrop root) under a backdrop-blurred box, is recorded as drawn inside
/// the scroller.
#[test]
fn text_a_backdrop_paints_again_is_recorded_where_the_frame_shows_it() {
    let mut doc = mount(
        ".top { height: 190px; } .gap { height: 1200px; } \
         #root { position: relative; opacity: 0.99; } \
         #glass { position: absolute; left: 0; top: 0; width: 300px; height: 40px; \
                  backdrop-filter: blur(3px); }",
        "<div id=\"sc\"><div class=\"top\"></div><div id=\"root\">\
         <p id=\"cut\">alpha beta gamma delta epsilon zeta</p><div id=\"glass\"></div>\
         </div><div class=\"gap\"></div></div>",
    );
    let cut = id(&doc, "#cut");
    doc.tree.perf.reset();
    frame(&mut doc, None);
    assert!(
        doc.tree.perf.get(Counter::BackdropRasters) > 0,
        "a backdrop"
    );
    let r = rinch_dom::paint::painted_border_box(&doc.tree, cut, 1.0);
    assert!(r.y0 < 200.0 && r.y1 > 200.0, "cut by the edge: {r:?}");
    let scroller = Rect::new(0.0, 0.0, 400.0, 200.0);
    scroll_to(&mut doc, 800.0);
    for _ in 0..=EVICT_AFTER {
        frame(&mut doc, Some(scroller));
    }
    assert!(
        !resident(&doc, cut),
        "frames repainting the scroller evict what scrolled out of it"
    );
}

/// A blurred box inside a blurred box: a change in the outer box only
/// rasterises it again and reuses the inner raster inside it, so the inner
/// box's text is read into the outer raster by that reuse, and the frames
/// that reuse the outer raster after keep it.
#[test]
fn text_in_a_raster_reused_inside_another_stays_resident() {
    let mut doc = mount(
        "",
        "<div id=\"outer\" style=\"filter: blur(1px)\"><div id=\"blur\" \
         style=\"filter: blur(2px)\"><p id=\"a\">alpha beta gamma delta</p></div></div>",
    );
    let a = id(&doc, "#a");
    let outer = NodeId(id(&doc, "#outer"));
    doc.tree.perf.reset();
    for f in 1..=20 {
        if f % 5 == 0 {
            let d = doc.create_element("div");
            doc.append_child(outer, d);
        }
        frame(&mut doc, None);
        assert!(
            resident(&doc, a),
            "the inner box's text was evicted, frame {f}"
        );
    }
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsEvicted), 0);
}

/// A drag ghost paints a subtree at its own origin. That read keeps the
/// text, but it is not a draw on the frame: partial frames repainting the
/// window's corner where the ghost put it do not evict a paragraph that is
/// still on screen elsewhere.
#[test]
fn a_drag_ghost_does_not_say_where_the_text_is_on_screen() {
    let html: String = (0..12)
        .map(|i| format!("<p id=\"p{i}\">alpha beta gamma</p>"))
        .collect();
    let mut doc = mount("", &format!("<div id=\"sc\">{html}</div>"));
    for _ in 0..=EVICT_AFTER {
        frame(&mut doc, None);
    }
    // A paragraph on screen, further down than its own height: the ghost
    // draws it at the top of its scene, which is not where it is.
    let p = id(&doc, "#p4");
    let r = rinch_dom::paint::painted_border_box(&doc.tree, p, 1.0);
    let h = r.height();
    assert!(r.y0 > h + 10.0 && r.y1 < 200.0, "on screen: {r:?}");
    assert!(resident(&doc, p));
    // A frame that does not reach it, then the ghost: the ghost's read is the
    // paragraph's latest.
    let corner = Rect::new(400.0, 280.0, VW as f64, VH as f64);
    frame(&mut doc, Some(corner));
    let mut ghost = TinySkiaPainter::new(400, h.ceil() as u32 + 8);
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_subtree(
        &doc.tree,
        &mut ghost,
        p,
        1.0,
        &mut doc.font_cx,
        &mut layout_cx,
    );
    // Frames repainting the top of the window, where the ghost drew it.
    let top = Rect::new(0.0, 0.0, 400.0, h + 6.0);
    for f in 0..2 * EVICT_AFTER {
        frame(&mut doc, Some(top));
        assert!(
            resident(&doc, p),
            "a frame repainting where the ghost drew the paragraph evicted it, frame {f}"
        );
    }
    assert_eq!(doc.tree.perf.get(Counter::TextLayoutsRestored), 0);
}

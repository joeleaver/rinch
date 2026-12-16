//! What measuring an inline element's fragments costs when it holds many
//! boxes (#3850): a span with a background around a paragraph of padded
//! pills, each frame asserted whole (`support/perf_expect.rs`, #877's
//! contract).
//!
//! The wrapper's fragment on each line takes in the pills' edge boxes there
//! (`paint::text::backgrounds::boxes_held`, #3838). Each line read every box
//! the wrapper held and kept its own, so the reads were its lines times its
//! boxes; they are now the boxes, met once each in line order
//! (`inline_held_box_visits`).

use crate::perf_regression_scenarios::{doc_with, el, text};
use crate::support::perf_expect::expect;
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::Counter::*;

const VP: (f32, f32) = (400.0, 300.0);

/// A paragraph of `pills` padded spans in one span with a background,
/// wrapped over many lines, laid out twice, painted once and its counters
/// zeroed.
fn wrapped_pills(pills: usize) -> RinchDocument {
    let mut doc = doc_with(
        ".p { width: 380px; font-size: 14px; line-height: 18px; } \
         .w { background: rgb(0, 128, 0); } \
         .pill { padding: 2px 3px; }",
    );
    let body = doc.body();
    let p = el(&mut doc, body, "div", "p");
    let w = el(&mut doc, p, "span", "w");
    for _ in 0..pills {
        text(&mut doc, w, "lorem ipsum ");
        let s = el(&mut doc, w, "span", "pill");
        text(&mut doc, s, "pill");
    }
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    paint(&mut doc);
    doc.tree.consume_paint_dirty();
    doc.tree.perf.reset();
    doc
}

fn paint(doc: &mut RinchDocument) {
    let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        VP,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    );
    doc.settle_text_residency();
}

/// A full repaint of the paragraph with nothing changed: the wrapper's
/// fragments are measured by paint's prune and its draw, one per line, each
/// line taking in its pills' edge boxes. The held-box reads grow with the
/// pills, not with the pills times the lines.
#[test]
fn a_span_around_many_pills_reads_each_held_box_once_per_walk() {
    // `culled`: the 80-pill paragraph runs past the window (#2314).
    for (pills, line_visits, held_visits, culled) in [(40, 39, 3120, 0), (80, 81, 12960, 6)] {
        let mut doc = wrapped_pills(pills);
        paint(&mut doc);
        let s = doc.tree.perf.end_frame();
        expect(
            &format!("a repaint of a span around {pills} pills"),
            &s,
            &[
                (InlineSpanLineVisits, line_visits),
                (InlineHeldBoxVisits, held_visits),
                (PaintNodesVisited, 2),
                (StackingOrderBuilds, 1),
                (TextLinesCulled, culled),
            ],
        );
    }
}

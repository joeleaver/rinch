//! Text far from view (`rinch_dom::text_residency`) against what paint
//! draws: a root the residency pass evicts is one paint does not draw, so
//! over frames of scrolling, painting the frame never has to shape an
//! evicted root again on the spot, and the pass never evicts a root paint
//! just drew.
//!
//! Each frame is driven the way the desktop loop drives it: scroll, layout
//! (which settles residency), paint with the software painter, settle
//! residency again.
#![cfg(feature = "software-renderer")]

use peniko::Brush;
use rinch_core::dom::{DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::Counter;
use rinch_dom::text_residency::evicted_count;

const FACE: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const VW: f32 = 420.0;
const VH: f32 = 300.0;

/// A document in a 420x300 window whose body holds `html`, with the probe
/// face registered and `css` loaded.
fn mount(css: &str, html: &str) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    doc.load_css(&format!(
        "body {{ margin: 0; }} #sc {{ height: 200px; width: 400px; overflow: auto; }} \
         p {{ margin: 0 0 8px; font: 14px/18px ProbeFace; }} {css}"
    ));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(VW, VH);
    doc
}

fn id(doc: &RinchDocument, selector: &str) -> RawNodeId {
    doc.query_selector(selector).expect(selector).0
}

fn resident(doc: &RinchDocument, root: RawNodeId) -> bool {
    doc.tree
        .get(root)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .layout
        .is_resident()
}

fn paint(doc: &mut RinchDocument) {
    let mut painter = TinySkiaPainter::new(VW as u32, VH as u32);
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (VW, VH),
        &mut doc.font_cx,
        &mut layout_cx,
    );
}

/// One frame at scroll offset `top` of `#sc`: layout, paint, settle. Calls
/// `check` after the layout, after the paint and after the settle.
fn frame(doc: &mut RinchDocument, top: f64, mut check: impl FnMut(&RinchDocument, &str)) {
    let sc = NodeId(id(doc, "#sc"));
    doc.set_scroll_top(sc, top);
    doc.resolve_layout(VW, VH);
    check(doc, "after layout");
    paint(doc);
    check(doc, "after paint");
    doc.settle_text_residency();
    check(doc, "after the settle that follows paint");
}

/// A sticky paragraph at the top of a long scroller stays on screen however
/// far the scroller is scrolled, so it is never evicted: not by the pass
/// after layout, not by the one after paint, and paint never has to shape it
/// again. The rest of the scroller is blocks without text, so the document's
/// counters are the sticky paragraph's own.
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

/// The text of paragraph `i`: long enough to wrap in the 400px scroller.
fn words(i: usize) -> String {
    let w = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    ];
    (0..30 + i % 17)
        .map(|k| w[(i * 7 + k * 3) % w.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Scrolling down a long scroller of plain paragraphs, then back up: the
/// pass evicts what scrolled far away and shapes again what comes near, all
/// before paint, so paint never meets an evicted root (it shapes none on the
/// spot) and the pass after paint evicts nothing paint drew.
#[test]
fn paint_never_meets_an_evicted_root_while_scrolling() {
    let html: String = (0..400)
        .map(|i| format!("<p id=\"p{i}\">{}</p>", words(i)))
        .collect();
    let mut doc = mount("", &format!("<div id=\"sc\">{html}</div>"));
    assert!(
        evicted_count(&doc.tree) > 300,
        "far paragraphs start evicted"
    );
    let tops = (0..=40)
        .map(|f| f as f64 * 150.0)
        .chain((0..40).rev().map(|f| f as f64 * 150.0));
    let mut painted = 0;
    for top in tops {
        let sc = NodeId(id(&doc, "#sc"));
        doc.set_scroll_top(sc, top);
        doc.resolve_layout(VW, VH);
        let restored = doc.tree.perf.get(Counter::TextLayoutsRestored);
        let evicted = evicted_count(&doc.tree);
        paint(&mut doc);
        assert_eq!(
            doc.tree.perf.get(Counter::TextLayoutsRestored),
            restored,
            "paint shaped an evicted root again at scroll {top}"
        );
        assert_eq!(evicted_count(&doc.tree), evicted);
        let before = doc.tree.perf.get(Counter::TextLayoutsEvicted);
        doc.settle_text_residency();
        assert_eq!(
            doc.tree.perf.get(Counter::TextLayoutsEvicted),
            before,
            "the pass after paint evicted a root at scroll {top}"
        );
        painted += 1;
    }
    assert!(painted > 60);
    // The scroll really moved roots both ways.
    assert!(doc.tree.perf.get(Counter::TextLayoutsEvicted) > 0);
    assert!(doc.tree.perf.get(Counter::TextLayoutsRestored) > 0);
    assert_eq!(doc.tree.perf.get(Counter::TextRestoreMismatches), 0);
}

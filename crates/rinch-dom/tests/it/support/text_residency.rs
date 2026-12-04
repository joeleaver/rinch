//! Shared by the text residency tests (`rinch_dom::text_residency`): a
//! document of paragraphs in a scroller, set in the bundled Inter, and frames
//! driven the way the desktop loop drives them — layout, paint with the
//! software painter, settle residency. Residency evicts what paint stopped
//! drawing, so a test that wants roots evicted paints frames.
#![allow(dead_code)]

use peniko::Brush;
use rinch_core::dom::{DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

pub const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
pub const VW: f32 = 420.0;
pub const VH: f32 = 300.0;

/// Register `face` as family `family` on `doc`'s fonts.
pub fn register(doc: &mut RinchDocument, face: &'static [u8], family: &'static str) {
    use parley::fontique::{Blob, FontInfoOverride};
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(face)),
        Some(FontInfoOverride {
            family_name: Some(family),
            ..Default::default()
        }),
    );
}

/// The text of paragraph `i`: long enough to wrap in the 400px scroller.
pub fn words(i: usize) -> String {
    let w = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
    ];
    (0..30 + i % 17)
        .map(|k| w[(i * 7 + k * 3) % w.len()])
        .collect::<Vec<_>>()
        .join(" ")
}

/// A document in a 420x300 window whose body holds `html`, with `FACE`
/// registered as `ProbeFace`, a 200x400 scroller `#sc`, paragraphs set in
/// `families`, and `css` loaded; laid out, not painted.
pub fn mount_in(families: &str, css: &str, html: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    register(&mut doc, FACE, "ProbeFace");
    doc.load_css(&format!(
        "body {{ margin: 0; }} #sc {{ height: 200px; width: 400px; overflow: auto; }} \
         p {{ margin: 0 0 8px; font: 14px/18px {families}; }} {css}"
    ));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(VW, VH);
    doc
}

/// [`mount_in`] with the paragraphs set in `ProbeFace`.
pub fn mount(css: &str, html: &str) -> RinchDocument {
    mount_in("ProbeFace", css, html)
}

/// `n` paragraphs `p0`.. of [`words`] in `#sc`.
pub fn paragraphs(n: usize) -> String {
    let html: String = (0..n)
        .map(|i| format!("<p id=\"p{i}\">{}</p>", words(i)))
        .collect();
    format!("<div id=\"sc\">{html}</div>")
}

pub fn id(doc: &RinchDocument, selector: &str) -> RawNodeId {
    doc.query_selector(selector).expect(selector).0
}

/// Whether IFC root `root`'s glyphs are here.
pub fn resident(doc: &RinchDocument, root: RawNodeId) -> bool {
    doc.tree
        .get(root)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .layout
        .is_resident()
}

/// How many IFC roots have their glyphs here.
pub fn residents(doc: &RinchDocument) -> usize {
    doc.tree
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.text_layout
                .as_ref()
                .is_some_and(|l| l.layout.is_resident())
        })
        .count()
}

/// Paint the whole window with the software painter.
pub fn paint(doc: &mut RinchDocument) {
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

/// One frame: layout, paint, settle residency. Calls `check` after each.
pub fn frame_with(doc: &mut RinchDocument, mut check: impl FnMut(&RinchDocument, &str)) {
    doc.resolve_layout(VW, VH);
    check(doc, "after layout");
    paint(doc);
    check(doc, "after paint");
    doc.settle_text_residency();
    check(doc, "after the settle that follows paint");
}

/// Enough frames, nothing moving, for every root paint does not draw to be
/// evicted.
pub fn settle(doc: &mut RinchDocument) {
    for _ in 0..=rinch_dom::text_residency::EVICT_AFTER {
        frame_with(doc, |_, _| {});
    }
}

/// Scroll `#sc` to `top`.
pub fn scroll_to(doc: &mut RinchDocument, top: f64) {
    let sc = NodeId(id(doc, "#sc"));
    doc.set_scroll_top(sc, top);
}

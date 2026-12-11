//! The pixel-diff oracle's shared fixtures: a document with the pinned faces,
//! full and partial paints the way the shell makes them, the reference
//! painter, and the byte-for-byte comparison. Used by
//! `skia_painter_oracle_tests` and `skia_painter_damage_oracle_tests`.

use peniko::Brush;
use peniko::kurbo::{Affine, Rect};
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::paint::painter::{PaintShape, Painter};
use rinch_dom::paint::skia_painter::TinySkiaPainter;

pub(super) const VW: f32 = 600.0;
pub(super) const VH: f32 = 400.0;

pub(super) const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

/// A variable face (a `wght` axis, 300-700), vendored under the OFL (see
/// `SpaceGrotesk-OFL.txt` beside it), so the variation-coords field of the
/// glyph key is pinned on every host rather than only on one that happens to
/// have a variable font installed.
pub(super) const VARIABLE_FACE: &[u8] =
    include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

pub(super) fn doc_with(css: &str, html: &str) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(VARIABLE_FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeVar"),
            ..Default::default()
        }),
    );
    doc.load_css(
        "body { margin: 0; font-family: ProbeFace, sans-serif; font-size: 14px; \
         line-height: 18px; color: rgb(30, 30, 40); }",
    );
    doc.load_css(css);
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(VW, VH);
    doc.resolve_layout(VW, VH);
    doc
}

pub(super) fn full_paint(doc: &mut RinchDocument, painter: &mut TinySkiaPainter) {
    painter.reset();
    painter.fill_white();
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        painter,
        1.0,
        (VW, VH),
        &mut doc.font_cx,
        &mut layout_cx,
    );
}

/// What `RinchApp::build_pixels` does for a partial frame.
pub(super) fn partial_paint(doc: &mut RinchDocument, painter: &mut TinySkiaPainter, region: Rect) {
    painter.clear_rect_white(
        region.x0 as u32,
        region.y0 as u32,
        region.width() as u32,
        region.height() as u32,
    );
    rinch_dom::paint::set_dirty_region(Some(region));
    painter.push_clip(
        peniko::Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(region),
    );
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        painter,
        1.0,
        (VW, VH),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    painter.pop_layer();
    rinch_dom::paint::set_dirty_region(None);
}

pub(super) fn reference_painter() -> TinySkiaPainter {
    let mut p = TinySkiaPainter::new(VW as u32, VH as u32);
    p.set_reference_mode(true);
    p
}

/// Assert two pixel buffers are identical, naming where they are not.
#[track_caller]
pub(super) fn assert_same(label: &str, reference: &[u8], got: &[u8]) {
    assert_eq!(reference.len(), got.len());
    let mut differing = 0usize;
    let mut first = None;
    let mut max_delta = 0u8;
    for (i, (a, b)) in reference
        .as_chunks::<4>()
        .0
        .iter()
        .zip(got.as_chunks::<4>().0)
        .enumerate()
    {
        if a != b {
            differing += 1;
            first.get_or_insert((i % VW as usize, i / VW as usize, *a, *b));
            for c in 0..4 {
                max_delta = max_delta.max(a[c].abs_diff(b[c]));
            }
        }
    }
    assert_eq!(
        differing, 0,
        "{label}: {differing} pixels differ from the reference painter (max channel \
         delta {max_delta}); first at {first:?} (x, y, reference, cached)"
    );
}

/// The positive control every fixture needs: it painted *something*, so an
/// equality between two blank buffers is not mistaken for agreement.
#[track_caller]
pub(super) fn assert_inked(label: &str, px: &[u8]) {
    let inked = px
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| **p != [255, 255, 255, 255])
        .count();
    assert!(
        inked > 500,
        "{label}: only {inked} non-white pixels painted"
    );
}

/// Paint `doc` with a fresh reference painter and with `painter` twice
/// (cold, then warm), and demand all three agree.
pub(super) fn check(label: &str, doc: &mut RinchDocument, painter: &mut TinySkiaPainter) {
    let mut reference = reference_painter();
    full_paint(doc, &mut reference);
    assert_inked(label, reference.pixels());
    full_paint(doc, painter);
    assert_same(
        &format!("{label} (first paint)"),
        reference.pixels(),
        painter.pixels(),
    );
    full_paint(doc, painter);
    assert_same(
        &format!("{label} (warm)"),
        reference.pixels(),
        painter.pixels(),
    );
}

pub(super) const LOREM: &str = "Sphinx of black quartz, judge my vow — 0123456789 &@%!";

/// What `RinchApp::build_pixels` does for a partial frame over several damage
/// rects: each cleared on its own, the paint culled to them, and one clip —
/// a `Rect` for one rect, their union as a `BezPath` for more.
pub(super) fn partial_paint_rects(
    doc: &mut RinchDocument,
    painter: &mut TinySkiaPainter,
    rects: &[Rect],
) {
    let mut damage = rinch_dom::paint::damage::DamageRegion::new(VW as f64, VH as f64);
    for r in rects {
        damage.add(*r);
    }
    assert!(!damage.is_full(), "fixture: a partial region");
    for r in damage.rects() {
        painter.clear_rect_white(
            r.x0 as u32,
            r.y0 as u32,
            r.width() as u32,
            r.height() as u32,
        );
    }
    rinch_dom::paint::set_dirty_rects(Some(damage.rects()));
    let shape = match damage.rects() {
        [one] => PaintShape::Rect(*one),
        _ => PaintShape::BezPath(damage.clip_path()),
    };
    painter.push_clip(peniko::Fill::NonZero, Affine::IDENTITY, &shape);
    let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        painter,
        1.0,
        (VW, VH),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    painter.pop_layer();
    rinch_dom::paint::set_dirty_region(None);
}

//! #3155: a COLR colour glyph whose paint graph skrifa cannot paint (a
//! cycle, nesting past its depth limit, a paint that does not read) is drawn
//! from its outline, as Chrome draws it, on both painters. The Vello fork
//! unwrapped skrifa's error and panicked; the software painter drew what the
//! traversal reached before the error.
//!
//! The face is `assets/fonts/colr-test/RinchColrTest.ttf` (see
//! `make_colr_font.py`): `cycle` (U+E117) and `cycle_blank` (U+E118) paint a
//! red `box` layer, then themselves. `cycle`'s own outline is that `box`
//! (an 80px square at 100px), `cycle_blank`'s is empty.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

const VW: f32 = 200.0;
const VH: f32 = 140.0;
const FACE: &[u8] = include_bytes!("../../../assets/fonts/colr-test/RinchColrTest.ttf");
const CYCLE: char = '\u{E117}';
const CYCLE_BLANK: char = '\u{E118}';

/// `ch` at 100px in black, in a `div` at (10, 10): the glyph's origin is
/// x = 10, its baseline y = 100.
fn document(ch: char) -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    let registered = doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeColrCycle"),
            ..Default::default()
        }),
    );
    assert_eq!(registered.len(), 1, "one file, one family");
    let body = doc.body();
    let c = doc.create_element("div");
    doc.set_attribute(
        c,
        "style",
        "margin: 10px 0 0 10px; font-size: 100px; line-height: 120px; \
         color: rgb(0, 0, 0); font-family: ProbeColrCycle",
    );
    doc.append_child(body, c);
    let t = doc.create_text(&ch.to_string());
    doc.append_child(c, t);
    doc.resolve_layout(VW, VH);
    doc
}

/// The Vello painter encodes both glyphs into its scene without a panic
/// (the fork's `paint().unwrap()` was reached while the scene was built, so
/// no GPU is needed to see it), as outline glyph runs, with no clip layer
/// left open.
#[test]
fn vello_draws_an_unpaintable_colr_glyph_from_its_outline() {
    use rinch_dom::paint::vello_painter::VelloPainter;
    for ch in [CYCLE, CYCLE_BLANK] {
        let mut doc = document(ch);
        let mut painter = VelloPainter::new();
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(
            &doc.tree,
            &mut painter,
            1.0,
            (VW, VH),
            &mut doc.font_cx,
            &mut cx,
        );
        let encoding = painter.scene().encoding();
        assert_eq!(
            encoding.resources.glyph_runs.len(),
            1,
            "{ch:?}: one glyph run, the outline"
        );
        assert_eq!(encoding.n_open_clips, 0, "{ch:?}: no layer left open");
    }
}

/// The software painter draws `cycle` as its outline, the `box`, in the
/// text colour (black, where the graph's partial paint was red), and
/// `cycle_blank` not at all.
#[cfg(feature = "software-renderer")]
#[test]
fn the_software_painter_draws_an_unpaintable_colr_glyph_from_its_outline() {
    use rinch_dom::paint::skia_painter::TinySkiaPainter;
    let paint = |ch: char| {
        let mut doc = document(ch);
        let mut painter = TinySkiaPainter::new(VW as u32, VH as u32);
        painter.fill_transparent();
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(
            &doc.tree,
            &mut painter,
            1.0,
            (VW, VH),
            &mut doc.font_cx,
            &mut cx,
        );
        painter.pixels().as_chunks::<4>().0.to_vec()
    };

    let px = paint(CYCLE);
    // Font units (100..900, 0..800) are pixels (20..100, 20..100): x from
    // the origin at 10, y up from the baseline at 100.
    let at = |x: usize, y: usize| px[y * VW as usize + x];
    assert_eq!(at(60, 60), [0, 0, 0, 255], "inside the box: black");
    assert_eq!(at(25, 25), [0, 0, 0, 255], "near its top-left corner");
    assert_eq!(at(15, 60)[3], 0, "left of the box: nothing");
    assert_eq!(at(60, 110)[3], 0, "below the baseline: nothing");
    assert!(
        px.iter().all(|p| p[0] == 0),
        "no red: the partial paint is not drawn"
    );

    let blank = paint(CYCLE_BLANK);
    assert!(
        blank.iter().all(|p| p[3] == 0),
        "an unpaintable glyph with no outline draws nothing"
    );
}

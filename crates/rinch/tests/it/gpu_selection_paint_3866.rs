//! #3866, #3867, #3868 on the GPU painter: the scene and checks of
//! `rinch-dom/tests/it/text_and_fonts/selection_paint_3866_tests.rs`, painted
//! by `VelloPainter` and rendered by Vello (Area).
//!
//! Needs an adapter, so `#[ignore]`d: run with
//! `cargo test -p rinch --features gpu --test it -- gpu_selection_paint_3866:: --ignored`.

use crate::support::vello_pixels as pixels;
#[path = "../../../rinch-dom/tests/support/selection_paint_3866.rs"]
mod scene;

use peniko::Brush;
use rinch_dom::paint::vello_painter::VelloPainter;

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_selection_is_painted_where_chrome_paints_it() {
    let mut doc = scene::document();
    scene::select(&mut doc, true);
    for scale in [1.0, 2.0] {
        let (pw, ph) = (
            (scene::W as f64 * scale).round() as u32,
            (scene::H as f64 * scale).round() as u32,
        );
        let mut painter = VelloPainter::new();
        let mut layout_cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(
            &doc.tree,
            &mut painter,
            scale,
            (scene::W as f32, scene::H as f32),
            &mut doc.font_cx,
            &mut layout_cx,
        );
        let px = pixels::render(painter.scene(), pw, ph);
        let bad = scene::misses(&doc, &px, pw, scale);
        assert!(bad.is_empty(), "{scale}x:\n{}", bad.join("\n"));
    }
}

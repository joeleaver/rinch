//! #3853 on the GPU painter: the scene and checks of
//! `rinch-dom/tests/it/text_and_fonts/selected_image_3853_tests.rs` (shared
//! through `rinch-dom/tests/support/selected_image_3853.rs`), painted by
//! `VelloPainter` and rendered by Vello (Area): a selected `<img>` is tinted
//! by the selection, drawn over it, and its column is washed once.
//!
//! Needs an adapter, so `#[ignore]`d: run with
//! `cargo test -p rinch --features gpu --test it -- gpu_selected_image_3853:: --ignored`.

use crate::support::vello_pixels as pixels;
#[path = "../../../rinch-dom/tests/support/selected_image_3853.rs"]
mod scene;

use peniko::Brush;
use rinch_dom::paint::vello_painter::VelloPainter;

#[test]
#[ignore = "needs a GPU adapter"]
fn gpu_a_selected_image_is_tinted_over_it() {
    let mut doc = scene::document();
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
        let bad = scene::misses(&px, pw, scale);
        assert!(bad.is_empty(), "{scale}x:\n{}", bad.join("\n"));
    }
}

//! #3853 on the software painter (tiny-skia); the scene and Chrome's pixels
//! are in `support/selected_image_3853.rs`, shared with
//! `gpu_selected_image_3853` (in `rinch`), which holds the GPU painter to the
//! same checks: a selected `<img>` is tinted by the selection, drawn over
//! it, and its column is washed once. The wash was drawn under the image,
//! which covered it.

#[path = "../../support/selected_image_3853.rs"]
mod scene;

use rinch_dom::paint::skia_painter::TinySkiaPainter;

#[test]
fn a_selected_image_is_tinted_over_it() {
    let mut d = scene::document();
    for scale in [1.0, 2.0] {
        let (w, h) = (
            (scene::W as f64 * scale) as u32,
            (scene::H as f64 * scale) as u32,
        );
        let mut painter = TinySkiaPainter::new(w, h);
        painter.fill_white();
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(
            &d.tree,
            &mut painter,
            scale,
            (scene::W as f32, scene::H as f32),
            &mut d.font_cx,
            &mut cx,
        );
        let px = painter.pixels().as_chunks::<4>().0.to_vec();
        let bad = scene::misses(&px, w, scale);
        assert!(bad.is_empty(), "{scale}x:\n{}", bad.join("\n"));
    }
}

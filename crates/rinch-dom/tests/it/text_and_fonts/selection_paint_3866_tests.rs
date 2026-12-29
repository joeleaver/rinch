//! #3866, #3867, #3868 on the software painter; the scene and Chrome's pixels
//! are in `support/selection_paint_3866.rs`, shared with
//! `gpu_selection_paint_3866` (in `rinch`). Also: the partial frame of a
//! selection change, and of a selected image's `transform` change, is the full
//! one.

#[path = "../../support/selection_paint_3866.rs"]
mod scene;

use peniko::kurbo::Rect;
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::paint::painter::Painter;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

fn paint(d: &mut RinchDocument, p: &mut TinySkiaPainter, scale: f64) {
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &d.tree,
        p,
        scale,
        (scene::W as f32, scene::H as f32),
        &mut d.font_cx,
        &mut cx,
    );
}

fn surface(scale: f64) -> TinySkiaPainter {
    let mut p = TinySkiaPainter::new(
        (scene::W as f64 * scale) as u32,
        (scene::H as f64 * scale) as u32,
    );
    p.fill_white();
    p
}

#[test]
fn a_selection_is_painted_where_chrome_paints_it() {
    let mut d = scene::document();
    scene::select(&mut d, true);
    for scale in [1.0, 2.0] {
        let mut p = surface(scale);
        paint(&mut d, &mut p, scale);
        let px = p.pixels().as_chunks::<4>().0.to_vec();
        let bad = scene::misses(&d, &px, (scene::W as f64 * scale) as u32, scale);
        assert!(bad.is_empty(), "{scale}x:\n{}", bad.join("\n"));
    }
}

#[test]
fn a_partial_frame_of_a_selected_image_is_the_full_one() {
    type Change = fn(&mut RinchDocument);
    let select: Change = |d| scene::select(d, true);
    let clear: Change = |d| scene::select(d, false);
    let turn: Change = |d| {
        let img = d.query_selector("#i1").unwrap();
        d.set_attribute(img, "style", "transform: translate(30px, 20px)");
        d.resolve_layout(scene::W as f32, scene::H as f32);
    };
    for scale in [1.0, 2.0] {
        let (w, h) = (scene::W as f64 * scale, scene::H as f64 * scale);
        let mut d = scene::document();
        let mut p = surface(scale);
        paint(&mut d, &mut p, scale);
        for (step, change) in [select, turn, clear, select].into_iter().enumerate() {
            d.tree.consume_paint_dirty();
            change(&mut d);
            let damage = rinch_dom::paint::compute_damage(&d.tree, scale, w, h);
            assert!(!damage.is_full(), "step {step} damaged the whole frame");
            let rects: Vec<Rect> = damage.rects().to_vec();
            for r in &rects {
                let r = r.intersect(Rect::new(0.0, 0.0, w, h)).expand();
                p.clear_rect_white(
                    r.x0 as u32,
                    r.y0 as u32,
                    r.width() as u32,
                    r.height() as u32,
                );
            }
            p.push_damage_clip(&damage);
            rinch_dom::paint::set_dirty_rects(Some(&rects));
            paint(&mut d, &mut p, scale);
            rinch_dom::paint::set_dirty_region(None);
            Painter::pop_layer(&mut p);
            let mut full = surface(scale);
            paint(&mut d, &mut full, scale);
            let off = p
                .pixels()
                .chunks(4)
                .zip(full.pixels().chunks(4))
                .position(|(a, b)| a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 1));
            assert_eq!(
                off.map(|i| (i % w as usize, i / w as usize)),
                None,
                "{scale}x, step {step}: {rects:?}"
            );
        }
    }
}

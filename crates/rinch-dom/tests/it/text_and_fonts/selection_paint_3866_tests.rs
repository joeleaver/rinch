//! #3866, #3867, #3868 on the software painter; the scene and Chrome's pixels
//! are in `support/selection_paint_3866.rs`, shared with
//! `gpu_selection_paint_3866` (in `rinch`). Also: the partial frame of a
//! selection change, and of a selected image's `transform` change, is the full
//! one.

#[path = "../../support/selection_paint_3866.rs"]
mod scene;

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::paint::{
    MAX_SOFTWARE_DAMAGE_RECTS, compute_damage_with_max_rects, paint_document_damage,
};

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
    // Far from its lines: the image is a damage rect of its own, which its
    // root, the box that draws it, does not touch.
    let turn: Change = |d| {
        let img = d.query_selector("#i1").unwrap();
        d.set_attribute(img, "style", "transform: translate(250px, 60px)");
        d.resolve_layout(scene::W as f32, scene::H as f32);
    };
    for scale in [1.0, 2.0] {
        let mut d = scene::document();
        let mut p = surface(scale);
        paint(&mut d, &mut p, scale);
        d.tree.consume_paint_dirty();
        for (step, change) in [select, turn, clear, select].into_iter().enumerate() {
            change(&mut d);
            repaint_partly(&mut d, &mut p, scale, &format!("{scale}x, step {step}")).unwrap();
        }
    }
}

/// Repaint what changed over `p`'s last frame as the software shell does, a
/// pass per damage rect; it must then be the frame painted whole.
fn repaint_partly(
    d: &mut RinchDocument,
    p: &mut TinySkiaPainter,
    scale: f64,
    what: &str,
) -> Result<(), String> {
    let (w, h) = (scene::W as f64 * scale, scene::H as f64 * scale);
    let damage = compute_damage_with_max_rects(&d.tree, scale, w, h, MAX_SOFTWARE_DAMAGE_RECTS);
    d.tree.consume_paint_dirty();
    assert!(!damage.is_full(), "{what}: damaged the whole frame");
    let rects = damage.rects();
    for r in rects {
        p.clear_rect_white(
            r.x0 as u32,
            r.y0 as u32,
            r.width() as u32,
            r.height() as u32,
        );
    }
    let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    paint_document_damage(
        &d.tree,
        p,
        scale,
        (scene::W as f32, scene::H as f32),
        &mut d.font_cx,
        &mut cx,
        &damage,
    );
    let mut full = surface(scale);
    paint(d, &mut full, scale);
    let off = p
        .pixels()
        .chunks(4)
        .zip(full.pixels().chunks(4))
        .position(|(a, b)| a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 1));
    match off {
        None => Ok(()),
        Some(i) => Err(format!(
            "{what}: differs at ({}, {}), damage {rects:?}",
            i % w as usize,
            i / w as usize
        )),
    }
}

/// The tint is as tall as the image's line box: whatever changes the line
/// repaints it, old rows and new, though the image itself is unchanged and
/// drawn outside its root.
#[test]
fn a_line_box_that_changes_repaints_its_selected_images_tint() {
    // The element restyled, and its two styles: changed from the first to the
    // second and back, starting from each.
    let changes = [
        ("line height", "n", "", "line-height: 90px"),
        (
            "neighbour",
            "n",
            "display: inline-block; height: 20px; vertical-align: top",
            "display: inline-block; height: 60px; vertical-align: top",
        ),
        ("font", "n", "", "font-size: 40px; line-height: 60px"),
        (
            "rewrapped",
            "r",
            "top: 10px; width: 200px",
            "top: 10px; width: 45px",
        ),
        (
            "no lines",
            "r",
            "top: 10px; width: 200px",
            "top: 10px; width: 200px; display: flex",
        ),
        // The root's lines go to an anonymous box, which holds no selection.
        (
            "block beside it",
            "b",
            "display: none",
            "display: block; margin: 0; height: 5px",
        ),
    ];
    // Plain, in a group, and in a raster kept between frames.
    let images = ["", "opacity: 0.5", "filter: blur(2px)"];
    let size = (scene::W as f32, scene::H as f32);
    let mut bad = Vec::new();
    for (what, target, one, two) in changes {
        for (image, (from, to)) in images
            .into_iter()
            .flat_map(|i| [(i, (one, two)), (i, (two, one))])
        {
            let mut d = scene::document();
            let style = |id: &str, rest: &'static str| if id == target { from } else { rest };
            let (r, n, b) = (
                style("r", "top: 10px"),
                style("n", ""),
                style("b", "display: none"),
            );
            let body = d.body();
            d.set_inner_html(
                body,
                &format!(
                    "<div id=r style='{r}'><img src=r.png style='vertical-align: top; \
                     transform: translate(250px, 100px); {image}'>ace <span id=n \
                     style='{n}'>nom</span><p id=b style='{b}'></p></div>"
                ),
            );
            d.resolve_layout(size.0, size.1);
            let root = d.query_selector("#r").unwrap().0;
            d.set_read_only_selection(root, &[(0, 7)]);
            d.resolve_layout(size.0, size.1);
            let mut p = surface(1.0);
            paint(&mut d, &mut p, 1.0);
            let el = d.query_selector(&format!("#{target}")).unwrap();
            d.tree.consume_paint_dirty();
            for now in [to, from] {
                d.set_attribute(el, "style", now);
                d.resolve_layout(size.0, size.1);
                let what = format!("{what}, image {image:?}, to {now:?}");
                bad.extend(repaint_partly(&mut d, &mut p, 1.0, &what).err());
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

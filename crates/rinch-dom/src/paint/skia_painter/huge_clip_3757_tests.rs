//! Clips and fills with sides far outside the surface (#3757): an app
//! painting through `Painter` can push a clip such as `Rect::new(-1e30, 3.0,
//! 1e30, 10.0)`, below the quarter of `f32::MAX` past which tiny-skia fills
//! nothing. Sides past `±2^31` used to saturate in tiny-skia's integer bounds:
//! an anti-aliased fill wrapped its first row past its last, a debug
//! assertion in its `scan/path.rs` (and the exactness check of a full mask
//! rasterises the clip, so fast mode tripped it too), and a fill without
//! anti-aliasing drew nothing. They must paint exactly what the same shapes
//! do with those sides just past the surface.

use peniko::Fill;
use peniko::kurbo::{Affine, BezPath, Rect};

use crate::paint::painter::{PaintShape, Painter};

use super::TinySkiaPainter;

const W: u32 = 120;
const H: u32 = 80;

/// Distances of a far side, from just past `i32::MAX` to just under the
/// quarter of `f32::MAX` when doubled by `transforms`' scale.
const FAR: [f64; 4] = [3e9, 1e10, 1e30, 4e37];

/// A far side's stand-in: past the surface, nowhere near the limits.
const NEAR: f64 = 1000.0;

/// Shapes with sides at `f` (and `-f`): whole-pixel ones, which are full
/// masks, and ones ending mid-pixel, which are bytes.
fn shapes(f: f64) -> Vec<(&'static str, PaintShape)> {
    let mut traced = BezPath::new();
    traced.move_to((-f, 20.0));
    traced.line_to((f, 20.0));
    traced.line_to((f, 50.0));
    traced.line_to((-f, 50.0));
    traced.close_path();
    vec![
        ("plane", PaintShape::Rect(Rect::new(-f, -f, f, f))),
        ("band", PaintShape::Rect(Rect::new(-f, 3.0, f, 10.0))),
        ("half plane", PaintShape::Rect(Rect::new(-f, -f, 60.5, f))),
        ("column", PaintShape::Rect(Rect::new(30.25, -f, 70.75, f))),
        ("traced band", PaintShape::BezPath(traced)),
        ("outside", PaintShape::Rect(Rect::new(-f, -f, -5.0, f))),
    ]
}

fn transforms() -> [Affine; 3] {
    [
        Affine::IDENTITY,
        Affine::translate((0.5, 0.25)),
        Affine::scale_non_uniform(-1.0, 2.0).then_translate((W as f64, 0.0).into()),
    ]
}

fn brush() -> peniko::Brush {
    peniko::Brush::Solid(peniko::Color::from_rgba8(20, 120, 200, 180))
}

/// `clip` pushed on a white surface and a translucent rect filled through
/// it: the pixels, and whether the clip was a full mask.
fn through_clip(reference: bool, t: Affine, clip: &PaintShape) -> (Vec<u8>, bool) {
    let mut p = TinySkiaPainter::new(W, H);
    p.set_reference_mode(reference);
    p.fill_white();
    p.push_clip(Fill::NonZero, t, clip);
    let full = p.clip_mask.as_ref().unwrap().mask.is_full();
    p.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        &brush(),
        &PaintShape::Rect(Rect::new(2.3, 1.6, 110.2, 75.7)),
    );
    p.pop_layer();
    (p.pixels().to_vec(), full)
}

/// `shape` filled on a white surface.
fn filled(reference: bool, t: Affine, shape: &PaintShape) -> Vec<u8> {
    let mut p = TinySkiaPainter::new(W, H);
    p.set_reference_mode(reference);
    p.fill_white();
    p.fill(Fill::NonZero, t, &brush(), shape);
    p.pixels().to_vec()
}

#[test]
fn a_far_clip_paints_what_a_near_one_does() {
    for f in FAR {
        for ((name, far), (_, near)) in shapes(f).iter().zip(shapes(NEAR)) {
            for t in transforms() {
                for reference in [false, true] {
                    let at = format!("{name} at {f:e}, {t:?}, reference {reference}");
                    let (far_px, far_full) = through_clip(reference, t, far);
                    let (near_px, near_full) = through_clip(reference, t, &near);
                    assert!(far_px == near_px, "{at}: the pixels differ");
                    // A far side moved by half a pixel stays where it was in
                    // `f32`, on a whole pixel, so only a whole-pixel move can
                    // compare which kind of mask it makes.
                    if t.translation().x.fract() == 0.0 {
                        assert_eq!(far_full, near_full, "{at}: full mask or bytes");
                    }
                }
            }
        }
    }
}

#[test]
fn a_far_fill_paints_what_a_near_one_does() {
    for f in FAR {
        for ((name, far), (_, near)) in shapes(f).iter().zip(shapes(NEAR)) {
            for t in transforms() {
                for reference in [false, true] {
                    let at = format!("{name} at {f:e}, {t:?}, reference {reference}");
                    assert!(
                        filled(reference, t, far) == filled(reference, t, &near),
                        "{at}: the pixels differ"
                    );
                }
            }
        }
    }
}

#[test]
fn a_far_band_is_a_full_mask_letting_its_rows_through() {
    // Without this, "paints what a near one does" would pass with both
    // painting nothing through the clip.
    let (_, band) = &shapes(1e30)[1];
    let (px, full) = through_clip(false, Affine::IDENTITY, band);
    assert!(full, "a full mask");
    let white = |y: usize| {
        px[y * W as usize * 4..(y + 1) * W as usize * 4]
            .iter()
            .all(|&b| b == 255)
    };
    assert!(
        (0..3).chain(10..H as usize).all(white),
        "only rows 3..10 painted"
    );
    assert!((3..10).all(|y| !white(y)), "rows 3..10 painted");
}

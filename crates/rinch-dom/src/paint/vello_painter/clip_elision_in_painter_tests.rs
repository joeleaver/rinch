use super::*;
use crate::paint::painter::{BlendMode, Painter};
use peniko::Fill;
use peniko::kurbo::RoundedRect;

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> PaintShape {
    PaintShape::Rect(Rect::new(x0, y0, x1, y1))
}

fn pushed(p: &VelloPainter) -> Vec<bool> {
    p.open.iter().map(|o| o.pushed).collect()
}

/// A clip holding the whole region drawing is already confined to is not
/// pushed, and its pop pops nothing.
#[test]
fn a_clip_that_cuts_nothing_is_not_pushed_and_its_pop_balances() {
    let mut p = VelloPainter::new();
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(0.0, 0.0, 800.0, 600.0),
    );
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(0.0, 0.0, 800.0, 600.0),
    );
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(-10.0, -10.0, 900.0, 900.0),
    );
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(100.0, 100.0, 200.0, 200.0),
    );
    assert_eq!(pushed(&p), vec![true, false, false, true]);
    assert_eq!(
        p.scene.encoding().n_clips,
        2,
        "two clips begun on the scene"
    );
    for _ in 0..4 {
        p.pop_layer();
    }
    assert!(p.open.is_empty());
    assert_eq!(p.scene.encoding().n_clips, 4, "two begun, two ended");
}

/// A rounded clip cuts its corners: elided only when the region is clear
/// of them. A rotated clip is never judged, and nothing is judged inside a
/// clip that leaves less than its bounds.
#[test]
fn rounded_and_rotated_clips_are_judged_conservatively() {
    let rounded = PaintShape::RoundedRect(RoundedRect::new(0.0, 0.0, 800.0, 600.0, 20.0));
    let mut p = VelloPainter::new();
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(0.0, 0.0, 800.0, 600.0),
    );
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &rounded);
    assert_eq!(
        pushed(&p),
        vec![true, true],
        "the region reaches the corners"
    );
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(0.0, 0.0, 800.0, 600.0),
    );
    assert_eq!(
        pushed(&p),
        vec![true, true, true],
        "inside a rounded clip nothing is judged"
    );

    let mut p = VelloPainter::new();
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(100.0, 100.0, 200.0, 200.0),
    );
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &rounded);
    assert_eq!(
        pushed(&p),
        vec![true, false],
        "a region clear of the corners"
    );
    p.push_clip(
        Fill::NonZero,
        Affine::rotate(0.3),
        &rect(-5000.0, -5000.0, 5000.0, 5000.0),
    );
    assert_eq!(
        pushed(&p),
        vec![true, false, true],
        "a rotated clip is pushed"
    );
    p.push_layer(
        BlendMode::Normal,
        0.5,
        Affine::IDENTITY,
        &rect(0.0, 0.0, 800.0, 600.0),
    );
    assert_eq!(
        pushed(&p),
        vec![true, false, true, true],
        "a layer is always pushed"
    );
}

//! Full masks are decided on the path tiny-skia rasterises, not on the shape
//! it came from (#3737): a `RoundedRect` with no radius, a `BezPath` tracing
//! four corners, and a rect turned by a right angle or flipped are full
//! masks when their corners land on whole pixels, and paint exactly what
//! reference mode's mask of bytes paints. A path that is not one rect's
//! boundary is bytes. A whole-pixel rect inside a mask of bytes is a full
//! mask wherever the part of it the enclosing mask lets through is fully
//! covered.

use std::f64::consts::{FRAC_PI_2, PI};

use peniko::Fill;
use peniko::kurbo::{Affine, BezPath, Rect, RoundedRect, Shape};

use crate::paint::DamageRegion;
use crate::paint::painter::{PaintShape, Painter};

use super::TinySkiaPainter;
use super::device_rect::DeviceRect;
use super::mask_view::mask_rect;

const W: u32 = 200;
const H: u32 = 150;

fn r(x0: u32, y0: u32, x1: u32, y1: u32) -> DeviceRect {
    DeviceRect { x0, y0, x1, y1 }
}

fn path(points: &[(f64, f64)], close: bool) -> PaintShape {
    let mut p = BezPath::new();
    p.move_to(points[0]);
    for &q in &points[1..] {
        p.line_to(q);
    }
    if close {
        p.close_path();
    }
    PaintShape::BezPath(p)
}

/// The clip in force is a full mask over `want`, holding no bytes.
fn assert_full(p: &TinySkiaPainter, want: DeviceRect, what: &str) {
    let m = p.clip_mask.as_ref().expect("a clip");
    assert!(m.mask.is_full(), "{what}: a full mask");
    assert!(m.mask.data().is_empty(), "{what}: holding no bytes");
    assert_eq!(
        (mask_rect(&m.mask), m.bounds, m.full),
        (want, want, want),
        "{what}"
    );
}

/// `clip` pushed on a white surface and a translucent rounded box filled
/// through it: the pixels, and whether the clip was a full mask.
fn paint_through_by(fill: Fill, reference: bool, t: Affine, clip: &PaintShape) -> (Vec<u8>, bool) {
    let mut p = TinySkiaPainter::new(W, H);
    p.set_reference_mode(reference);
    p.fill_white();
    p.push_clip(fill, t, clip);
    let full = p.clip_mask.as_ref().unwrap().mask.is_full();
    p.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        &peniko::Brush::Solid(peniko::Color::from_rgba8(20, 120, 200, 180)),
        &PaintShape::RoundedRect(RoundedRect::new(3.3, 4.6, 190.2, 140.7, 25.0)),
    );
    p.pop_layer();
    (p.pixels().to_vec(), full)
}

fn paint_through(reference: bool, t: Affine, clip: &PaintShape) -> (Vec<u8>, bool) {
    paint_through_by(Fill::NonZero, reference, t, clip)
}

/// `clip` through `t` is a full mask over `want`, fills no mask pixel,
/// allocates nothing, and paints what reference mode paints.
fn expect_full_like_reference(what: &str, t: Affine, clip: &PaintShape, want: DeviceRect) {
    let mut p = TinySkiaPainter::new(W, H);
    p.push_clip(Fill::NonZero, t, clip);
    assert_full(&p, want, what);
    let s = p.take_stats();
    assert_eq!(
        (s.clip_masks, s.clip_mask_px, s.surface_allocs),
        (1, 0, 0),
        "{what}: no mask pixel, no buffer"
    );
    p.pop_layer();
    let (fast, full) = paint_through(false, t, clip);
    let (reference, ref_full) = paint_through(true, t, clip);
    assert!(
        full && !ref_full,
        "{what}: full only outside reference mode"
    );
    assert!(fast == reference, "{what}: the pixels differ");
    assert!(fast.chunks(4).any(|px| px != [255; 4]), "{what}: drawn");
}

#[test]
fn a_rounded_rect_with_no_radius_is_a_full_mask() {
    let rr = RoundedRect::from_rect(Rect::new(20.0, 10.0, 170.0, 120.0), 0.0);
    expect_full_like_reference(
        "zero radii",
        Affine::IDENTITY,
        &PaintShape::RoundedRect(rr),
        r(20, 10, 170, 120),
    );
    // Translated by whole pixels and partly off the surface.
    expect_full_like_reference(
        "zero radii, moved",
        Affine::translate((-30.0, 40.0)),
        &PaintShape::RoundedRect(rr),
        r(0, 50, 140, H),
    );
    // A radius, however small, is bytes.
    let (_, full) = paint_through(
        false,
        Affine::IDENTITY,
        &PaintShape::RoundedRect(RoundedRect::from_rect(rr.rect(), 0.5)),
    );
    assert!(!full, "a 0.5 radius");
}

#[test]
fn a_path_tracing_a_rect_is_a_full_mask() {
    let rect = [(30.0, 20.0), (150.0, 20.0), (150.0, 110.0), (30.0, 110.0)];
    expect_full_like_reference(
        "closed",
        Affine::IDENTITY,
        &path(&rect, true),
        r(30, 20, 150, 110),
    );
    // Back to the start by a line, then closed; and the other way round.
    let mut back = rect.to_vec();
    back.push(rect[0]);
    expect_full_like_reference(
        "explicit close",
        Affine::IDENTITY,
        &path(&back, true),
        r(30, 20, 150, 110),
    );
    let mut ccw = rect.to_vec();
    ccw.reverse();
    expect_full_like_reference(
        "counter-clockwise, open",
        Affine::IDENTITY,
        &path(&ccw, false),
        r(30, 20, 150, 110),
    );
    // A rect's boundary winds once around its inside: even-odd covers it
    // the same.
    let shape = path(&rect, true);
    let (fast, full) = paint_through_by(Fill::EvenOdd, false, Affine::IDENTITY, &shape);
    let (reference, _) = paint_through_by(Fill::EvenOdd, true, Affine::IDENTITY, &shape);
    assert!(full, "even-odd: a full mask");
    assert!(fast == reference, "even-odd: the pixels differ");
}

#[test]
fn a_rect_too_big_for_tiny_skia_to_fill_is_not_full() {
    // tiny-skia fills nothing past a quarter of `f32::MAX`, so the clip
    // covers no pixel: not the band a full mask would let through.
    let shape = PaintShape::Rect(Rect::new(-9.0e37, 3.0, 9.0e37, 10.0));
    let (fast, full) = paint_through(false, Affine::IDENTITY, &shape);
    assert!(!full, "bytes");
    assert!(
        fast == paint_through(true, Affine::IDENTITY, &shape).0,
        "the pixels differ"
    );
}

#[test]
fn a_path_that_is_not_one_rect_is_bytes() {
    let cases: [(&str, PaintShape); 5] = [
        (
            "a point on a side",
            path(
                &[
                    (30.0, 20.0),
                    (90.0, 20.0),
                    (150.0, 20.0),
                    (150.0, 110.0),
                    (30.0, 110.0),
                ],
                true,
            ),
        ),
        (
            "a diagonal",
            path(
                &[(30.0, 20.0), (150.0, 20.0), (30.0, 110.0), (150.0, 110.0)],
                true,
            ),
        ),
        (
            "a side walked back",
            path(
                &[(30.0, 20.0), (150.0, 20.0), (150.0, 110.0), (150.0, 20.0)],
                true,
            ),
        ),
        (
            "three corners",
            path(&[(30.0, 20.0), (150.0, 20.0), (150.0, 110.0)], true),
        ),
        ("two rects", {
            let mut p = Rect::new(30.0, 20.0, 80.0, 110.0).to_path(0.1);
            p.extend(Rect::new(100.0, 20.0, 150.0, 110.0).to_path(0.1));
            PaintShape::BezPath(p)
        }),
    ];
    for (what, shape) in cases {
        let (fast, full) = paint_through(false, Affine::IDENTITY, &shape);
        assert!(!full, "{what}: bytes");
        assert!(
            fast == paint_through(true, Affine::IDENTITY, &shape).0,
            "{what}: the pixels differ"
        );
    }
}

#[test]
fn a_rect_turned_by_a_right_angle_or_flipped_is_a_full_mask() {
    let shape = PaintShape::Rect(Rect::new(10.0, 20.0, 90.0, 60.0));
    // Each maps the rect onto whole pixels; the rotations are kurbo's, whose
    // sine or cosine is a hair off 0.
    let cases = [
        (
            "a quarter turn",
            Affine::translate((100.0, 0.0)) * Affine::rotate(FRAC_PI_2),
            r(40, 10, 80, 90),
        ),
        (
            "a quarter turn back",
            Affine::translate((0.0, 100.0)) * Affine::rotate(-FRAC_PI_2),
            r(20, 10, 60, 90),
        ),
        (
            "a half turn",
            Affine::translate((150.0, 100.0)) * Affine::rotate(PI),
            r(60, 40, 140, 80),
        ),
        (
            "flipped",
            Affine::translate((150.0, 0.0)) * Affine::scale_non_uniform(-1.0, 1.0),
            r(60, 20, 140, 60),
        ),
        (
            "turned and scaled by 2",
            Affine::translate((150.0, 0.0)) * Affine::rotate(FRAC_PI_2) * Affine::scale(1.5),
            r(60, 15, 120, 135),
        ),
    ];
    for (what, t, want) in cases {
        expect_full_like_reference(what, t, &shape, want);
    }
    // Turned off the grid: bytes.
    let t = Affine::translate((100.5, 0.0)) * Affine::rotate(FRAC_PI_2);
    assert!(!paint_through(false, t, &shape).1, "half a pixel off");
}

#[test]
fn inside_a_mask_of_bytes_only_the_part_it_lets_through_need_be_full() {
    // A rounded clip cut by a one-rect damage clip to its lower right: the
    // enclosing mask of bytes is bounded by the damage rect, and fully
    // covered away from the rounded corner.
    let damage_at = Rect::new(100.0, 60.0, W as f64, H as f64);
    let rounded = PaintShape::RoundedRect(RoundedRect::new(20.0, 20.0, 180.0, 130.0, 12.0));
    // Taller than the rounded clip, so not inside its fully covered part,
    // but the part the damage lets through lies there.
    let scroller = PaintShape::Rect(Rect::new(110.0, 0.0, 150.0, 100.0));
    let paint = |reference: bool| {
        let mut p = TinySkiaPainter::new(W, H);
        p.set_reference_mode(reference);
        p.fill_white();
        let mut damage = DamageRegion::new(W as f64, H as f64);
        damage.add(damage_at);
        p.push_damage_clip(&damage);
        p.push_clip(Fill::NonZero, Affine::IDENTITY, &rounded);
        if !reference {
            let outer = p.clip_mask.as_ref().unwrap();
            assert!(!outer.mask.is_full(), "the rounded clip is bytes");
        }
        p.take_stats();
        p.push_clip(Fill::NonZero, Affine::IDENTITY, &scroller);
        if !reference {
            // Its part inside the damage rect.
            assert_full(&p, r(110, 60, 150, 100), "the scroller");
            let s = p.take_stats();
            assert_eq!((s.clip_mask_px, s.surface_allocs), (0, 0), "nothing filled");
        }
        p.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            &peniko::Brush::Solid(peniko::Color::from_rgba8(200, 40, 90, 200)),
            &PaintShape::Rect(Rect::new(0.0, 0.0, W as f64, H as f64)),
        );
        p.pop_layer();
        p.pop_layer();
        p.pop_layer();
        p.pixels().to_vec()
    };
    let (fast, reference) = (paint(false), paint(true));
    assert!(fast == reference, "the pixels differ");
    // Under the scroller's corner the rounded clip cuts: bytes again.
    let mut p = TinySkiaPainter::new(W, H);
    let mut damage = DamageRegion::new(W as f64, H as f64);
    damage.add(damage_at);
    p.push_damage_clip(&damage);
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &rounded);
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(Rect::new(110.0, 0.0, W as f64, H as f64)),
    );
    assert!(
        !p.clip_mask.as_ref().unwrap().mask.is_full(),
        "over the corner"
    );
}

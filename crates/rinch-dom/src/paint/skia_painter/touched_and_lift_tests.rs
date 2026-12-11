//! [`Touched`] and [`Painter::lift_clips`] (#549, #2057's cost): a layer
//! composites only where it was drawn, an overlap once, and a lift draws with
//! the clips below the lifted ones and gives them back.

use super::device_rect::{DeviceRect, TOUCHED_RECTS, device_rect_within};
use super::*;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::Rect;

const RED: AlphaColor<Srgb> = AlphaColor::new([0.8, 0.0, 0.0, 1.0]);

fn rect(p: &mut TinySkiaPainter, x0: f64, y0: f64, x1: f64, y1: f64) {
    p.fill_color(
        Fill::NonZero,
        Affine::IDENTITY,
        RED,
        &PaintShape::Rect(Rect::new(x0, y0, x1, y1)),
    );
}

fn alpha(p: &TinySkiaPainter, x: u32, y: u32) -> u8 {
    p.pixels()[((y * p.width() + x) * 4 + 3) as usize]
}

/// An opaque draw composited at 0.5.
fn half(a: u8) -> bool {
    (127..=128).contains(&a)
}

/// Every pixel added is covered, by rects that never overlap, at most
/// [`TOUCHED_RECTS`] of them: over a few thousand pseudo-random rects, small
/// and large, scattered and clustered.
#[test]
fn touched_covers_what_was_added_with_disjoint_rects() {
    let mut seed = 0x2057_u64;
    let mut next = |n: u32| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) % n as u64) as u32
    };
    for _ in 0..300 {
        let mut t = Touched::EMPTY;
        let mut added = Vec::new();
        for _ in 0..12 {
            let (x0, y0) = (next(60), next(60));
            let span = if next(2) == 0 { 4 } else { 30 };
            let r = DeviceRect {
                x0,
                y0,
                x1: x0 + 1 + next(span),
                y1: y0 + 1 + next(span),
            };
            t.add(r);
            added.push(r);
            let kept = t.rects();
            assert!(kept.len() <= TOUCHED_RECTS);
            for (i, a) in kept.iter().enumerate() {
                for b in &kept[i + 1..] {
                    assert!(a.intersect(*b).is_empty(), "{a:?} overlaps {b:?}");
                }
            }
            for a in &added {
                for y in a.y0..a.y1 {
                    for x in a.x0..a.x1 {
                        let cell = DeviceRect {
                            x0: x,
                            y0: y,
                            x1: x + 1,
                            y1: y + 1,
                        };
                        assert!(
                            kept.iter().any(|k| device_rect_within(cell, *k)),
                            "({x}, {y}) of {a:?} is not in {kept:?}"
                        );
                    }
                }
            }
        }
    }
}

/// A layer drawn into at two far corners composites the two draws, not
/// the rect spanning them, and still composites both.
#[test]
fn a_layer_composites_where_it_was_drawn() {
    let mut p = TinySkiaPainter::new(400, 400);
    let bounds = PaintShape::Rect(Rect::new(0.0, 0.0, 400.0, 400.0));
    p.push_layer(BlendMode::Normal, 0.5, Affine::IDENTITY, &bounds);
    rect(&mut p, 10.0, 10.0, 20.0, 20.0);
    rect(&mut p, 370.0, 370.0, 380.0, 380.0);
    p.pop_layer();
    assert!(half(alpha(&p, 15, 15)));
    assert!(half(alpha(&p, 375, 375)));
    assert_eq!(alpha(&p, 200, 200), 0);
    let px = p.stats().layer_px;
    assert!(px <= 2 * 16 * 16, "{px} layer pixels for two 10x10 draws");
}

/// Two draws that overlap in a layer at 0.5 are composited once there:
/// the overlap is as translucent as the rest, not composited twice.
#[test]
fn an_overlap_in_a_layer_is_composited_once() {
    let mut p = TinySkiaPainter::new(200, 200);
    let bounds = PaintShape::Rect(Rect::new(0.0, 0.0, 200.0, 200.0));
    p.push_layer(BlendMode::Normal, 0.5, Affine::IDENTITY, &bounds);
    rect(&mut p, 10.0, 10.0, 110.0, 30.0);
    rect(&mut p, 100.0, 25.0, 115.0, 60.0);
    p.pop_layer();
    for (x, y) in [(50, 20), (105, 27), (107, 50)] {
        assert!(half(alpha(&p, x, y)), "at ({x}, {y}): {}", alpha(&p, x, y));
    }
}

/// Inside a clip, a translucent layer and a second clip, lifting the top
/// three draws with no clip at all, into the layer; the clips are back
/// after, in the order they were pushed, and the layer still composites
/// at its opacity. A lift inside the lift lifts only the clip pushed
/// since.
#[test]
fn a_lift_draws_under_the_clips_below_and_gives_them_back() {
    let mut p = TinySkiaPainter::new(200, 200);
    let clip = |p: &mut TinySkiaPainter, x0, y0, x1, y1| {
        p.push_clip(
            Fill::NonZero,
            Affine::IDENTITY,
            &PaintShape::Rect(Rect::new(x0, y0, x1, y1)),
        )
    };
    clip(&mut p, 0.0, 0.0, 100.0, 200.0);
    p.push_layer(
        BlendMode::Normal,
        0.5,
        Affine::IDENTITY,
        &PaintShape::Rect(Rect::new(0.0, 0.0, 200.0, 200.0)),
    );
    clip(&mut p, 0.0, 0.0, 50.0, 200.0);
    rect(&mut p, 0.0, 0.0, 200.0, 10.0);
    assert!(p.lift_clips(2));
    rect(&mut p, 0.0, 20.0, 200.0, 30.0);
    clip(&mut p, 0.0, 40.0, 200.0, 50.0);
    assert!(p.lift_clips(1));
    rect(&mut p, 0.0, 60.0, 200.0, 70.0);
    p.restore_lifted_clips();
    // The nested lift's clip is back: this fills its band alone.
    rect(&mut p, 0.0, 0.0, 200.0, 200.0);
    p.pop_layer();
    p.restore_lifted_clips();
    rect(&mut p, 0.0, 80.0, 200.0, 90.0);
    p.pop_layer();
    p.pop_layer();
    p.pop_layer();
    rect(&mut p, 0.0, 100.0, 200.0, 110.0);
    // Before the lift: both clips.
    assert_eq!((half(alpha(&p, 40, 5)), alpha(&p, 70, 5)), (true, 0));
    // Lifted: the outer clip still cuts at 100, the inner one does not.
    assert_eq!((half(alpha(&p, 70, 25)), alpha(&p, 150, 25)), (true, 0));
    // The nested lift drops the clip pushed inside the first one only.
    assert_eq!((half(alpha(&p, 70, 65)), alpha(&p, 150, 65)), (true, 0));
    assert_eq!((half(alpha(&p, 70, 45)), alpha(&p, 70, 55)), (true, 0));
    // Back under both clips, still in the layer.
    assert_eq!((half(alpha(&p, 40, 85)), alpha(&p, 70, 85)), (true, 0));
    // Everything closed.
    assert_eq!((alpha(&p, 150, 105), alpha(&p, 40, 105)), (255, 255));
}

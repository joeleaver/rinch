//! Clip masks sized to their clips (#3314): the mask a clip allocates under a
//! small damage clip, the strictest clip an empty intersection makes, the
//! pool's byte bound, and [`MaskView`]'s reads around a mask's rect. The
//! pixels are compared against reference mode in
//! `tests/it/skia_painter_clip_differential_tests.rs` and the damage oracle.

use peniko::Fill;
use peniko::kurbo::{Affine, Rect, RoundedRect};

use crate::paint::painter::{PaintShape, Painter};

use super::TinySkiaPainter;
use super::device_rect::{DEVICE_PAD, DeviceRect};
use super::mask_view::{MaskView, mask_rect};
use super::stats::mask_pool_cap_bytes;

const W: u32 = 400;
const H: u32 = 300;

fn rect_clip(p: &mut TinySkiaPainter, x0: f64, y0: f64, x1: f64, y1: f64) {
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::Rect(Rect::new(x0, y0, x1, y1)),
    );
}

/// A rotated clip over the whole surface: never fully covers anything
/// (`full_coverage_rect` is empty under a rotation), so it is always filled
/// and intersected.
fn rotated_clip(p: &mut TinySkiaPainter) {
    let t = Affine::rotate_about(
        0.05,
        peniko::kurbo::Point::new(W as f64 / 2.0, H as f64 / 2.0),
    );
    p.push_clip(
        Fill::NonZero,
        t,
        &PaintShape::Rect(Rect::new(
            -100.0,
            -100.0,
            W as f64 + 100.0,
            H as f64 + 100.0,
        )),
    );
}

fn padded(x0: u32, y0: u32, x1: u32, y1: u32) -> DeviceRect {
    let pad = DEVICE_PAD as u32;
    DeviceRect {
        x0: x0.saturating_sub(pad),
        y0: y0.saturating_sub(pad),
        x1: (x1 + pad).min(W),
        y1: (y1 + pad).min(H),
    }
}

#[test]
fn a_clip_under_a_small_damage_clip_allocates_the_intersection() {
    let mut p = TinySkiaPainter::new(W, H);
    // Off whole pixels, so a mask of bytes (a whole-pixel rect is a full
    // mask, `full_mask_tests`).
    rect_clip(&mut p, 100.5, 50.5, 139.5, 69.5);
    let damage = padded(100, 50, 140, 70);
    assert_eq!(mask_rect(&p.clip_mask.as_ref().unwrap().mask), damage);
    // A rounded clip crossing the damage's left edge: filled and intersected.
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::RoundedRect(RoundedRect::new(120.0, 0.0, 380.0, 280.0, 12.0)),
    );
    let m = p.clip_mask.as_ref().unwrap();
    let own = padded(120, 0, 380, 280);
    let expected = DeviceRect {
        x0: own.x0,
        ..damage
    };
    assert_eq!(
        mask_rect(&m.mask),
        expected,
        "the clip's bounds within the damage"
    );
    assert_eq!(m.mask.origin(), (expected.x0 as i32, expected.y0 as i32));
    assert_eq!(m.mask.data().len() as u64, expected.area());
    assert_eq!(m.bounds, expected);
    // Fill and intersection over the mask's own area, not the surface's
    // 120 000 the mask used to be.
    assert_eq!(
        p.stats().clip_mask_px,
        damage.area() + 2 * expected.area(),
        "{:?}",
        p.stats()
    );
    p.pop_layer();
    p.pop_layer();
}

#[test]
fn a_clip_that_misses_the_enclosing_clip_is_the_strictest_clip() {
    let mut p = TinySkiaPainter::new(W, H);
    p.fill_white();
    rect_clip(&mut p, 10.0, 10.0, 30.0, 30.0);
    rect_clip(&mut p, 200.0, 200.0, 300.0, 280.0);
    let m = p.clip_mask.as_ref().unwrap();
    assert_eq!(m.bounds, DeviceRect::EMPTY);
    assert_eq!(m.full, DeviceRect::EMPTY);
    assert_eq!(m.mask.data(), &[0], "a 1x1 mask of coverage 0");
    p.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        &peniko::Brush::Solid(peniko::Color::from_rgba8(200, 0, 0, 255)),
        &PaintShape::Rect(Rect::new(0.0, 0.0, W as f64, H as f64)),
    );
    p.pop_layer();
    p.pop_layer();
    assert!(p.pixels().iter().all(|&b| b == 255), "nothing shows");
}

/// A frame nesting three surface-sized masks, then small frames: after the
/// trim window the pool holds the small frames' one buffer, not the big
/// frame's three surfaces. And however many masks are released at once, the
/// pool never holds more than `POOL_MAX` surfaces' worth.
#[test]
fn the_mask_pool_is_bounded_in_bytes() {
    let surface = (W * H) as usize;
    let mut p = TinySkiaPainter::new(W, H);
    for _ in 0..3 {
        rotated_clip(&mut p);
    }
    for _ in 0..3 {
        p.pop_layer();
    }
    p.end_frame();
    assert_eq!(p.pooled_mask_bytes(), 3 * surface, "the big frame's masks");
    p.take_stats();

    let small_frame = |p: &mut TinySkiaPainter| {
        // Off whole pixels: a mask of bytes.
        rect_clip(p, 20.5, 20.5, 39.5, 39.5);
        p.pop_layer();
        p.end_frame();
    };
    // Seven small frames: the big frame is still in the window, so the pool
    // keeps its three surfaces, and the small clip reuses one of them.
    for _ in 0..7 {
        small_frame(&mut p);
    }
    let s = p.take_stats();
    assert_eq!((s.surface_allocs, s.surface_trims), (0, 0), "{s:?}");
    assert_eq!(p.pooled_mask_bytes(), 3 * surface);
    // The eighth pushes the big frame out of the window: the peak is the
    // small clip's 4 096 bytes (24x24, rounded up to the smallest buffer), so
    // every surface goes, the one it held included.
    small_frame(&mut p);
    let s = p.take_stats();
    assert_eq!((s.surface_allocs, s.surface_trims), (0, 3), "{s:?}");
    assert_eq!(p.pooled_mask_bytes(), 0);
    // The next allocates a buffer of the clip's own size, once, and keeps it.
    small_frame(&mut p);
    let s = p.take_stats();
    assert_eq!((s.surface_allocs, s.surface_trims), (1, 0), "{s:?}");
    assert_eq!(p.pooled_mask_bytes(), 4096);
    small_frame(&mut p);
    let s = p.take_stats();
    assert_eq!((s.surface_allocs, s.surface_trims), (0, 0), "{s:?}");
    assert_eq!(p.pooled_mask_bytes(), 4096);

    // Ten surface-sized masks open at once: eight are pooled.
    for _ in 0..10 {
        rotated_clip(&mut p);
    }
    for _ in 0..10 {
        p.pop_layer();
    }
    assert_eq!(p.pooled_mask_bytes(), mask_pool_cap_bytes(W, H));
    p.end_frame();
    assert!(p.pooled_mask_bytes() <= mask_pool_cap_bytes(W, H));
}

#[test]
fn a_mask_view_reads_zero_outside_the_mask() {
    let mut m = tiny_skia::Mask::new_at(10, 20, 3, 2).unwrap();
    m.data_mut().copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    let v = MaskView::new(&m);
    assert_eq!(v.at(10, 20), 1);
    assert_eq!(v.at(12, 21), 6);
    for (x, y) in [(9, 20), (13, 20), (10, 19), (10, 22), (-1, -1)] {
        assert_eq!(v.at(x, y), 0, "({x}, {y})");
    }
    assert_eq!(v.row(21, 8, 15).collect::<Vec<_>>(), [0, 0, 4, 5, 6, 0, 0]);
    assert_eq!(v.row(21, 11, 12).collect::<Vec<_>>(), [5]);
    assert_eq!(v.row(19, 8, 12).collect::<Vec<_>>(), [0; 4]);
    assert_eq!(v.row(20, 0, 5).collect::<Vec<_>>(), [0; 5]);
    assert_eq!(v.row(20, 20, 23).collect::<Vec<_>>(), [0; 3]);
    assert_eq!(v.row(20, 5, 5).count(), 0);
    assert_eq!(v.row_slice(20, 11, 13), Some(&[2, 3][..]));
    assert_eq!(v.row_slice(20, 9, 13), None);
    assert_eq!(v.row_slice(22, 10, 13), None);
    assert_eq!(
        mask_rect(&m),
        DeviceRect {
            x0: 10,
            y0: 20,
            x1: 13,
            y1: 22
        }
    );
}

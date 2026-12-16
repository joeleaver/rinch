//! Whole-pixel rect clips are full masks (#3660): coverage 255 on the rect,
//! no bytes held, nothing pooled or filled, whether alone, under another
//! full mask, inside the fully covered part of a mask of bytes, or as a
//! one-rect damage clip. A clip off whole pixels, or one over partial bytes,
//! is a mask of bytes as before. The pixels are compared against reference
//! mode in `tests/it/skia_painter_clip_differential_tests.rs`.

use peniko::Fill;
use peniko::kurbo::{Affine, Rect, RoundedRect};

use crate::paint::DamageRegion;
use crate::paint::painter::{PaintShape, Painter};

use super::TinySkiaPainter;
use super::device_rect::DeviceRect;
use super::mask_view::{MaskView, mask_rect};

const W: u32 = 400;
const H: u32 = 300;

fn rect_clip(p: &mut TinySkiaPainter, t: Affine, x0: f64, y0: f64, x1: f64, y1: f64) {
    p.push_clip(
        Fill::NonZero,
        t,
        &PaintShape::Rect(Rect::new(x0, y0, x1, y1)),
    );
}

fn r(x0: u32, y0: u32, x1: u32, y1: u32) -> DeviceRect {
    DeviceRect { x0, y0, x1, y1 }
}

/// The clip in force is a full mask over `want`.
fn assert_full(p: &TinySkiaPainter, want: DeviceRect) {
    let m = p.clip_mask.as_ref().expect("a clip");
    assert!(m.mask.is_full(), "a full mask");
    assert!(m.mask.data().is_empty(), "holding no bytes");
    assert_eq!((mask_rect(&m.mask), m.bounds, m.full), (want, want, want));
}

#[test]
fn a_whole_pixel_rect_clip_holds_no_bytes() {
    // The issue's shape: a page-sized scroller in a 1180x1060 window.
    let mut p = TinySkiaPainter::new(1180, 1060);
    rect_clip(&mut p, Affine::IDENTITY, 0.0, 40.0, 1180.0, 1060.0);
    assert_full(&p, r(0, 40, 1180, 1060));
    let s = p.take_stats();
    assert_eq!((s.clip_masks, s.clip_mask_px, s.surface_allocs), (1, 0, 0));
    p.pop_layer();
    p.end_frame();
    assert_eq!(p.pooled_mask_bytes(), 0, "nothing pooled");
    assert_eq!(p.pooled_buffers().0, 0);
}

#[test]
fn whole_pixels_through_the_transform_count_and_the_surface_cuts() {
    let mut p = TinySkiaPainter::new(W, H);
    // A translated, scaled rect landing on whole pixels, partly off the
    // surface: the part on it.
    let t = Affine::translate((-30.0, 10.0)) * Affine::scale(2.0);
    rect_clip(&mut p, t, 5.0, 5.0, 250.0, 200.0);
    assert_full(&p, r(0, 20, W, H));
    p.pop_layer();
    // Off whole pixels by a hundredth: bytes.
    rect_clip(&mut p, Affine::IDENTITY, 10.0, 10.01, 50.0, 50.0);
    let m = p.clip_mask.as_ref().unwrap();
    assert!(!m.mask.is_full());
    p.pop_layer();
    // A skew keeps its edges on whole pixels at the corners it starts from,
    // but is no rect: bytes. (Right-angle turns and flips are full masks,
    // `full_mask_shapes_tests`.)
    rect_clip(
        &mut p,
        Affine::new([1.0, 0.0, 1.0, 1.0, 0.0, 0.0]),
        10.0,
        10.0,
        50.0,
        50.0,
    );
    assert!(!p.clip_mask.as_ref().unwrap().mask.is_full());
    p.pop_layer();
}

#[test]
fn nested_whole_pixel_clips_are_their_intersection() {
    let mut p = TinySkiaPainter::new(W, H);
    rect_clip(&mut p, Affine::IDENTITY, 10.0, 20.0, 300.0, 250.0);
    rect_clip(&mut p, Affine::IDENTITY, 100.0, 0.0, 380.0, 120.0);
    assert_full(&p, r(100, 20, 300, 120));
    p.pop_layer();
    assert_full(&p, r(10, 20, 300, 250));
    p.pop_layer();
    assert!(p.clip_mask.is_none());
    assert_eq!(p.take_stats().clip_mask_px, 0);
}

#[test]
fn inside_a_mask_of_bytes_only_where_it_is_full() {
    let mut p = TinySkiaPainter::new(W, H);
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &PaintShape::RoundedRect(RoundedRect::new(0.0, 0.0, 300.0, 200.0, 20.0)),
    );
    let outer_full = p.clip_mask.as_ref().unwrap().full;
    assert!(!outer_full.is_empty());
    // Inside the rounded clip's fully covered part: the rect itself.
    rect_clip(&mut p, Affine::IDENTITY, 50.0, 50.0, 150.0, 150.0);
    assert_full(&p, r(50, 50, 150, 150));
    p.pop_layer();
    // Over its corner: the product has the corner's partial bytes.
    rect_clip(&mut p, Affine::IDENTITY, 0.0, 0.0, 100.0, 100.0);
    let m = p.clip_mask.as_ref().unwrap();
    assert!(!m.mask.is_full());
    let v = MaskView::new(&m.mask);
    assert_eq!(v.at(0, 0), 0, "the corner is cut");
    assert_eq!(v.at(60, 60), 255);
    p.pop_layer();
    p.pop_layer();
}

#[test]
fn a_one_rect_damage_clip_is_a_full_mask() {
    let mut p = TinySkiaPainter::new(W, H);
    let mut damage = DamageRegion::new(W as f64, H as f64);
    damage.add(Rect::new(40.0, 30.0, 140.0, 90.0));
    p.push_damage_clip(&damage);
    assert_full(&p, r(40, 30, 140, 90));
    assert!(p.clip_mask.as_ref().unwrap().damage_only);
    // A scroller under it: their intersection, no bytes.
    rect_clip(&mut p, Affine::IDENTITY, 0.0, 50.0, W as f64, H as f64);
    assert_full(&p, r(40, 50, 140, 90));
    p.pop_layer();
    assert!(p.clip_mask.as_ref().unwrap().damage_only);
    p.pop_layer();
}

#[test]
fn a_full_mask_reads_255_inside_and_0_outside() {
    let m = tiny_skia::Mask::new_full_at(10, 20, 3, 2).unwrap();
    let v = MaskView::new(&m);
    assert_eq!((v.at(10, 20), v.at(12, 21)), (255, 255));
    for (x, y) in [(9, 20), (13, 20), (10, 19), (10, 22)] {
        assert_eq!(v.at(x, y), 0, "({x}, {y})");
    }
    assert_eq!(
        v.row(21, 8, 15).collect::<Vec<_>>(),
        [0, 0, 255, 255, 255, 0, 0]
    );
    assert_eq!(v.row(19, 8, 12).collect::<Vec<_>>(), [0; 4]);
    assert_eq!(v.row_slice(20, 10, 13), None, "no bytes to borrow");
}

/// A fill through a full mask, and through the same clip in reference mode
/// (a surface-sized mask of bytes), writes the same pixels.
#[test]
fn a_full_mask_paints_like_the_reference() {
    let paint = |reference: bool| {
        let mut p = TinySkiaPainter::new(W, H);
        p.set_reference_mode(reference);
        p.fill_white();
        rect_clip(&mut p, Affine::IDENTITY, 30.0, 40.0, 230.0, 160.0);
        assert_eq!(p.clip_mask.as_ref().unwrap().mask.is_full(), !reference);
        p.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            &peniko::Brush::Solid(peniko::Color::from_rgba8(20, 120, 200, 180)),
            &PaintShape::RoundedRect(RoundedRect::new(10.3, 10.6, 260.2, 190.7, 30.0)),
        );
        p.pop_layer();
        p.pixels().to_vec()
    };
    let (fast, reference) = (paint(false), paint(true));
    assert!(fast == reference, "the pixels differ");
    assert!(
        fast.chunks(4).any(|px| px != [255; 4]),
        "something was drawn"
    );
}

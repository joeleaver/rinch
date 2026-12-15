//! The drag ghost's contribution to the software renderer's dirty region (#173).
//!
//! The ghost is blitted into the framebuffer after the document paint, so no
//! DOM node owns its pixels and `compute_dirty_region` cannot see them. The
//! frame that stops drawing the ghost therefore has to be told, by hand, to
//! clear where it used to be.
//!
//! Gated on `software_shell`, which every `windowing` build sets, with the GPU
//! renderer or without it (`build.rs`), so these run under `cargo test
//! --workspace` and in CI's software-only `feature-gated` lines alike.

use super::*;
use peniko::kurbo::Rect;

/// The box of a `w` x `h` snapshot, as `paint_subtree_bounds` gives one
/// that paints nothing past its box.
fn boxed(w: u32, h: u32) -> Rect {
    Rect::new(0.0, 0.0, w as f64, h as f64)
}

/// Every number here is a device (physical) pixel: the translate is the
/// blit's and the scene's, the pixmap's extent the blit's.
#[test]
fn the_rect_is_the_span_the_ghost_covers() {
    let r =
        RinchApp::ghost_overlay_rect(297.0, 501.0, Some(boxed(239, 40)), boxed(239, 40), 900, 700)
            .unwrap();
    assert_eq!(r, Rect::new(297.0, 501.0, 536.0, 541.0));
}

/// Vello draws the ghost at the fractional translate: its right and
/// bottom edges antialias into the pixels past the truncated span, and a
/// rect cut there left a line of each edge behind at every place the
/// ghost moved from.
#[test]
fn a_fractional_translate_takes_the_pixels_its_edges_reach() {
    let r =
        RinchApp::ghost_overlay_rect(297.4, 501.6, Some(boxed(239, 40)), boxed(239, 40), 900, 700)
            .unwrap();
    assert_eq!(r, Rect::new(297.0, 501.0, 537.0, 542.0));
}

/// What the subtree paints past its box (an outline, a shadow) is the
/// ghost's too.
#[test]
fn what_paints_past_the_box_is_covered() {
    let bounds = Rect::new(-3.0, -2.0, 245.0, 48.0);
    let r =
        RinchApp::ghost_overlay_rect(297.0, 501.0, Some(boxed(239, 40)), bounds, 900, 700).unwrap();
    assert_eq!(r, Rect::new(294.0, 499.0, 542.0, 549.0));
}

/// The software pixmap holds what paints past the box as well, so its
/// blit starts left of and above the truncated translate (#3065).
#[test]
fn a_pixmap_reaching_past_the_box_is_covered_from_its_origin() {
    let (pixmap, bounds) = (
        Rect::new(-60.0, -30.0, 180.0, 90.0),
        Rect::new(-59.5, -29.5, 179.5, 89.5),
    );
    let r = RinchApp::ghost_overlay_rect(297.7, 501.0, Some(pixmap), bounds, 900, 700).unwrap();
    assert_eq!(r, Rect::new(237.0, 471.0, 478.0, 591.0));
}

/// A ghost whose reach is off the surface damages nothing, however far
/// its subtree paints past its box (#3065: one that could not be
/// bounded damaged the whole surface on every frame, off-screen too).
#[test]
fn a_reach_entirely_off_screen_contributes_nothing() {
    let bounds = Rect::new(-40.0, -40.0, 400.0, 300.0);
    assert!(
        RinchApp::ghost_overlay_rect(-900.0, 10.0, Some(boxed(239, 40)), bounds, 900, 700)
            .is_none()
    );
}

#[test]
fn a_ghost_hanging_off_the_top_left_is_clipped_to_the_surface() {
    let r =
        RinchApp::ghost_overlay_rect(-30.0, -12.0, Some(boxed(239, 40)), boxed(239, 40), 900, 700)
            .unwrap();
    assert_eq!(r, Rect::new(0.0, 0.0, 209.0, 28.0));
}

#[test]
fn a_ghost_hanging_off_the_bottom_right_is_clipped_to_the_surface() {
    let r =
        RinchApp::ghost_overlay_rect(800.0, 680.0, Some(boxed(239, 40)), boxed(239, 40), 900, 700)
            .unwrap();
    assert_eq!(r, Rect::new(800.0, 680.0, 900.0, 700.0));
}

#[test]
fn a_ghost_entirely_off_screen_contributes_nothing() {
    let off = |tx, ty, w, h| {
        RinchApp::ghost_overlay_rect(tx, ty, Some(boxed(w, h)), boxed(w, h), 900, 700)
    };
    assert!(off(-400.0, 10.0, 239, 40).is_none());
    assert!(off(10.0, 900.0, 239, 40).is_none());
    assert!(off(10.0, 10.0, 0, 40).is_none());
}

/// At scale 2 the snapshot pixmap and the blit offsets are already doubled,
/// and the framebuffer is 1800x1400 — so a ghost past the 900px logical
/// width is nowhere near the edge and must not be clipped. Reading the rect
/// in logical pixels would truncate it here and leave half the ghost behind.
#[test]
fn the_rect_is_device_pixels_not_logical() {
    let r = RinchApp::ghost_overlay_rect(
        1000.0,
        800.0,
        Some(boxed(478, 80)),
        boxed(478, 80),
        1800,
        1400,
    )
    .unwrap();
    assert_eq!(r, Rect::new(1000.0, 800.0, 1478.0, 880.0));
}

// The ghost's old and new rects join the frame's damage in
// `build_pixels`; `app::tests::named_damage_tests` pins that with pixels.

use super::*;
use crate::paint::painter::{BlendMode, Painter, Refusal, SplitVerdict, SurfaceSplit};
use peniko::Fill;

const WINDOW: Rect = Rect::new(0.0, 0.0, 800.0, 600.0);

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> PaintShape {
    PaintShape::Rect(Rect::new(x0, y0, x1, y1))
}

fn painter() -> VelloPainter {
    let mut p = VelloPainter::new();
    p.set_tile_target(WINDOW);
    p
}

/// Off the tile grid on every side: 15..33 touches columns 0, 1 and 2.
/// On it, a far edge at a tile's end does not touch the next.
#[test]
fn a_box_costs_every_tile_it_touches() {
    let cost = |x0, y0, x1, y1| tile_cost(Rect::new(x0, y0, x1, y1), WINDOW);
    assert_eq!(cost(15.0, 31.0, 33.0, 33.0), 3 * 2);
    assert_eq!(cost(16.0, 32.0, 32.0, 48.0), 1);
    assert_eq!(cost(16.5, 32.5, 31.5, 47.5), 1);
}

/// The target cuts first, so a box only part on it pays only that part,
/// and the plane pays the target, which is 50x38 here.
#[test]
fn the_target_cuts_a_box() {
    assert_eq!(tile_cost(EVERYWHERE, WINDOW), 1900);
    assert_eq!(tile_cost(Rect::new(-40.0, -40.0, 17.0, 17.0), WINDOW), 4);
    // Past the far corner of an 809x601 target, whose last tiles are short.
    let target = Rect::new(0.0, 0.0, 809.0, 601.0);
    assert_eq!(tile_cost(Rect::new(790.0, 592.0, 900.0, 700.0), target), 2);
}

#[test]
fn a_box_with_no_area_costs_nothing() {
    let cost = |r| tile_cost(r, WINDOW);
    assert_eq!(cost(Rect::new(20.0, 20.0, 20.0, 400.0)), 0);
    assert_eq!(cost(Rect::new(20.0, 20.0, 400.0, 20.0)), 0);
    assert_eq!(cost(Rect::new(900.0, 0.0, 1000.0, 100.0)), 0, "off target");
    assert_eq!(tile_cost(Rect::new(0.0, 0.0, 100.0, 100.0), Rect::ZERO), 0);
}

/// With no target nothing is cut, and the plane saturates.
#[test]
fn with_no_target_a_plane_saturates() {
    assert_eq!(tile_cost(EVERYWHERE, EVERYWHERE), u64::MAX);
}

/// A clip and each kind of layer pay for their device bounds; an elided
/// clip pays nothing, and a scale reaches the bounds.
#[test]
fn the_painter_counts_what_it_pushes_and_not_what_it_elides() {
    let mut p = painter();
    let t = Affine::IDENTITY;
    p.push_clip(Fill::NonZero, t, &rect(8.0, 8.0, 408.0, 208.0));
    assert_eq!(p.clip_tiles(), 26 * 13, "x tiles 0..26, y tiles 0..13");
    p.push_clip(Fill::NonZero, t, &rect(0.0, 0.0, 800.0, 600.0));
    assert_eq!(p.clip_tiles(), 26 * 13, "the elided clip is free");
    p.push_layer(BlendMode::Normal, 0.5, t, &rect(0.0, 0.0, 32.0, 16.0));
    assert_eq!(p.clip_tiles(), 26 * 13 + 2);
    p.push_isolated_layer(0.5, t, &rect(0.0, 16.0, 16.0, 32.0));
    assert_eq!(p.clip_tiles(), 26 * 13 + 2 + 1);
    for _ in 0..4 {
        p.pop_layer();
    }
    p.push_clip(Fill::NonZero, Affine::scale(2.0), &rect(0.0, 0.0, 8.5, 8.5));
    assert_eq!(p.clip_tiles(), 26 * 13 + 2 + 1 + 4, "17 device px: 2x2");
    p.pop_layer();
    p.reset();
    assert_eq!(p.clip_tiles(), 0);
}

/// A rotated clip pays for its axis-aligned device box: a 32-square turned
/// 45 degrees about its centre at (64, 64) spans 45.25 pixels.
#[test]
fn a_rotated_clip_pays_for_its_device_box() {
    let mut p = painter();
    let t = Affine::rotate_about(std::f64::consts::FRAC_PI_4, (64.0, 64.0));
    p.push_clip(Fill::NonZero, t, &rect(48.0, 48.0, 80.0, 80.0));
    // 41.37..86.63: tiles 2..6 on each axis.
    assert_eq!(p.clip_tiles(), 4 * 4);
}

/// An appended scene (a drag ghost) adds what its painter counted.
#[test]
fn an_appended_scene_brings_its_count() {
    let mut ghost = VelloPainter::new();
    ghost.push_clip(Fill::NonZero, Affine::IDENTITY, &rect(0.0, 0.0, 16.0, 32.0));
    ghost.pop_layer();
    let mut p = painter();
    p.append_scene(&ghost, Affine::translate((5.0, 5.0)));
    assert_eq!(p.clip_tiles(), 2);
    p.append(&ghost);
    assert_eq!(p.clip_tiles(), 4);
}

fn split(p: &mut VelloPainter, content: Rect) {
    let verdict = p.split_surface(&SurfaceSplit {
        surface_id: 1,
        content,
        node_transform: Affine::IDENTITY,
        inner: None,
        clip_to_content: false,
        image_transform: Affine::translate((content.x0, content.y0)),
        extents: (content.width() as u32, content.height() as u32),
        straight_alpha: false,
        ink: content,
        base: None,
    });
    assert_eq!(verdict, SplitVerdict::Split);
}

fn solid() -> Brush {
    Brush::Solid(peniko::Color::WHITE)
}

/// Opened for slicing with nothing to split, a frame counts as an unsliced
/// one does: an elided clip stays out of the window's scene.
#[test]
fn a_sliced_frame_counts_only_the_clips_in_its_scene() {
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(8.0, 8.0, 408.0, 208.0),
    );
    p.push_clip(
        Fill::NonZero,
        Affine::IDENTITY,
        &rect(0.0, 0.0, 800.0, 600.0),
    );
    p.pop_layer();
    p.pop_layer();
    assert!(p.take_slices().is_empty());
    assert_eq!(p.clip_tiles(), 26 * 13);
}

/// The inverse clip costs the target each time a draw across a surface's
/// region opens it: it reaches past the window, and its hole saves nothing.
#[test]
fn the_inverse_clip_costs_the_target_each_time_it_opens() {
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    split(&mut p, Rect::new(160.0, 160.0, 320.0, 320.0));
    let across = rect(100.0, 100.0, 200.0, 200.0);
    for _ in 0..2 {
        p.fill(Fill::NonZero, Affine::IDENTITY, &solid(), &across);
        // A push closes the inverse clip, so the next draw opens it again.
        p.push_clip(Fill::NonZero, Affine::IDENTITY, &rect(0.0, 0.0, 16.0, 16.0));
        p.pop_layer();
    }
    let slices = p.take_slices();
    assert_eq!(slices.len(), 1);
    // Two inverse clips, two clips in below, and the two pushes mirrored
    // into `above_in` (which keeps the draws): tile (0, 0) each.
    assert_eq!(p.clip_tiles(), 2 * 1900 + 2 + 2);
    // A partial target cuts the inverse clip.
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(Rect::new(0.0, 0.0, 320.0, 320.0));
    split(&mut p, Rect::new(160.0, 160.0, 320.0, 320.0));
    p.fill(Fill::NonZero, Affine::IDENTITY, &solid(), &across);
    p.take_slices();
    assert_eq!(p.clip_tiles(), 20 * 20);
}

/// A slice's above scene nothing was drawn in is dropped, not rendered, so
/// the pushes mirrored into it cost nothing; one with a draw pays, cut by
/// the target it is rendered to: R's far corner, not the window.
#[test]
fn a_slice_pays_only_for_a_scene_it_keeps() {
    let region = Rect::new(160.0, 160.0, 320.0, 320.0);
    let big = rect(8.0, 8.0, 780.0, 580.0);
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    split(&mut p, region);
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &big);
    p.pop_layer();
    let window_cost = tile_cost(Rect::new(8.0, 8.0, 780.0, 580.0), WINDOW);
    p.take_slices();
    assert_eq!(p.clip_tiles(), window_cost, "above_in has no draw");

    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    split(&mut p, region);
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &big);
    p.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        &solid(),
        &rect(200.0, 200.0, 210.0, 210.0),
    );
    p.pop_layer();
    p.take_slices();
    assert_eq!(p.clip_tiles(), window_cost + 20 * 20);
}

/// What closes after the split starts `above_out` with what is still open
/// replayed, an elided clip included: the slices render it as before.
#[test]
fn a_replayed_clip_pays_in_above_out() {
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    let outer = rect(0.0, 0.0, 800.0, 600.0);
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &outer);
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &outer);
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &outer);
    assert_eq!(p.clip_tiles(), 1900, "the two inside it are elided");
    split(&mut p, Rect::new(160.0, 160.0, 320.0, 320.0));
    p.pop_layer();
    p.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        &solid(),
        &rect(200.0, 200.0, 210.0, 210.0),
    );
    p.pop_layer();
    p.pop_layer();
    let slices = p.take_slices();
    assert!(slices[0].above_out.is_some());
    assert_eq!(
        p.clip_tiles(),
        1900 + 2 * 20 * 20,
        "two replayed, in 320x320"
    );
}

/// A clip that is not a whole-pixel rect makes the ancestors a mask scene,
/// which is rendered too.
#[test]
fn a_mask_scene_pays_for_its_clips() {
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    let ring = PaintShape::RoundedRect(peniko::kurbo::RoundedRect::new(
        150.0, 150.0, 330.0, 330.0, 8.0,
    ));
    p.push_clip(Fill::NonZero, Affine::IDENTITY, &ring);
    let in_scene = 12 * 12;
    assert_eq!(p.clip_tiles(), in_scene, "tiles 9..21");
    split(&mut p, Rect::new(160.0, 160.0, 320.0, 320.0));
    p.pop_layer();
    p.take_slices();
    // In the mask, cut by R's far corner: tiles 9..20.
    assert_eq!(p.clip_tiles(), in_scene + 11 * 11);
}

/// A split the painter refuses leaves the surface in the scene, and adds
/// no mask.
#[test]
fn a_refused_split_adds_nothing() {
    let mut p = VelloPainter::new();
    p.begin_slicing(WINDOW);
    p.set_tile_target(WINDOW);
    p.refuse_split(&[1]);
    let content = Rect::new(160.0, 160.0, 320.0, 320.0);
    let verdict = p.split_surface(&SurfaceSplit {
        surface_id: 1,
        content,
        node_transform: Affine::IDENTITY,
        inner: None,
        clip_to_content: false,
        image_transform: Affine::translate((160.0, 160.0)),
        extents: (160, 160),
        straight_alpha: false,
        ink: content,
        base: None,
    });
    assert_eq!(verdict, SplitVerdict::InScene(Refusal::MemoryCap));
    assert!(p.take_slices().is_empty());
    assert_eq!(p.clip_tiles(), 0);
}

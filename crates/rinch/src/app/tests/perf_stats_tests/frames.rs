//! What a frame records: full-repaint reasons, repainted regions, effect runs.

use super::helpers::{SIZE, frame, frame_at, mount};
use crate::app::*;
use rinch_dom::perf::Counter;

#[test]
fn the_first_frame_is_a_full_repaint_for_that_reason() {
    let (mut app, _) = mount();
    let s = frame(&mut app);
    assert_eq!(s.get(Counter::PaintFrames), 1);
    assert_eq!(s.get(Counter::RepaintFull), 1);
    assert_eq!(s.get(Counter::RepaintFullFirstFrame), 1);
    assert_eq!(s.get(Counter::RepaintedPx), 800 * 600);
    assert_eq!(s.get(Counter::SurfacePx), 800 * 600);
    assert!(s.get(Counter::PaintNodesVisited) > 0);
    assert!(s.get(Counter::TimePaintNs) > 0);
}

#[test]
fn a_redraw_with_nothing_dirty_paints_nothing() {
    let (mut app, _) = mount();
    frame(&mut app);
    let _ = app.build_pixels(1.0, SIZE, false);
    let s = app.end_perf_frame().unwrap();
    assert_eq!(s.get(Counter::PaintFrames), 0);
    assert_eq!(s.get(Counter::PaintCachedFrames), 1);
    assert_eq!(s.get(Counter::PaintNodesVisited), 0);
}

/// A colour-only hover repaints a dirty region, not the window.
#[test]
fn a_hover_repaints_a_region_and_counts_its_hit_tests() {
    let (mut app, _) = mount();
    frame(&mut app);
    app.handle_event(PlatformEvent::MouseMove { x: 20.0, y: 30.0 }, SIZE, 1.0);
    let s = frame(&mut app);
    // Exact, like the rinch-dom baselines: a counter that stops counting must
    // fail here, not read as a saving.
    for (c, want) in [
        (Counter::RepaintPartial, 1),
        (Counter::RepaintFull, 0),
        (Counter::PaintFrames, 1),
        // One row's 20px box plus the 4px dirty margin on each side.
        (Counter::RepaintedPx, 800 * 28),
        (Counter::SurfacePx, 800 * 600),
        (Counter::TaffyRootComputes, 0),
        // Paint-only: no text input changed, so no text layout was dropped.
        (Counter::LayoutSkippedTextOnly, 0),
        (Counter::LayoutSkippedPaintOnly, 1),
        (Counter::ElementsCascaded, 1),
        // The row's text is not re-shaped: only its background changed. It
        // was 1 while every restyle dropped every text layout under the
        // restyled node (update-path audit F1.1).
        (Counter::ShapeIfcBuild, 0),
        // One hit test, shared by hover and cursor; the `data-onmousemove`
        // walk is skipped because no node carries the attribute (update-path
        // audit F2.1 — it used to be 2 tests and 26 visits).
        (Counter::HitTests, 1),
        // The body, the root div and the row under the pointer: every other
        // row's subtree extent misses the point.
        (Counter::HitTestNodesVisited, 3),
        // The layout before this move invalidated the hit cache, so the move
        // computes the extents it consults once (the body's in-flow children
        // and what is under them) and builds the body's sequence once; paint
        // builds its own: 1 + 1.
        //
        // 14 → 15 (#509, #826): `mount`'s `<style>` element is `display:
        // none` with its CSS source as a text child — the #509 shape.
        // Before the fix that text was wrongly flowed by the `<style>`
        // element's own (dead) IFC, so `flow_extent`'s
        // `child.is_text() && child.ifc_root.is_some()` skip excused it from
        // its own extent computation; fixed, it is walked once as an
        // ordinary (0x0) child.
        (Counter::HitExtentsComputed, 15),
        (Counter::StackingOrderBuilds, 2),
        (Counter::PaintNodesVisited, 5),
        // The software painter. One clip: the dirty region's own, one
        // whole-pixel rect, so a full mask that holds no bytes (#3660; it
        // was filled over the region plus its 2px bookkeeping pad, 800 x 32,
        // before). The glyphs of the three "row N" lines the region touches
        // come from the cache the first frame filled: 15 hits, no
        // rasterising.
        (Counter::ClipMasks, 1),
        (Counter::ClipMaskPx, 0),
        (Counter::GlyphAtlasMisses, 0),
        (Counter::GlyphAtlasHits, 15),
        // Nothing to allocate: the mask has no buffer, and the frame opens
        // no layer.
        (Counter::PaintSurfaceAllocs, 0),
        (Counter::PaintLayers, 0),
    ] {
        assert_eq!(s.get(c), want, "{}: {s:?}", c.name());
    }
}

/// Later partial frames allocate nothing. Each damage clip here is one
/// whole-pixel rect, a full mask with no buffer (#3660), so a frame whose
/// damage is larger than the last (the hover moving two rows down: the old
/// row and the new one, 57 600 mask bytes before #3660) allocates nothing
/// either. How the pool grows for masks of bytes is
/// `rinch-dom`'s `bounded_mask_tests`.
#[test]
fn a_second_partial_frame_allocates_nothing() {
    let (mut app, _) = mount();
    frame(&mut app);
    app.handle_event(PlatformEvent::MouseMove { x: 20.0, y: 30.0 }, SIZE, 1.0);
    frame(&mut app);
    app.handle_event(PlatformEvent::MouseMove { x: 20.0, y: 70.0 }, SIZE, 1.0);
    let s = frame(&mut app);
    assert_eq!(s.get(Counter::RepaintPartial), 1, "{s:?}");
    assert_eq!(
        s.get(Counter::DamageRects),
        1,
        "one rect: a full mask {s:?}"
    );
    assert_eq!(s.get(Counter::ClipMasks), 1, "{s:?}");
    assert_eq!(s.get(Counter::ClipMaskPx), 0, "{s:?}");
    assert_eq!(s.get(Counter::PaintSurfaceAllocs), 0, "{s:?}");
    // Back again: the same two rows.
    app.handle_event(PlatformEvent::MouseMove { x: 20.0, y: 30.0 }, SIZE, 1.0);
    let s = frame(&mut app);
    assert_eq!(s.get(Counter::RepaintPartial), 1, "{s:?}");
    assert_eq!(s.get(Counter::ClipMaskPx), 0, "{s:?}");
    assert_eq!(s.get(Counter::PaintSurfaceAllocs), 0, "{s:?}");
    assert_eq!(s.get(Counter::GlyphAtlasMisses), 0, "{s:?}");
    assert!(s.get(Counter::GlyphAtlasHits) > 0, "{s:?}");
}

/// Moving an absolute box by its insets takes the inset fast path, which
/// used to throw the whole previous frame away (#280). It repaints a region
/// now: the box's old rect and its new one.
#[test]
fn the_inset_fast_path_repaints_a_region() {
    let (mut app, float) = mount();
    frame(&mut app);
    // A warm-up move. The first Taffy pass after mount also reports the
    // direct text children of every IFC root, whose `layout` the IFC pass
    // wrote and the Taffy read then zeroes — a one-off, whole-width region
    // that has nothing to do with the box (pre-existing).
    float.set_style("left", "20px");
    frame(&mut app);
    float.set_style("left", "40px");
    let s = frame(&mut app);
    assert_eq!(s.get(Counter::RepaintFull), 0, "{s:?}");
    assert_eq!(s.get(Counter::RepaintPartial), 1, "{s:?}");
    assert!(
        s.get(Counter::RepaintedPx) < s.get(Counter::SurfacePx) / 10,
        "{s:?}"
    );
}

#[test]
fn a_resize_is_a_full_repaint_for_that_reason() {
    let (mut app, _) = mount();
    frame(&mut app);
    let s = frame_at(&mut app, (801, 600));
    assert_eq!(s.get(Counter::RepaintFullResize), 1, "{s:?}");
    // The resize flips no media query and nothing here is sized in viewport
    // units, so it restyles nothing: only layout and paint run
    // (`RinchDocument::restyle_for_viewport_change`).
    assert_eq!(s.get(Counter::FullRestyleViewport), 0, "{s:?}");
    assert_eq!(s.get(Counter::ElementsCascaded), 0, "{s:?}");
}

/// A previous frame thrown away by something that recorded no reason still
/// counts, as `repaint_full_invalidated`.
#[test]
fn an_unattributed_invalidation_is_still_counted() {
    let (mut app, _) = mount();
    frame(&mut app);
    app.has_previous_frame = false;
    app.mark_scene_dirty();
    let _ = app.build_pixels(1.0, SIZE, false);
    let s = app.end_perf_frame().unwrap();
    assert_eq!(s.get(Counter::RepaintFullInvalidated), 1, "{s:?}");
}

/// The reactive counters are folded in per frame, as deltas.
#[test]
fn effect_runs_are_folded_into_the_frame() {
    let (mut app, _) = mount();
    frame(&mut app);
    let sig = rinch_core::reactive::Signal::new(0);
    let _e = rinch_core::reactive::Effect::new(move || {
        let _ = sig.get();
    });
    let before = app.end_perf_frame().unwrap();
    assert!(
        before.get(Counter::EffectRuns) >= 1,
        "the effect's first run"
    );
    sig.set(1);
    sig.set(2);
    let s = app.end_perf_frame().unwrap();
    assert_eq!(s.get(Counter::EffectRuns), 2, "{s:?}");
    assert_eq!(s.get(Counter::SignalNotifies), 2, "{s:?}");
}

#[test]
fn last_frame_total_and_reset() {
    let (mut app, _) = mount();
    let first = frame(&mut app);
    assert_eq!(app.last_frame_perf(), first);
    frame(&mut app);
    assert!(app.total_perf().get(Counter::PaintFrames) >= 1);
    app.reset_perf();
    assert!(app.total_perf().is_empty());
    assert!(app.last_frame_perf().is_empty());
}

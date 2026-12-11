//! Every full-repaint reason, theme and scale changes, and a partial relayout's repaint.

use super::helpers::{ROW_CSS, static_page};
use crate::app::perf_expect::*;
use crate::app::*;
use rinch_dom::perf::Counter::*;

// ── A relayout beside a page of text (#2734) ──────────────────────────────

/// Thirty paragraphs of text and, off to the side, an absolutely positioned
/// gauge whose width is set: one frame that relays out and restyles
/// the gauge alone.
///
/// The damage is the gauge's old and new box. It was every paragraph too: a
/// text child of an IFC root got its box from the root's lines when they
/// were shaped, and every later layout read Taffy's `0x0` for it instead, so
/// the first relayout after the paragraphs were shaped pushed all thirty
/// texts paint-dirty and named their boxes — a full repaint for the region
/// (`repaint_full_region_too_large`), 480000 px, where the gauge needs
/// 2142. Positive control: the frame paints, and repaints part of the window.
#[test]
fn a_relayout_beside_a_page_of_text_repaints_only_the_change() {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(
            "body { font-family: sans-serif; font-size: 14px; line-height: 18px; }
             p { margin: 0; }
             .gauge { position: absolute; left: 600px; top: 560px; width: 100px;
                      height: 10px; background: rgb(0, 0, 200); }",
        );
        style.append_child(&css);
        root.append_child(&style);
        for i in 0..30 {
            let p = scope.create_element("p");
            let t = scope.create_text(&format!("Paragraph {i} of the page's text"));
            p.append_child(&t);
            root.append_child(&p);
        }
        let gauge = scope.create_element("div");
        gauge.set_attribute("class", "gauge");
        root.append_child(&gauge);
        *out2.borrow_mut() = Some(gauge.clone());
        root
    });
    let gauge = out.borrow().clone().unwrap();
    let s = interaction(&mut app, |_| gauge.set_style("width", "111px"));
    assert_eq!(s.get(RepaintPartial), 1, "positive control: {s:?}");
    expect_frame(
        "relayout beside a page of text",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (TaffyStyleChanges, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 1),
            (AbsBoxesVisited, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 2142),
            (SurfacePx, 480000),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
            (ClipMasks, 1),
            (ClipMaskPx, 2706),
            (PaintSurfaceAllocs, 1),
        ],
    );
}

// ── Theme and scale ────────────────────────────────────────────────────────

/// A dark-mode toggle: the document restyles in full and the frame repaints in
/// full, for the theme reason.
///
/// No paint layout is rebuilt (`shape_ifc_build` 0, #913): the one variable the
/// toggle changes is used by no text here, and the full restyle drops an IFC's
/// layout only when that IFC's typography moved. It used to drop all of them —
/// 211, every row and side-scroller row.
///
/// And no Taffy measure call (`taffy_measure_calls` 0, was 1): the
/// whole-document IFC pass used to `set_style` every childless block to apply
/// the one-line floor, which dirtied the page's one childless leaf; #296
/// removed the floor.
#[cfg(feature = "theme")]
#[test]
fn a_theme_toggle_restyles_and_repaints_in_full_for_the_theme() {
    let mut app = static_page();
    app.set_owned_theme_css(Some(":root { --rinch-primary-color: #4dabf7; }".into()));
    settle(&mut app);
    app.set_owned_theme_css(Some(":root { --rinch-primary-color: #1864ab; }".into()));
    let s = interaction(&mut app, |app| {
        app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    });
    assert_eq!(s.get(RepaintFullTheme), 1, "positive control: {s:?}");
    expect_frame(
        "theme toggle",
        &s,
        &[
            (StyleResolves, 2),
            (ElementsCascaded, 216),
            (StyleNodesVisited, 427),
            (FullRestyles, 1),
            (FullRestyleTheme, 1),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 216),
            (ShapePaint, 1),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcFullPasses, 1),
            (IfcFullTheme, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 2),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullTheme, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 136),
            // #536, see `full_repaint_resize` above: `.field`'s UA `overflow:
            // clip` now clips to its padding box, 2px inset for its `border:
            // 2px inset`, tight enough that `clip_cuts_nothing`'s elision no
            // longer applies — one extra `push_clip` (the field's own) and
            // the extra pixels are that bracket's own area. This fixture is
            // `theme`-gated so it was not caught by the original PR's
            // `--features desktop` run; a merge-with-main CI failure under
            // `--features desktop,embed,theme,clipboard,debug` found it.
            (ClipMasks, 2),
            (ClipMaskPx, 38656),
        ],
    );
}

/// A scale-factor change (the window dragged to a 2x display): the document
/// restyles for the device pixel ratio, and the surface — twice the pixels —
/// repaints in full. The frame's reason is `resize` (the surface resize is
/// decided first), not `restyle`: both apply, and one full repaint is counted.
#[test]
fn a_scale_factor_change_restyles_and_repaints_in_full() {
    let mut app = static_page();
    app.handle_event(PlatformEvent::ScaleFactorChanged(2.0), SIZE, 2.0);
    about_to_wait(&mut app);
    let s = paint_at(&mut app, 2.0);
    assert_eq!(s.get(FullRestyleDpr), 1, "positive control: {s:?}");
    expect_frame(
        "scale factor 1 -> 2",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 216),
            (StyleNodesVisited, 427),
            (FullRestyles, 1),
            (FullRestyleDpr, 1),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 216),
            (ShapePaint, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 2),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullResize, 1),
            (RepaintedPx, 1920000),
            (SurfacePx, 1920000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            // The field's "typed" is in the UA sheet's 13.3333px since #1194,
            // not the body's 14px, so its `e` and `d` no longer share the
            // 14px images "side" rasterised: two hits became misses.
            (GlyphAtlasHits, 102),
            (GlyphAtlasMisses, 34),
            // #536: the field's UA `overflow: clip` now clips to its padding
            // box (2px inset for its `border: 2px inset`), which is tight
            // enough that `clip_cuts_nothing` no longer elides the push — see
            // the comment on the same move in `a_focused_input_idles_for_free`.
            (ClipMasks, 2),
            (ClipMaskPx, 149920),
            // 1 → 2 (#3314): the resize emptied the pool, and the two masks
            // are now each the size of their clip, so the second, larger
            // one cannot reuse the first's buffer as the one surface-sized
            // mask used to serve both.
            (PaintSurfaceAllocs, 2),
        ],
    );
}

// ── Every full-repaint reason (#879) ───────────────────────────────────────
//
// `first_frame`, `resize` and `invalidated` are pinned in `perf_stats_tests`,
// `restyle` and `unattributed` in `named_damage_tests`, each by its own
// counter alone. These assert the whole frame for every reason, so relabelling
// one reason as another fails here.

/// The first frame: no previous pixels.
#[test]
fn full_repaint_first_frame() {
    let mut app = new_app(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "font-family: sans-serif; font-size: 14px; line-height: 20px",
        );
        let t = scope.create_text("hello");
        root.append_child(&t);
        root
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    app.reset_perf();
    let s = paint(&mut app);
    expect_frame(
        "full repaint: first frame",
        &s,
        &[
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullFirstFrame, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
            (GlyphAtlasMisses, 5),
        ],
    );
}

/// The surface was resized. No paint layout is built (`shape_ifc_build` 0,
/// 10 until #3243): each of the page's paragraphs keeps lines that fit the
/// new width too, so they break and are placed the same there
/// (`rinch_dom`'s `ifc::WidthKeep`).
#[test]
fn full_repaint_resize() {
    let mut app = static_page();
    app.resize_layout(SIZE.0 + 1, SIZE.1);
    let _ = app.build_pixels(1.0, (SIZE.0 + 1, SIZE.1), false);
    let s = app.end_perf_frame().unwrap();
    expect_frame(
        "full repaint: resize",
        &s,
        &[
            (StyleResolves, 1),
            (TaffyStyleSyncs, 2),
            (ShapeMeasureIfc, 10),
            (ShapePaint, 1),
            (LayoutResolves, 1),
            (TaffyRootComputes, 1),
            (TaffyMeasureCalls, 11),
            (AbsBoxesVisited, 2),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullResize, 1),
            (RepaintedPx, 480600),
            (SurfacePx, 480600),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 136),
            // #536: `.field`'s UA `overflow: clip` now clips to its padding
            // box, 2px inset on every side for its `border: 2px inset` — tight
            // enough that `clip_cuts_nothing` no longer elides the push (see
            // `a_focused_input_idles_for_free`). All four `full_repaint_*`
            // fixtures below share `static_page()` and move identically.
            (ClipMasks, 2),
            (ClipMaskPx, 38656),
            // 1 → 2 (#3314): the resize emptied the pool, and the masks are
            // now each the size of their clip, so the larger second one
            // grows the buffer the first left behind.
            (PaintSurfaceAllocs, 2),
        ],
    );
}

/// Something marked the scene dirty without naming what changed, and nothing
/// else was damaged.
#[test]
fn full_repaint_unattributed() {
    let mut app = static_page();
    app.mark_scene_dirty();
    let s = paint(&mut app);
    expect_frame(
        "full repaint: unattributed",
        &s,
        &[
            (ShapePaint, 1),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullUnattributed, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 136),
            // #536, see `full_repaint_resize` above.
            (ClipMasks, 2),
            (ClipMaskPx, 38656),
        ],
    );
}

/// The damage covers half the surface or more.
#[test]
fn full_repaint_region_too_large() {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(ROW_CSS);
        style.append_child(&css);
        root.append_child(&style);
        let big = scope.create_element("div");
        big.set_attribute("class", "big");
        root.append_child(&big);
        *out2.borrow_mut() = Some(big.clone());
        root
    });
    let big = out.borrow().clone().unwrap();
    let s = interaction(&mut app, |_| big.set_attribute("class", "big on"));
    expect_frame(
        "full repaint: region too large",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullRegionTooLarge, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 1),
        ],
    );
}

/// A `<style>` element was added whose rule Stylo cannot bucket by id, class
/// or tag (`:root`): a whole-document restyle, which can change any node's
/// paint without naming one. (Its rule was `.late { … }`, matching nothing,
/// until #884: that was a whole-document restyle too, and now restyles
/// nothing — [`late_class_rule_matching_nothing_restyles_nothing`].)
///
/// `shape_ifc_build` and `ifc_signature_changes` are 0, not 1 (#509, #826):
/// the appended `<style>` is `display: none` with its CSS text as a child —
/// the #509 shape — and no longer establishes an IFC over that text at all,
/// so it is never queued for a Parley build or counted as a changed
/// signature. Before the fix it was wrongly flowed by its own (dead,
/// unpainted) IFC and paid both.
#[test]
fn full_repaint_restyle() {
    let mut app = static_page();
    let s = interaction(&mut app, |app| {
        let doc = app.doc.clone().unwrap();
        let mut d = doc.borrow_mut();
        let body = d.body();
        let style = d.create_element("style");
        let css = d.create_text(":root { --late: rgb(0, 0, 200); }");
        d.append_child(style, css);
        d.append_child(body, style);
    });
    expect_frame(
        "full repaint: restyle",
        &s,
        &[
            // 3 -> 2 and 428 -> 429 (#884): the text is appended to the
            // `<style>` while it is detached, which used to load the sheet and
            // walk the whole document on the spot, before the element was in
            // it; the insertion then cascaded the element on its own. The
            // sheet now applies when the element is connected, and the one
            // whole-document walk reaches the `<style>` with everything else.
            (StyleResolves, 2),
            (ElementsCascaded, 217),
            (StyleNodesVisited, 429),
            (FullRestyles, 1),
            (FullRestyleStylesheet, 1),
            (FullStyleWalks, 1),
            (TaffyStyleSyncs, 217),
            (ShapePaint, 1),
            (IfcMeasureInvalidations, 2),
            (LayoutResolves, 1),
            (IfcSetupPasses, 1),
            (IfcScopedPasses, 1),
            (IfcScopeContainers, 2),
            (IfcScopeNodes, 4),
            // The `<style>`'s CSS text is hidden (`display: none`), so
            // it keeps a Taffy leaf; since text is born without one, the
            // leaf is made on its first layout (`text_leaf.rs`).
            (TextLeavesMade, 1),
            (TaffyRootComputes, 1),
            (AbsBoxesVisited, 2),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullRestyle, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 136),
            // #536, see `full_repaint_resize` above.
            (ClipMasks, 2),
            (ClipMaskPx, 38656),
        ],
    );
}

/// The previous frame was thrown away with no reason recorded.
#[test]
fn full_repaint_invalidated() {
    let mut app = static_page();
    app.has_previous_frame = false;
    app.request_repaint();
    let s = paint(&mut app);
    expect_frame(
        "full repaint: invalidated",
        &s,
        &[
            (ShapePaint, 1),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullInvalidated, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 136),
            // #536, see `full_repaint_resize` above.
            (ClipMasks, 2),
            (ClipMaskPx, 38656),
        ],
    );
}

/// A repaint was requested and named no damage: nothing is painted at all.
#[test]
fn an_empty_damage_repaints_nothing() {
    let mut app = static_page();
    app.request_repaint();
    let s = paint(&mut app);
    expect_frame("repaint none", &s, &[(RepaintNone, 1)]);
}

/// `build_scene` (embed, Android, DevTools) always re-encodes the whole scene.
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
#[test]
fn full_repaint_gpu() {
    let mut app = static_page();
    app.request_repaint();
    let _ = app.build_scene(1.0, SIZE);
    let s = app.end_perf_frame().unwrap();
    expect_frame(
        "full repaint: gpu",
        &s,
        &[
            (ShapePaint, 1),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullGpu, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            // The glyph-mask atlas (#2286) is the thread's, shared with the
            // software painter that painted this page's first frame in
            // `static_page`: every glyph is a hit, and each of the 25 masks is
            // made into its GPU image, once.
            (GlyphAtlasHits, 136),
            (GlyphAtlasUploads, 25),
            (VelloClipTiles, 186),
        ],
    );
}

/// The second `build_scene` of the same page (#2286): every glyph drawn from
/// the glyph-mask atlas the first frame filled, nothing rasterised or handed
/// to the GPU again.
#[cfg(any(feature = "gpu-renderer", feature = "embed"))]
#[test]
fn full_repaint_gpu_warm_atlas() {
    let mut app = static_page();
    app.request_repaint();
    let _ = app.build_scene(1.0, SIZE);
    let _ = app.end_perf_frame().unwrap();
    app.request_repaint();
    let _ = app.build_scene(1.0, SIZE);
    let s = app.end_perf_frame().unwrap();
    expect_frame(
        "full repaint: gpu, warm atlas",
        &s,
        &[
            (ShapePaint, 1),
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullGpu, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 27),
            (StackingOrderBuilds, 1),
            // The same 136 glyphs, and no upload: the GPU images are kept.
            (GlyphAtlasHits, 136),
            (VelloClipTiles, 186),
        ],
    );
}

// ── Counters with no exact scenario (#879, item 3) ─────────────────────────

/// `rerender_events_queued` is folded into the frame by `end_perf_frame` from
/// a process-wide atomic, which the runtime's dispatcher bumps
/// (`rinch_runtime::wake::native_event_queue_tests::send_native_event_counts_one_rerender_per_drain` pins the
/// bump). This pins the fold: three events queued between two frames reach the
/// frame, exactly. The atomic is process-wide, so every test that writes it —
/// this one and the `rinch_runtime` queue tests that send a `ReRender` — holds
/// `RERENDER_EVENTS_TEST_LOCK`.
///
/// `time_present_ns` has no such check. It is added only by the desktop and
/// Android runtimes' present, after a real window's `present_pixels` or GPU
/// submit, and no test here has a window.
#[test]
fn queued_rerender_events_are_folded_into_the_frame() {
    let mut app = static_page();
    let _lock = RERENDER_EVENTS_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let _ = app.end_perf_frame();
    RERENDER_EVENTS_QUEUED.fetch_add(3, std::sync::atomic::Ordering::Relaxed);
    let s = app.end_perf_frame().unwrap();
    assert_eq!(s.get(RerenderEventsQueued), 3, "{s:?}");
}

//! An app, a focused input, a paused animation and idle viewports asking for nothing.

use super::helpers::{IDLE_TURNS, click, key, static_page};
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_dom::perf::{Counter::*, FrameStats};

/// An app with nothing happening asks for no frame and does no work, however
/// many times the loop turns. Positive control: a hover on the same app does
/// repaint, so the zero is the loop's, not a dead app's.
#[test]
fn an_idle_app_redraws_nothing() {
    let mut app = static_page();
    let (redraws, total) = idle_turns(&mut app, IDLE_TURNS);
    assert_eq!(redraws, 0, "no idle turn may ask for a frame");
    expect_frame("idle", &total, &[]);

    let hover = interaction(&mut app, |app| {
        app.handle_event(PlatformEvent::MouseMove { x: 20.0, y: 30.0 }, SIZE, 1.0);
    });
    assert_eq!(hover.get(RepaintPartial), 1, "positive control: {hover:?}");
    expect_frame(
        "hover a row",
        &hover,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (StyleInvalidations, 1),
            (TaffyStyleSyncs, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 22400),
            (SurfacePx, 480000),
            (PaintNodesVisited, 5),
            (StackingOrderBuilds, 2),
            (GlyphAtlasHits, 15),
            (ClipMasks, 1),
            (ClipMaskPx, 25600),
            (HitTests, 1),
            (HitTestNodesVisited, 3),
            // 14 → 15 (#509, #826): `static_page`'s `<style>` element is
            // `display: none` by the UA sheet and carries its CSS source as
            // a text child — the exact #509 shape. Before the fix that text
            // was wrongly flowed by the `<style>` element's own (dead) IFC,
            // so `flow_extent`'s `child.is_text() && child.ifc_root.is_some()`
            // skip excused it from a `hit_extents_computed` bump of its own;
            // fixed, it carries no `ifc_root` and is walked as an ordinary
            // (0x0, harmless) child once.
            (HitExtentsComputed, 15),
        ],
    );
}

/// A focused `<input>` costs nothing while idle either. Its caret does **not**
/// blink — only the rich-text editor's does (`caret_blink_tick` is the
/// runtime's one timed wake) — so there is no per-blink cost to pin. The
/// positive control is the focus itself: typing a character into the field
/// repaints it.
#[test]
fn a_focused_input_idles_for_free() {
    let mut app = static_page();
    let focus = interaction(&mut app, |app| click(app, 310.0, 310.0));
    assert!(
        matches!(app.focus_target, FocusTarget::Input(_)),
        "precondition: the input holds the keyboard"
    );
    assert!(focus.get(PaintFrames) == 1, "{focus:?}");
    settle(&mut app);

    let (redraws, total) = idle_turns(&mut app, IDLE_TURNS);
    assert_eq!(redraws, 0);
    expect_frame("idle, input focused", &total, &[]);

    // #536 moved these two: `.field`'s UA `input { border: 2px inset; }`
    // alongside its `overflow: clip !important` means the clip is now the
    // padding box, 2px inset from the border box on every side. That is a
    // tighter clip than before, so `clip_cuts_nothing`'s elision (card K43 —
    // a clip that provably removes nothing is never pushed) stops applying:
    // the field's own content used to fit inside the old (border-box) clip
    // with enough slack to elide the push outright, and no longer fits inside
    // the new (smaller) one. One extra `push_clip` — the field's own, where
    // before only something else in this frame's damage pushed one — and the
    // extra pixels are that bracket's own area.
    // #1721 added `shape_input_scroll` 1: a single-line field's displayed
    // line is shaped once per change of its text or caret, to keep the caret
    // in view; the paint and the IME poll at the unchanged state reuse it, so
    // the idle turns above stay at 0.
    let typed = interaction(&mut app, |app| key(app, KeyCode::KeyX, Some("x")));
    expect_frame(
        "type one character into an input",
        &typed,
        &[
            (ShapePaint, 1),
            (ShapeInputScroll, 1),
            (LayoutResolves, 1),
            (LayoutSkippedPaintOnly, 1),
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 6656),
            (SurfacePx, 480000),
            (PaintNodesVisited, 2),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 3),
            (GlyphAtlasMisses, 3),
            (ClipMasks, 2),
            (ClipMaskPx, 12432),
        ],
    );
}

/// The window losing and regaining the keyboard while an `<input>` holds it
/// (#2763) repaints nothing: the field keeps its claim, its caret and its
/// text, so neither frame changes a pixel. Each direction is delivered as the
/// desktop shell delivers it on Wayland: `WindowFocus`, then the IME events
/// winit's text input sends at the keyboard's leave (`Disabled`) and enter
/// (`Enabled`, then an empty `Preedit` clearing a composition that was never
/// there).
///
/// **Both frames were the field's whole box, `repainted_px` 6656 with
/// `shape_paint` 1 and its 5 glyphs, before #2763.** The empty composition
/// and the `Disabled` each named the field's node as damage whether or not
/// `data-preedit` changed. A hidden window shown again presents its first
/// frame before the compositor's keyboard enter (#2731), so every show after
/// a hide paid that repaint a second time.
///
/// Positive control: a real composition still repaints the field, and so
/// does clearing it.
#[test]
fn a_window_focus_round_trip_repaints_nothing_in_a_focused_input() {
    let mut app = static_page();
    interaction(&mut app, |app| click(app, 310.0, 310.0));
    assert!(
        matches!(app.focus_target, FocusTarget::Input(_)),
        "precondition: the input holds the keyboard"
    );
    settle(&mut app);
    // Whether the event asked for a redraw.
    let ime = |app: &mut RinchApp, event: ImeEvent| {
        app.handle_event(PlatformEvent::Ime(event), SIZE, 1.0)
            .contains(&AppAction::RequestRedraw)
    };
    let empty_preedit = || ImeEvent::Preedit {
        text: String::new(),
        cursor: None,
    };

    let lost = interaction(&mut app, |app| {
        app.handle_event(PlatformEvent::WindowFocus(false), SIZE, 1.0);
        assert!(!ime(app, ImeEvent::Disabled), "no composition to end");
    });
    expect_frame(
        "input: the window loses the keyboard",
        &lost,
        &[(RepaintNone, 1)],
    );

    let gained = interaction(&mut app, |app| {
        app.handle_event(PlatformEvent::WindowFocus(true), SIZE, 1.0);
        assert!(!ime(app, ImeEvent::Enabled));
        assert!(!ime(app, empty_preedit()), "no composition to clear");
    });
    expect_frame(
        "input: the window regains the keyboard",
        &gained,
        &[(RepaintNone, 1)],
    );

    let composed = interaction(&mut app, |app| {
        let k = ImeEvent::Preedit {
            text: "k".into(),
            cursor: Some((1, 1)),
        };
        assert!(
            ime(app, k),
            "positive control: a composition asks for its frame"
        );
    });
    assert_eq!(
        composed.get(RepaintPartial),
        1,
        "positive control: {composed:?}"
    );
    let cleared = interaction(&mut app, |app| {
        assert!(
            ime(app, empty_preedit()),
            "positive control: clearing it too"
        );
    });
    assert_eq!(
        cleared.get(RepaintPartial),
        1,
        "positive control: {cleared:?}"
    );
}

/// A paused `@keyframes` animation asks for no frame (#763).
#[test]
fn a_paused_animation_idles_for_free() {
    let mut app = mount_settled(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(
            "@keyframes k { from { transform: translateX(0px); } to { transform: translateX(50px); } }
             .spin { width: 20px; height: 20px; background: rgb(0, 0, 200);
                     animation: k 1s linear infinite; animation-play-state: paused; }",
        );
        style.append_child(&css);
        root.append_child(&style);
        let b = scope.create_element("div");
        b.set_attribute("class", "spin");
        root.append_child(&b);
        root
    });
    assert_eq!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .animations
            .active_animations
            .len(),
        1,
        "positive control: the animation is registered (and paused)"
    );
    let (redraws, total) = idle_turns(&mut app, IDLE_TURNS);
    assert_eq!(redraws, 0);
    expect_frame("idle, paused animation", &total, &[]);
}

// ── Viewports with a frame, idle (#349) ────────────────────────────────────

/// Three `GameViewport`s, each with a frame on screen, and nothing happening:
/// every turn hands paint the same frame and hole sets (`paint_software`
/// installs them on every redraw), and comparing them with the last paint's
/// marks nothing, schedules nothing and repaints nothing. This is the only
/// scenario with a viewport in it, so it is what pins #349's comparison as
/// free on an ordinary frame. Positive control: one fresh frame repaints
/// exactly its own 200x100 box.
#[cfg(feature = "windowing")]
#[test]
fn idle_viewports_repaint_nothing() {
    use crate::render_surface::{
        collect_viewport_frames_by_name, create_render_surface_with_name, unregister_render_surface,
    };
    const NAMES: [&str; 3] = ["perf-349-a", "perf-349-b", "perf-349-c"];
    fn frame(app: &mut RinchApp) -> FrameStats {
        app.install_viewport_frames(collect_viewport_frames_by_name(
            &crate::render_surface::registered_surface_ids(),
        ));
        let stats = paint(app);
        RinchApp::clear_viewport_frames();
        stats
    }

    let mut app = mount_settled(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        for name in NAMES {
            let card = scope.create_element("div");
            card.set_attribute(
                "style",
                "width: 200px; height: 100px; overflow: hidden; \
                 background-color: rgb(255, 200, 0);",
            );
            let viewport = scope.create_element("div");
            viewport.set_attribute("style", "width: 100%; height: 100%;");
            viewport.set_attribute("data-viewport", name);
            card.append_child(&viewport);
            root.append_child(&card);
        }
        root
    });
    let surfaces: Vec<_> = NAMES
        .iter()
        .map(|n| create_render_surface_with_name(n))
        .collect();
    let solid = |rgb: [u8; 3]| [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 20);
    for s in &surfaces {
        s.writer().submit_frame(&solid([255, 0, 255]), 40, 20);
    }
    frame(&mut app);
    app.reset_perf();

    let mut total = FrameStats::default();
    for turn in 0..IDLE_TURNS {
        assert!(!about_to_wait(&mut app), "turn {turn} asks for no frame");
        let frames =
            collect_viewport_frames_by_name(&crate::render_surface::registered_surface_ids());
        assert_eq!(frames.frames.len(), 3, "positive control: three frames");
        assert_eq!(frames.holes.len(), 3, "and three holes");
        app.install_viewport_frames(frames);
        assert!(
            !app.scene_dirty,
            "turn {turn}: installing an unchanged set schedules no paint"
        );
        assert!(
            app.doc
                .as_ref()
                .unwrap()
                .borrow()
                .tree
                .damage
                .paint_dirty_nodes
                .is_empty(),
            "turn {turn}: and marks no node"
        );
        total.accumulate(&paint(&mut app));
        RinchApp::clear_viewport_frames();
    }
    expect_frame(
        "three viewports with frames, idle redraws",
        &total,
        &[(PaintCachedFrames, IDLE_TURNS as u64)],
    );

    surfaces[1]
        .writer()
        .submit_frame(&solid([0, 0, 255]), 40, 20);
    let fresh = frame(&mut app);
    assert_eq!(fresh.get(RepaintedPx), 200 * 100, "positive control");
    expect_frame(
        "one viewport's fresh frame",
        &fresh,
        &[
            (PaintFrames, 1),
            (RepaintPartial, 1),
            (DamageRects, 1),
            (RepaintedPx, 20000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 4),
            (StackingOrderBuilds, 1),
            (ClipMasks, 1),
            (ClipMaskPx, 21008),
            (OpaqueImageCopies, 1),
            // The game viewport clearing its box before its frame (#1866), as
            // the plain rect fill: square, unrotated, unclipped where it lands.
            (RectErases, 1),
        ],
    );

    for s in surfaces {
        unregister_render_surface(s.id());
    }
}

// ── A not-ready viewport receiving frames (#1400) ──────────────────────────

/// A `GameViewport` whose node says it is not ready (`data-viewport-ready=
/// "false"`, a loading or paused screen) while its renderer keeps submitting:
/// the node shows its own placeholder, not the frame (#348), so a new frame
/// changes nothing on screen and is no damage. It used to repaint the
/// viewport's box every frame, drawing the same placeholder (20000 px here).
/// Positive control: the same frame once the node is ready repaints its box.
#[cfg(feature = "windowing")]
#[test]
fn a_not_ready_viewports_fresh_frames_repaint_nothing() {
    use crate::render_surface::{
        collect_viewport_frames_by_name, create_render_surface_with_name, unregister_render_surface,
    };
    fn frame(app: &mut RinchApp) -> FrameStats {
        app.install_viewport_frames(collect_viewport_frames_by_name(
            &crate::render_surface::registered_surface_ids(),
        ));
        let stats = paint(app);
        RinchApp::clear_viewport_frames();
        stats
    }

    let viewport: Rc<std::cell::RefCell<Option<NodeHandle>>> = Default::default();
    let captured = viewport.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let card = scope.create_element("div");
        card.set_attribute(
            "style",
            "width: 200px; height: 100px; overflow: hidden; \
             background-color: rgb(255, 200, 0);",
        );
        let vp = scope.create_element("div");
        vp.set_attribute(
            "style",
            "width: 100%; height: 100%; background-color: rgb(0, 128, 0);",
        );
        vp.set_attribute("data-viewport", "perf-1400");
        vp.set_attribute("data-viewport-ready", "false");
        card.append_child(&vp);
        root.append_child(&card);
        *captured.borrow_mut() = Some(vp);
        root
    });
    let game = create_render_surface_with_name("perf-1400");
    let solid = |rgb: [u8; 3]| [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 20);
    game.writer().submit_frame(&solid([255, 0, 255]), 40, 20);
    frame(&mut app);
    app.reset_perf();

    let mut total = FrameStats::default();
    for turn in 0..IDLE_TURNS {
        game.writer().submit_frame(&solid([0, 0, 255]), 40, 20);
        let frames =
            collect_viewport_frames_by_name(&crate::render_surface::registered_surface_ids());
        assert!(
            frames.fresh.contains("perf-1400"),
            "positive control: turn {turn}'s frame is fresh"
        );
        app.install_viewport_frames(frames);
        assert!(
            !app.scene_dirty,
            "turn {turn}: a frame not shown is no paint"
        );
        total.accumulate(&paint(&mut app));
        RinchApp::clear_viewport_frames();
    }
    expect_frame(
        "a not-ready viewport's fresh frames",
        &total,
        &[(PaintCachedFrames, IDLE_TURNS as u64)],
    );

    viewport
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("data-viewport-ready", "true");
    let ready = frame(&mut app);
    assert_eq!(
        ready.get(RepaintedPx),
        200 * 100,
        "positive control: {ready:?}"
    );

    unregister_render_surface(game.id());
}

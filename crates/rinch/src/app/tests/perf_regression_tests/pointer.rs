//! Drag moves, a relayout under a still pointer, and hovering a shadowed card.

use super::helpers::IDLE_TURNS;
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_core::Signal;
use rinch_dom::perf::Counter::*;

// ── Drag ───────────────────────────────────────────────────────────────────

/// A panel dragged by `Drag::absolute` over ten moves queued before one frame:
/// one layout for the ten, and a repaint of the panel's old and new rects.
#[test]
fn ten_queued_drag_moves_lay_out_once() {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let panel = scope.create_element("div");
        panel.set_attribute(
            "style",
            "position: absolute; left: 0px; top: 0px; width: 50px; height: 50px; \
             background: rgb(0, 0, 200)",
        );
        root.append_child(&panel);
        *out2.borrow_mut() = Some(panel.clone());
        root
    });
    let panel = out.borrow().clone().unwrap();
    let x = Signal::new(0.0f32);
    let _e = rinch_core::reactive::Effect::new(move || {
        panel.set_style("left", &format!("{}px", x.get()));
    });
    settle(&mut app);
    rinch_core::Drag::absolute()
        .on_move(move |px, _| x.set(px))
        .start();
    let s = interaction(&mut app, |app| {
        for i in 0..10 {
            app.handle_event(
                PlatformEvent::MouseMove {
                    x: 100.0 + i as f32 * 10.0,
                    y: 25.0,
                },
                SIZE,
                1.0,
            );
        }
    });
    rinch_core::Drag::cancel();
    assert_eq!(
        x.get(),
        190.0,
        "positive control: every move reached on_move"
    );
    expect_frame(
        "drag, 10 queued moves",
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
            (DamageRects, 2),
            (RepaintedPx, 6048),
            (SurfacePx, 480000),
            // Each of the two rects (the panel's old place and its new one)
            // is painted in a pass of its own (#3312): the root is visited
            // and its stacking order built once a pass, and each pass's
            // damage clip is a mask of its own rect alone.
            (PaintNodesVisited, 5),
            (StackingOrderBuilds, 2),
            (ClipMasks, 2),
            (ClipMaskPx, 6608),
            (PaintSurfaceAllocs, 1),
            (EffectRuns, 10),
            (SignalNotifies, 10),
        ],
    );
}

// ── A relayout under a still pointer (#2766) ──────────────────────────────

/// Ten `:hover` rows and, off to the side, an absolutely positioned gauge.
fn rows_and_gauge() -> (RinchApp, NodeHandle) {
    let out: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let out2 = out.clone();
    let app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(
            "body { font-family: sans-serif; font-size: 14px; line-height: 20px; }
             .row { height: 20px; }
             .row:hover { background-color: rgb(200, 0, 0); }
             .gauge { position: absolute; left: 600px; top: 560px; width: 100px;
                      height: 10px; background: rgb(0, 0, 200); }",
        );
        style.append_child(&css);
        root.append_child(&style);
        for i in 0..10 {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let t = scope.create_text(&format!("row {i}"));
            row.append_child(&t);
            root.append_child(&row);
        }
        let gauge = scope.create_element("div");
        gauge.set_attribute("class", "gauge");
        root.append_child(&gauge);
        *out2.borrow_mut() = Some(gauge.clone());
        root
    });
    let gauge = out.borrow().clone().unwrap();
    (app, gauge)
}

/// A layout that moves nothing under a resting mouse costs **one hit test**
/// and nothing else (#2766): after a frame whose layout moved boxes, hover is
/// hit-tested again at the pointer's last position, finds the row it already
/// has, and fires no event, asks for no cursor, restyles and repaints
/// nothing. The frame is exactly the frame the same relayout makes with no
/// pointer in the window, plus that hit test (`hit_tests` 1, its 3 nodes and
/// 14 extents: the layout dropped the hit cache, so it is cold; and the root's
/// stacking order it builds), and the
/// turns after it ask for no frame and hit-test nothing: the geometry did not
/// move again.
#[test]
fn a_relayout_under_a_still_pointer_costs_one_hit_test() {
    let relayout = |pointer: bool| {
        let (mut app, gauge) = rows_and_gauge();
        // The same turns either way, the move alone differing.
        interaction(&mut app, |app| {
            if pointer {
                app.handle_event(PlatformEvent::MouseMove { x: 20.0, y: 30.0 }, SIZE, 1.0);
            }
        });
        settle(&mut app);
        let s = interaction(&mut app, |_| gauge.set_style("width", "111px"));
        (app, s)
    };
    let (_, bare) = relayout(false);
    let (mut app, s) = relayout(true);
    assert_eq!(s.get(RepaintPartial), 1, "positive control: {s:?}");
    expect_frame(
        "relayout under a still pointer",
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
            (StackingOrderBuilds, 2),
            (ClipMasks, 1),
            (ClipMaskPx, 2706),
            (HitTests, 1),
            (HitTestNodesVisited, 3),
            (HitExtentsComputed, 14),
        ],
    );
    // The hit test's own work is the only difference: its nodes and
    // extents, and the stacking order it builds for the root.
    for (c, v) in s.iter() {
        // The surface a partial repaint draws in is allocated once, by the
        // app's first partial repaint: the hover's own frame, in the run
        // with the pointer.
        if c.name().starts_with("time_") || matches!(c, RerenderEventsQueued | PaintSurfaceAllocs) {
            continue;
        }
        let hit_test = match c {
            HitTests => 1,
            HitTestNodesVisited => 3,
            HitExtentsComputed => 14,
            StackingOrderBuilds => 1,
            _ => 0,
        };
        assert_eq!(
            v,
            bare.get(c) + hit_test,
            "{}: the pointer cost more than its hit test",
            c.name()
        );
    }
    let (redraws, total) = idle_turns(&mut app, IDLE_TURNS);
    assert_eq!(redraws, 0, "no turn after it may ask for a frame");
    expect_frame("idle after a relayout under a still pointer", &total, &[]);
}

// ── Outer box-shadows (#976) ───────────────────────────────────────────────

const CARD_CSS: &str = "
    body { margin: 0; }
    .card { position: absolute; width: 120px; height: 60px; border-radius: 8px;
            background-color: rgb(255, 255, 255); }
    .lifted { box-shadow: 0 1px 3px rgba(0, 0, 0, 0.1), 0 1px 2px rgba(0, 0, 0, 0.2); }
    .glow { box-shadow: 0 0 8px rgba(0, 0, 0, 0.3); }
    .card:hover { background-color: rgb(240, 240, 255); }
";

/// Six cards: three with Mantine's two-shadow `sm` list, offset 1px down —
/// further than its first blur layers are expanded, so the border box does
/// not fit inside them — and three with a centred glow, whose layers all
/// contain the box.
fn card_page() -> RinchApp {
    mount_settled(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(CARD_CSS);
        style.append_child(&css);
        root.append_child(&style);
        for i in 0..6 {
            let card = scope.create_element("div");
            let kind = if i < 3 { "lifted" } else { "glow" };
            card.set_attribute("class", &format!("card {kind}"));
            card.set_attribute(
                "style",
                &format!(
                    "left: {}px; top: {}px;",
                    40 + (i % 3) * 200,
                    60 + (i / 3) * 200
                ),
            );
            root.append_child(&card);
        }
        root
    })
}

/// Hovering a card repaints it with its shadow. A card whose shadow list does
/// not fit around its border box pays **one** clip mask for the whole list,
/// beside the damage clip, to keep the shadow outside the box (#976) — not
/// one per shadow. A card whose shadow fits pays only the damage clip.
/// Positive control: each hover is a partial repaint.
#[test]
fn hovering_an_outer_shadowed_card_costs_one_shadow_clip() {
    let mut app = card_page();
    let lifted = interaction(&mut app, |app| {
        app.handle_event(PlatformEvent::MouseMove { x: 100.0, y: 90.0 }, SIZE, 1.0);
    });
    assert_eq!(
        lifted.get(RepaintPartial),
        1,
        "positive control: {lifted:?}"
    );
    expect_frame(
        "hover a card with an offset shadow list",
        &lifted,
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
            (RepaintedPx, 9916),
            (SurfacePx, 480000),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 2),
            // The damage clip, and one clip around both shadows of the list:
            // the second is #976's, which keeps the shadow outside the box.
            (ClipMasks, 2),
            (ClipMaskPx, 20268),
            (PaintSurfaceAllocs, 1),
            (HitTests, 1),
            (HitTestNodesVisited, 2),
            (HitExtentsComputed, 6),
        ],
    );

    let mut app = card_page();
    let glow = interaction(&mut app, |app| {
        app.handle_event(PlatformEvent::MouseMove { x: 100.0, y: 290.0 }, SIZE, 1.0);
    });
    assert_eq!(glow.get(RepaintPartial), 1, "positive control: {glow:?}");
    expect_frame(
        "hover a card with a centred shadow",
        &glow,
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
            (RepaintedPx, 12096),
            (SurfacePx, 480000),
            (PaintNodesVisited, 3),
            (StackingOrderBuilds, 2),
            // The damage clip only: a shadow around the box needs no clip.
            (ClipMasks, 1),
            (ClipMaskPx, 13024),
            (HitTests, 1),
            (HitTestNodesVisited, 2),
            (HitExtentsComputed, 3),
        ],
    );
}

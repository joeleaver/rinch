//! A running `Loader`'s bounded frame, and a closed `Drawer` costing nothing.

use super::helpers::{IDLE_TURNS, ROW_CSS};
use crate::app::tests::perf_expect::*;
use crate::app::*;
use rinch_components::{Drawer, Loader};
use rinch_core::Component;
use rinch_dom::perf::{Counter::*, FrameStats};

/// A `Loader` with the shipped component stylesheet installed, and nothing
/// else — bare, or inside a closed `Drawer`.
fn mount_loader(in_closed_drawer: bool) -> RinchApp {
    let mut app = new_app(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = rinch_components::generate_component_css();
        let text = scope.create_text(&css);
        style.append_child(&text);
        root.append_child(&style);
        let loader = Loader::default().render(scope, &[]);
        if in_closed_drawer {
            let drawer = Drawer {
                opened_fn: Some(std::rc::Rc::new(|| false)),
                position: "left".to_string(),
                ..Default::default()
            }
            .render(scope, &[loader]);
            root.append_child(&drawer);
        } else {
            root.append_child(&loader);
        }
        root
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    settle(&mut app);
    app
}

/// Idle turns with time passing, so a running animation has something to
/// advance. Returns each turn's frame.
fn ticking_turns(app: &mut RinchApp, n: usize) -> Vec<(bool, FrameStats)> {
    (0..n)
        .map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(3));
            let asked = about_to_wait(app);
            let s = if asked {
                paint(app)
            } else {
                app.end_perf_frame().unwrap()
            };
            (asked, s)
        })
        .collect()
}

/// A running `Loader` redraws every frame — it is moving — and each frame's
/// work is bounded and identical: the same counters, turn after turn. The
/// oval is a `transform` animation, so it must stay on the paint-only path (no
/// cascade, no Taffy compute, no shaping) and repaint only its own box.
///
/// One counter is measured in a range instead of exactly, and only this
/// one: the repainted area is the **rotated** oval's bounding box, which
/// depends on the angle the clock landed on. The `md` oval is 32px square;
/// rotated, its box is 32 × (|cos θ| + |sin θ|) wide, from 32px at 0° to
/// 45.3px at 45°, and the damage is that box grown by the dirty margin. The
/// floor is derived, not sampled: the damage always contains the oval's own
/// 32px box, so it cannot be under 32². Sampled floors were flaky: measured
/// values reach down to 37², and the review's 38² failed about one run in
/// eight. The ceiling is the 45° box (45.3px) plus 8px of margin, 54², so a
/// frame that repaints more than the oval's neighbourhood still fails. The
/// clip-mask area, a second range until #3660, is now exactly 0: the damage
/// clip is one whole-pixel rect, a full mask that holds no bytes, at every
/// angle. Everything else is exact.
#[test]
fn a_running_loader_costs_the_same_bounded_frame_every_turn() {
    let mut app = mount_loader(false);
    let turns = ticking_turns(&mut app, 5);
    assert!(
        turns.iter().all(|(asked, _)| *asked),
        "positive control: a spinning loader asks for every frame"
    );
    for (i, (_, s)) in turns.iter().enumerate().skip(1) {
        let repainted = s.get(RepaintedPx);
        assert!(
            (32 * 32..=54 * 54).contains(&repainted),
            "turn {i}: repainted_px = {repainted} is outside the rotated oval's range 1024..=2916"
        );
        let angle_free = {
            let p = rinch_dom::perf::PerfCounters::default();
            p.add(RepaintedPx, s.get(RepaintedPx));
            s.since(&p.frame())
        };
        // No turn needs a mask buffer (#3660), so the one the pool kept from
        // the mount's frames is trimmed once its eight-frame window has
        // passed without a use, on turn 4, and nothing is allocated again.
        let trims = u64::from(i == 4);
        expect_frame(
            &format!("running Loader, turn {i}"),
            &angle_free,
            &[
                (PaintFrames, 1),
                (RepaintPartial, 1),
                (DamageRects, 1),
                (SurfacePx, 480000),
                (PaintNodesVisited, 4),
                (StackingOrderBuilds, 1),
                (ClipMasks, 1),
                (ClipMaskPx, 0),
                (PaintSurfaceTrims, trims),
            ],
        );
    }
}

/// A `Loader` inside a **closed** `Drawer` lets the app sleep: no turn asks for
/// a frame, and the turns that ask for none do no work at all.
///
/// A closed drawer is `visibility: hidden` (#751), which is *rendered*, so an
/// animation under it runs unless something pauses it — a browser agrees. Until
/// #912 nothing did, and this scenario was pinned as a finding: every turn asked
/// for a redraw that painted nothing (`repaint_none` 1), forever. The drawer's
/// closed rule now declares `animation-play-state: paused` over its subtree, and
/// a paused animation asks for no frame (#763). The stylesheet here is the
/// shipped component CSS and nothing else.
#[test]
fn a_loader_in_a_closed_drawer_idles() {
    let mut app = mount_loader(true);
    {
        let d = app.doc.as_ref().unwrap().borrow();
        let all: Vec<_> = d
            .tree
            .animations
            .active_animations
            .values()
            .flatten()
            .collect();
        assert_eq!(
            all.len(),
            1,
            "positive control: the oval's animation is registered, so the zero \
             below is a pause and not an animation that never started"
        );
        assert_eq!(
            all[0].play_state,
            rinch_dom::animation::AnimationPlayState::Paused,
            "and it is paused by the drawer's own closed rule"
        );
    }
    let turns = ticking_turns(&mut app, IDLE_TURNS);
    assert!(
        turns.iter().all(|(asked, _)| !*asked),
        "no turn asks for a frame"
    );
    let mut total = FrameStats::default();
    for (_, s) in &turns {
        total.accumulate(s);
    }
    expect_frame("Loader in a closed Drawer, idle", &total, &[]);
}

// ── A closed Drawer full of content (#2137) ───────────────────────────────

/// Ten page rows under a closed left `Drawer` whose content is 100 rows of
/// text, each with a translucent badge and a `z-index`ed one, under the
/// shipped component stylesheet.
fn closed_drawer_page() -> RinchApp {
    mount_settled(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = format!(
            "{}{ROW_CSS} .item {{ position: relative; height: 20px; }} \
             .badge {{ position: absolute; right: 4px; top: 6px; width: 8px; height: 8px; \
                       opacity: 0.5; background: rgb(200, 0, 0); }} \
             .pin {{ position: absolute; right: 16px; top: 6px; width: 8px; height: 8px; \
                     z-index: 1; background: rgb(0, 0, 200); }}",
            rinch_components::generate_component_css()
        );
        let text = scope.create_text(&css);
        style.append_child(&text);
        root.append_child(&style);
        for i in 0..10 {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let t = scope.create_text(&format!("row {i}"));
            row.append_child(&t);
            root.append_child(&row);
        }
        let content = scope.create_element("div");
        for i in 0..100 {
            let item = scope.create_element("div");
            item.set_attribute("class", "item");
            let t = scope.create_text(&format!("drawer item {i}"));
            item.append_child(&t);
            for class in ["badge", "pin"] {
                let b = scope.create_element("div");
                b.set_attribute("class", class);
                item.append_child(&b);
            }
            content.append_child(&item);
        }
        let drawer = Drawer {
            opened_fn: Some(std::rc::Rc::new(|| false)),
            position: "left".to_string(),
            ..Default::default()
        }
        .render(scope, &[content]);
        root.append_child(&drawer);
        root
    })
}

/// A full repaint of a page under a closed `Drawer` of 100 rows paints the
/// page alone: the drawer is `visibility: hidden` with nothing visible in it,
/// so paint never enters it and the stacking collector hoists nothing out of
/// it (#2137). Before, the walk entered the drawer's root, its panel and the
/// rows the window showed, ran their text through the visibility mask, and
/// pushed an empty group layer for every on-screen translucent badge:
/// `paint_nodes_visited` 160 → 22, `stacking_order_builds` 5 → 1,
/// `paint_layers` 29 → 0. Positive control: the drawer is mounted, and closed.
#[test]
fn a_closed_drawer_full_of_content_costs_a_full_repaint_nothing() {
    let mut app = closed_drawer_page();
    {
        let d = app.doc.as_ref().unwrap().borrow();
        let tree = &d.tree;
        let closed = tree
            .nodes
            .iter()
            .filter(|(_, n)| {
                n.attributes()
                    .get("class")
                    .is_some_and(|c| c.split_whitespace().any(|c| c == "rinch-drawer__root"))
            })
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        assert_eq!(closed.len(), 1, "positive control: the drawer is mounted");
        let root = tree.get(closed[0]).unwrap();
        assert!(
            rinch_dom::visibility::hides_own(tree, root)
                && !rinch_dom::visibility::shows_below(tree, closed[0]),
            "positive control: the drawer is closed, and shows nothing"
        );
    }
    app.mark_scene_dirty();
    let s = paint(&mut app);
    expect_frame(
        "full repaint under a closed Drawer",
        &s,
        &[
            (PaintFrames, 1),
            (RepaintFull, 1),
            (RepaintFullUnattributed, 1),
            (RepaintedPx, 480000),
            (SurfacePx, 480000),
            (PaintNodesVisited, 12),
            (StackingOrderBuilds, 1),
            (GlyphAtlasHits, 50),
        ],
    );
}

/// A hover on a page row under a closed `Drawer` repaints the row, and the
/// partial frame enters nothing of the drawer the damage crosses (#2137).
#[test]
fn a_hover_under_a_closed_drawer_enters_none_of_it() {
    let mut app = closed_drawer_page();
    let s = interaction(&mut app, |app| {
        app.handle_event(PlatformEvent::MouseMove { x: 40.0, y: 50.0 }, SIZE, 1.0);
    });
    assert_eq!(s.get(RepaintPartial), 1, "positive control: {s:?}");
    expect_frame(
        "hover a row under a closed Drawer",
        &s,
        &[
            (StyleResolves, 1),
            (ElementsCascaded, 1),
            (StyleNodesVisited, 1),
            (PseudoElementPasses, 2),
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
            (HitTests, 1),
            (HitTestNodesVisited, 3),
            (HitExtentsComputed, 13),
        ],
    );
}

/// Review of #1143: a striped, animated `Progress` in a closed `Drawer` —
/// the animation #468 made visible must still be paused by the drawer's
/// closed rule (#912), and must still run when the drawer is open.
#[test]
fn review_1143_a_striped_progress_in_a_closed_drawer_idles() {
    for closed in [true, false] {
        let mut app = new_app(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let style = scope.create_element("style");
            let text = scope.create_text(&rinch_components::generate_component_css());
            style.append_child(&text);
            root.append_child(&style);
            let progress = rinch_components::Progress {
                value: Some(60.0),
                striped: true,
                animated: true,
                ..Default::default()
            }
            .render(scope, &[]);
            let drawer = Drawer {
                opened_fn: Some(std::rc::Rc::new(move || !closed)),
                position: "left".to_string(),
                ..Default::default()
            }
            .render(scope, &[progress]);
            root.append_child(&drawer);
            root
        });
        app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
        settle(&mut app);
        {
            let d = app.doc.as_ref().unwrap().borrow();
            let all: Vec<_> = d
                .tree
                .animations
                .active_animations
                .values()
                .flatten()
                .collect();
            assert!(!all.is_empty(), "positive control: registered");
            let paused = all
                .iter()
                .all(|a| a.play_state == rinch_dom::animation::AnimationPlayState::Paused);
            assert_eq!(paused, closed, "closed={closed}: paused iff closed");
        }
        let turns = ticking_turns(&mut app, IDLE_TURNS);
        let asked = turns.iter().filter(|(a, _)| *a).count();
        if closed {
            assert_eq!(asked, 0, "a closed drawer asks for no frame");
        } else {
            assert!(asked > 0, "an open drawer's stripes run");
        }
    }
}

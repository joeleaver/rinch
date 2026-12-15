//! MCP `scroll()` drives the real wheel path (#401).
//!
//! Like every `debug_*` test module, this one is declared under exactly the
//! `cfg` the debug commands are (`#[cfg(feature = "debug")]`), so it never
//! compiles to nothing while the code it pins is built.

use super::*;
use std::cell::Cell;

/// Physical == logical; every other test in this crate mounts at 800x600.
const VIEWPORT: (u32, u32) = (800, 600);

/// A 200x100 `overflow: auto` scroller at the document origin holding a
/// 900x1100 child, so it overflows on **both** axes and either delta moves
/// it — plus a 20x20 box parked at (600, 500), far enough away that a dirty
/// region computed from it alone cannot reach the scroller.
///
/// Returns `(scroller, bystander)`.
fn app_with_scroller(ids: Rc<Cell<Option<(u64, u64)>>>) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "position: relative; width: 800px; height: 600px");
        let sc = scope.create_element("div");
        sc.set_attribute(
            "style",
            "position: absolute; left: 0; top: 0; width: 200px; height: 100px; \
             overflow: auto",
        );
        let content = scope.create_element("div");
        content.set_attribute("style", "width: 900px; height: 1100px");
        sc.append_child(&content);
        root.append_child(&sc);

        let bystander = scope.create_element("div");
        bystander.set_attribute(
            "style",
            "position: absolute; left: 600px; top: 500px; width: 20px; height: 20px",
        );
        root.append_child(&bystander);

        ids.set(Some((sc.node_id().0, bystander.node_id().0)));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    app
}

fn mcp_scroll(app: &mut RinchApp, x: f32, y: f32, delta_x: f64, delta_y: f64) {
    mcp_scroll_in(app, x, y, delta_x, delta_y, rinch_debug::ScrollUnit::Pixel);
}

fn mcp_scroll_in(
    app: &mut RinchApp,
    x: f32,
    y: f32,
    delta_x: f64,
    delta_y: f64,
    unit: rinch_debug::ScrollUnit,
) {
    let mut actions = Vec::new();
    app.execute_debug_command(
        DebugCommandKind::Scroll {
            x,
            y,
            delta_x,
            delta_y,
            unit,
        },
        &mut actions,
        1.0,
        VIEWPORT,
    );
}

fn offsets(app: &RinchApp, id: u64) -> (f64, f64) {
    app.doc.as_ref().unwrap().borrow().tree.nodes[id].scroll_offset
}

/// A `line` debug scroll is a mouse wheel's notch (#2303): it starts the
/// wheel glide (#2290) and moves nothing until the frames run, where a
/// `pixel` one lands at once and starts no glide. Offsets are sampled off
/// 0, mid-curve, and the glide must end at the same place a real one-notch
/// `LineDelta` ends (40px per notch, positive `delta_y` = down).
#[test]
fn a_line_mcp_scroll_glides_and_a_pixel_one_does_not() {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let mut app = app_with_scroller(ids.clone());
    let (sc, _) = ids.get().expect("the node ids");
    // Pin the animation clock so the frames below are exact 10 ms steps.
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(1_000_000.0));

    mcp_scroll_in(
        &mut app,
        100.0,
        50.0,
        0.0,
        1.0,
        rinch_debug::ScrollUnit::Line,
    );
    assert!(app.wheel_scroll_animating(), "a line scroll starts a glide");
    assert_eq!(
        offsets(&app, sc),
        (0.0, 0.0),
        "the notch moves nothing itself"
    );
    let mut mid = None;
    for i in 0..40 {
        app.doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .advance_animation_clock_ms(10.0);
        app.handle_event(PlatformEvent::AboutToWait, VIEWPORT, 1.0);
        if i == 5 {
            mid = Some(offsets(&app, sc).1);
        }
    }
    let mid = mid.unwrap();
    assert!(mid > 0.0 && mid < 40.0, "mid-glide offset {mid}");
    assert!(!app.wheel_scroll_animating());
    assert_eq!(offsets(&app, sc), (0.0, 40.0));

    // A pixel scroll of 30px lands at once and glides nothing.
    mcp_scroll_in(
        &mut app,
        100.0,
        50.0,
        0.0,
        30.0,
        rinch_debug::ScrollUnit::Pixel,
    );
    assert!(
        !app.wheel_scroll_animating(),
        "a pixel scroll starts no glide"
    );
    assert_eq!(offsets(&app, sc), (0.0, 70.0));
}

/// The bug itself: `push_dirty` is what fills `paint_dirty_nodes`, which is
/// `compute_dirty_region`'s only input. Without it the software renderer
/// narrows the repaint to whatever else was dirty and leaves most of the
/// scrolled container showing pre-scroll pixels — persistently, because
/// nothing later re-dirties it.
///
/// Asserting on `paint_dirty_nodes` rather than on a rasterised frame is
/// deliberate: the missing entry is the defect, and a screenshot is a lossy
/// view of it. (Since #886 an empty damage repaints nothing, so without the
/// entry the scrolled container keeps its pre-scroll pixels even when
/// nothing else is dirty.)
#[test]
fn an_mcp_scroll_pushes_the_container_paint_dirty() {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let mut app = app_with_scroller(ids.clone());
    let (sc, _bystander) = ids.get().expect("the node ids");

    // Start from a clean slate so the assertion is about this scroll only.
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .tree
        .damage
        .paint_dirty_nodes
        .clear();

    mcp_scroll(&mut app, 100.0, 50.0, 0.0, 300.0);

    let dirty = app
        .doc
        .as_ref()
        .unwrap()
        .borrow()
        .tree
        .damage
        .paint_dirty_nodes
        .clone();
    assert!(
        dirty.contains(&sc),
        "the scrolled container must be in paint_dirty_nodes, got {dirty:?}"
    );
}

/// The live failure mode, reproduced: when this was reported, an *empty*
/// `paint_dirty_nodes` meant a full repaint and a correct frame, so the
/// corruption only appeared when something *else* was already dirty (in
/// the report, a drawer that had just closed). Seed one unrelated dirty
/// node and the damage has to cover the container anyway. (Since #886 an
/// empty damage repaints nothing, so the entry is needed either way.)
#[test]
fn an_mcp_scroll_widens_a_dirty_region_that_already_has_other_nodes_in_it() {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let mut app = app_with_scroller(ids.clone());
    let (_sc, bystander) = ids.get().expect("the node ids");

    // Something unrelated repainted this frame: the 20x20 box at
    // (600, 500), whose own dirty region stops well short of the scroller.
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.tree.damage.paint_dirty_nodes.clear();
        d.tree.damage.paint_dirty_nodes.push(bystander);
        let alone = rinch_dom::paint::compute_dirty_region(&d.tree, 1.0, 800.0, 600.0)
            .expect("the bystander is dirty");
        assert!(
            alone.x0 > 200.0 && alone.y0 > 100.0,
            "the bystander must not already cover the scroller, got {alone:?}"
        );
    }

    mcp_scroll(&mut app, 100.0, 50.0, 0.0, 300.0);

    let region = {
        let doc = app.doc.as_ref().unwrap();
        let d = doc.borrow();
        rinch_dom::paint::compute_dirty_region(&d.tree, 1.0, 800.0, 600.0)
    }
    .expect("something is dirty, so there is a region");

    // The container is the 200x100 box at the origin, and the bystander
    // sits at (600, 500) — so it is the *near* corner that proves the
    // region grew: `x1`/`y1` alone are already past 200/100 from the
    // bystander's own rect and would pass without the fix.
    assert!(
        region.x0 <= 0.0 && region.y0 <= 0.0,
        "the region must reach the scrolled container at the origin, got {region:?}"
    );
    assert!(
        region.x1 >= 200.0 && region.y1 >= 100.0,
        "and cover all of it, got {region:?}"
    );
}

/// The MCP tool documents positive as "scroll down" / "scroll right", while
/// a wheel delta is negative in those directions — so the sign has to
/// convert exactly once, at the boundary. Both axes, because the old
/// hand-written arm ignored `delta_x` for document scrolling entirely.
#[test]
fn an_mcp_scroll_moves_both_axes_in_the_documented_direction() {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let mut app = app_with_scroller(ids.clone());
    let (sc, _bystander) = ids.get().expect("the node ids");
    assert_eq!(offsets(&app, sc), (0.0, 0.0));

    mcp_scroll(&mut app, 100.0, 50.0, 120.0, 300.0);
    let (left, top) = offsets(&app, sc);
    assert!(top > 0.0, "positive delta_y must scroll down, got {top}");
    assert!(left > 0.0, "positive delta_x must scroll right, got {left}");

    // And back, so a wrong sign cannot pass by clamping at 0.
    mcp_scroll(&mut app, 100.0, 50.0, -120.0, -300.0);
    assert_eq!(
        offsets(&app, sc),
        (0.0, 0.0),
        "a negative delta must undo it"
    );
}

/// `perf_stats` answers the document's counters as JSON keyed by counter
/// name, and `reset: true` zeroes them after the read.
#[test]
fn perf_stats_reports_and_resets_the_counters() {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let mut app = app_with_scroller(ids);
    app.end_perf_frame();
    let mut actions = Vec::new();
    let DebugResult::Json { data } = app.execute_debug_command(
        DebugCommandKind::PerfStats { reset: true },
        &mut actions,
        1.0,
        VIEWPORT,
    ) else {
        panic!("perf_stats answers JSON");
    };
    assert_eq!(data["frames"], 1);
    assert!(
        data["last_frame"]["layout_resolves"].as_u64().unwrap() > 0,
        "the mount's layout is in the frame it ended: {data}"
    );
    assert!(data["total"]["elements_cascaded"].as_u64().unwrap() > 0);
    assert!(data["current_frame"].is_object());
    assert_eq!(
        data["last_frame"].as_object().unwrap().len(),
        rinch_dom::perf::Counter::COUNT
    );

    let DebugResult::Json { data } = app.execute_debug_command(
        DebugCommandKind::PerfStats { reset: false },
        &mut actions,
        1.0,
        VIEWPORT,
    ) else {
        panic!("perf_stats answers JSON");
    };
    assert_eq!(data["frames"], 0, "reset zeroed the frame count: {data}");
    assert_eq!(data["total"]["elements_cascaded"], 0);
}

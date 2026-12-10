//! #3318 — an animation draws a frame only when its painted output changes,
//! and says when that will next be.
//!
//! rinchmon scrolls a history graph by `transform: translateX` at less than a
//! pixel a second, and every tick used to write the sample, dirty the node and
//! present: 142 paints a second on a 144 Hz display. A tick now writes a
//! running sample only when [`rinch_dom::animation::visible`] judges it drawn
//! differently from what the node shows (a quarter of a device pixel for a
//! position), and `animation_next_tick_due_ms` answers when the next such
//! change, or one of the animation's boundaries, comes.
//!
//! The clock is pinned (`set_animation_clock_ms`), so every sample is exact.
//! Speeds are off the fixed points: 2 px/s, not 1, so the quarter-pixel
//! crossing (125 ms) is not the look-ahead horizon (250 ms).

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::animation::schedule::{SCAN_HORIZON_MS, SCAN_STEP_MS};

const CSS: &str = "
    @keyframes k3318-crawl { from { transform: translateX(0px); } to { transform: translateX(-1200px); } }
    @keyframes k3318-dash  { from { transform: translateX(0px); } to { transform: translateX(-600px); } }
    @keyframes k3318-nudge { from { transform: translateX(0px); } to { transform: translateX(0.1px); } }
    @keyframes k3318-jump  { from { width: 40px; } to { width: 100px; } }
    .box   { width: 30px; height: 20px; }
    .crawl { animation: k3318-crawl 600s linear infinite; }
    .dash  { animation: k3318-dash 1000ms linear infinite; }
    .nudge { animation: k3318-nudge 500ms linear 1; }
    .jump  { animation: k3318-jump 400ms steps(1, end) 1 forwards; }
    .later { animation: k3318-crawl 600s linear 300ms infinite; }
";

const VP: (f32, f32) = (800.0, 600.0);
const T0: f64 = 1_000_000.0;

fn mount(class: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(CSS);
    let body = doc.body();
    let node = doc.create_element("div");
    doc.set_attribute(node, "class", &format!("box {class}"));
    doc.append_child(body, node);
    doc.resolve_layout(VP.0, VP.1);
    // The first tick starts the pending animation at T0 (#768).
    doc.tick_animations();
    doc.resolve_layout(VP.0, VP.1);
    (doc, node)
}

/// Moves the clock to `T0 + ms`, ticks, and says whether the tick drew the
/// node: it was ticked and marked for paint.
fn tick_at(doc: &mut RinchDocument, node: NodeId, ms: f64) -> bool {
    let _ = doc.take_dirty_nodes();
    doc.tree.damage.paint_dirty_nodes.clear();
    doc.set_animation_clock_ms(Some(T0 + ms));
    doc.tick_animations();
    let ticked = doc.tree.animations.ticked.contains(&node.0);
    let painted = doc.tree.damage.paint_dirty_nodes.contains(&node.0);
    assert_eq!(
        ticked, painted,
        "at {ms}ms: a ticked node is a dirtied one, and only it"
    );
    doc.resolve_layout(VP.0, VP.1);
    ticked
}

fn translate_x(doc: &RinchDocument, node: NodeId) -> f64 {
    doc.tree
        .get(node.0)
        .unwrap()
        .computed_style
        .transform
        .matrix[4]
}

fn due(doc: &RinchDocument) -> f64 {
    doc.animation_next_tick_due_ms().expect("something runs") - T0
}

#[test]
fn a_sub_pixel_translate_draws_nothing_until_it_crosses_a_quarter_pixel() {
    let (mut doc, node) = mount("crawl");
    // 2 px/s: 0.2 px at 100 ms, 0.26 px at 130 ms.
    for ms in [16.0, 50.0, 100.0, 120.0] {
        assert!(!tick_at(&mut doc, node, ms), "{ms}ms moved under 0.25 px");
        assert_eq!(translate_x(&doc, node), 0.0, "and the shown value stays");
    }
    assert!(tick_at(&mut doc, node, 130.0), "130ms moved 0.26 px");
    assert!((translate_x(&doc, node) + 0.26).abs() < 1e-6);
    // Measured from what is shown now, not from where it started: the next
    // frame is another quarter pixel on.
    assert!(
        !tick_at(&mut doc, node, 250.0),
        "0.24 px on from the last frame"
    );
    assert!(
        tick_at(&mut doc, node, 260.0),
        "0.26 px on from the last frame"
    );
}

#[test]
fn a_sub_pixel_translate_asks_for_its_next_tick_when_it_will_cross() {
    let (mut doc, node) = mount("crawl");
    assert!(!tick_at(&mut doc, node, 16.0));
    // From 0 the output crosses 0.25 px at 125 ms; the look-ahead answers its
    // first sample at or past it.
    let d = due(&doc);
    assert!(
        (125.0..125.0 + SCAN_STEP_MS + 1e-9).contains(&d),
        "due at {d}ms, not the next vsync"
    );
    assert!(tick_at(&mut doc, node, d), "and that tick draws");
}

#[test]
fn a_fast_animation_draws_every_frame_and_asks_for_the_next_one() {
    let (mut doc, node) = mount("dash");
    // 600 px/s: about 10 px a 60 Hz frame.
    for frame in 1..=10 {
        let ms = f64::from(frame) * 16.7;
        assert!(tick_at(&mut doc, node, ms), "frame {frame} moved");
        let d = due(&doc);
        assert!(
            (d - (ms + SCAN_STEP_MS)).abs() < 1e-9,
            "frame {frame}: the next change is one step on, at {d}ms"
        );
    }
}

#[test]
fn a_step_animation_sleeps_until_its_step_and_writes_its_fill_on_time() {
    let (mut doc, node) = mount("jump");
    let width = |doc: &RinchDocument| doc.tree.get(node.0).unwrap().layout.width;
    assert_eq!(width(&doc), 40.0, "steps(1, end) holds the start");
    assert!(!tick_at(&mut doc, node, 16.0));
    // Nothing changes until the end: the horizon, then the end itself.
    assert_eq!(due(&doc), 16.0 + SCAN_HORIZON_MS);
    assert!(!tick_at(&mut doc, node, 16.0 + SCAN_HORIZON_MS));
    // The duration is held as an `f32`'s worth of milliseconds.
    let end = due(&doc);
    assert!((end - 400.0).abs() < 1e-4, "the active end is a boundary");
    assert!(tick_at(&mut doc, node, end), "the end writes the fill");
    assert_eq!(width(&doc), 100.0);
    assert_eq!(
        doc.animation_next_tick_due_ms(),
        None,
        "and then it settles"
    );
}

#[test]
fn an_animation_whose_frames_were_skipped_still_ends_on_time() {
    // 0 → 0.1 px over 500 ms: no frame is ever drawn while it runs.
    let (mut doc, node) = mount("nudge");
    for ms in [100.0, 200.0, 300.0] {
        assert!(!tick_at(&mut doc, node, ms));
    }
    assert_eq!(due(&doc), 500.0, "the end is due though nothing moves");
    assert!(tick_at(&mut doc, node, 500.0), "the end restyles the node");
    assert!(
        !doc.tree.animations.active_animations.contains_key(&node.0),
        "and the animation is over"
    );
}

#[test]
fn a_delayed_animation_wakes_at_the_end_of_its_delay() {
    let (mut doc, node) = mount("later");
    // At 16 ms the look-ahead's horizon (266 ms) comes first; at 100 ms the
    // delay's end (300 ms) does.
    assert!(!tick_at(&mut doc, node, 16.0));
    assert_eq!(due(&doc), 16.0 + SCAN_HORIZON_MS);
    assert!(!tick_at(&mut doc, node, 100.0));
    assert!(
        (due(&doc) - 300.0).abs() < 1e-4,
        "the delay's end, in f32 ms"
    );
}

#[test]
fn a_tolerance_of_zero_draws_every_change() {
    let (mut doc, node) = mount("crawl");
    doc.set_animation_motion_tolerance(0.0);
    for ms in [16.0, 33.0, 50.0] {
        assert!(tick_at(&mut doc, node, ms), "{ms}ms moved, and is drawn");
        assert!((due(&doc) - (ms + SCAN_STEP_MS)).abs() < 1e-9);
    }
}

#[test]
fn the_display_scale_brings_the_next_frame_forward() {
    let (mut doc, node) = mount("crawl");
    doc.tree.device_scale = 2.0;
    // 0.2 CSS px is 0.4 device px at scale 2.
    assert!(tick_at(&mut doc, node, 100.0));
}

/// A fixed box's percentage resolves against the viewport, not against its
/// small parent: judged against the parent, 1% of a 20 px button is 0.2 px,
/// and the toast below would sit still for over a second, then jump (#3327
/// review). Against the 800 px viewport it moves 0.8 px/s, and crosses a
/// quarter pixel at 312.5 ms.
#[test]
fn a_fixed_box_judges_its_percentages_against_the_viewport() {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(
        "@keyframes k3318-grow { from { width: 1%; } to { width: 2%; } }
         .btn { width: 20px; height: 20px; }
         .toast { position: fixed; height: 10px; animation: k3318-grow 10s linear 1; }",
    );
    let body = doc.body();
    let btn = doc.create_element("div");
    doc.set_attribute(btn, "class", "btn");
    doc.append_child(body, btn);
    let toast = doc.create_element("div");
    doc.set_attribute(toast, "class", "toast");
    doc.append_child(btn, toast);
    doc.resolve_layout(VP.0, VP.1);
    doc.tick_animations();
    doc.resolve_layout(VP.0, VP.1);
    assert!(!tick_at(&mut doc, toast, 250.0), "0.2 px of motion");
    assert!(
        tick_at(&mut doc, toast, 400.0),
        "0.32 px of motion is drawn"
    );
    let w = doc.tree.get(toast.0).unwrap().computed_style.width;
    let rinch_dom::computed_style::DimensionValue::Percent(f) = w else {
        panic!("the toast presents a percentage: {w:?}");
    };
    assert!((f - 0.0104).abs() < 1e-6, "it presents 1.04%: {f}");
}

//! The shell's side of #3318: a running animation whose next sample would be
//! drawn unchanged asks for no redraw and leaves the scene clean, and the
//! loop learns from `animation_deadline` when to come back. One that moves
//! visibly redraws every turn, as before.
//!
//! The document's animation clock is pinned (`set_animation_clock_ms`), so
//! every turn samples a known time; nothing here sleeps.

use super::perf_expect::{about_to_wait, expect_frame, idle_turns, mount_settled, paint};
use super::*;

/// A 20px box running `animation` (with `@keyframes` named in `keyframes`),
/// mounted and settled, its clock pinned at the moment it was settled.
/// Returns the app and the time its animation started, on the real clock
/// while it was settled: every time a test sets is measured from it.
fn mount(keyframes: &'static str, animation: &'static str) -> (RinchApp, f64) {
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(&format!(
            "{keyframes} .a {{ width: 20px; height: 20px; background: rgb(0, 0, 200); \
             animation: {animation}; }}"
        ));
        style.append_child(&css);
        root.append_child(&style);
        let b = scope.create_element("div");
        b.set_attribute("class", "a");
        root.append_child(&b);
        root
    });
    let start = {
        let doc = app.doc.as_ref().unwrap().borrow();
        let now = doc.animation_now_ms();
        let anims = &doc.tree.animations.active_animations;
        assert_eq!(anims.len(), 1, "precondition: one animated node");
        let a = &anims.values().next().unwrap()[0];
        assert!(!a.pending, "precondition: started while it was settled");
        assert!(
            now - a.start_time_ms < 1000.0,
            "precondition: settling took under a second ({}ms)",
            now - a.start_time_ms
        );
        a.start_time_ms
    };
    // One turn on the clock pinned at the animation's start, so the deadline
    // is measured from it and every later turn's distance from the frame on
    // screen is the one the test names. Settling ran on the wall clock: a
    // turn pinned to wherever it stopped could sit within a quarter pixel of
    // a test's first turn, which then rightly drew nothing.
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(start));
    if about_to_wait(&mut app) {
        paint(&mut app);
    }
    app.reset_perf();
    (app, start)
}

fn set_clock(app: &RinchApp, ms: f64) {
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(ms));
}

/// How long from now until the animation's deadline.
fn wait(app: &RinchApp) -> Option<std::time::Duration> {
    app.animation_deadline()
        .map(|at| at.saturating_duration_since(rinch_core::timer::now()))
}

const CRAWL: &str = "@keyframes crawl { from { transform: translateX(0px); } to { transform: translateX(-120px); } }";

/// 0.2 px a second, rinchmon's graph scrolling by less than a pixel a
/// second: turns on an unmoved clock draw nothing, and the loop is told to
/// come back within the look-ahead's horizon, not at the next vsync.
#[test]
fn a_sub_pixel_animation_idles_and_names_its_next_tick() {
    let (mut app, _) = mount(CRAWL, "crawl 600s linear infinite");
    let (redraws, total) = idle_turns(&mut app, 20);
    assert_eq!(redraws, 0, "nothing moved by a quarter pixel");
    expect_frame("idle, sub-pixel animation", &total, &[]);
    let w = wait(&app).expect("a running animation has a deadline");
    let horizon = rinch_dom::animation::schedule::SCAN_HORIZON_MS;
    assert!(
        w.as_secs_f64() * 1000.0 > horizon - 1.0,
        "it is the horizon away (no change within it), not a vsync: {w:?}"
    );
}

/// The same animation, its clock moved to 1.3 s after it started (0.26 px):
/// that turn asks for a redraw, and the turn after it, on an unmoved clock,
/// does not.
#[test]
fn a_sub_pixel_animation_redraws_once_it_crosses_a_quarter_pixel() {
    let (mut app, t0) = mount(CRAWL, "crawl 600s linear infinite");
    set_clock(&app, t0 + 1300.0);
    assert!(about_to_wait(&mut app), "0.26 px is drawn");
    assert!(app.scene_dirty, "and the scene is dirtied for it");
    assert_eq!(
        wait(&app),
        None,
        "the redraw, not a timer, drives the next tick"
    );
    paint(&mut app);
    assert!(!about_to_wait(&mut app), "the next turn moved nothing");
    assert!(wait(&app).is_some());
}

/// 50 px a second: every 16 ms turn moves it most of a pixel and redraws.
#[test]
fn a_fast_animation_redraws_every_turn() {
    let (mut app, t0) = mount(
        "@keyframes dash { from { transform: translateX(0px); } to { transform: translateX(50px); } }",
        "dash 1s linear infinite",
    );
    for turn in 1..=10 {
        set_clock(&app, t0 + f64::from(turn) * 16.0);
        assert!(about_to_wait(&mut app), "turn {turn} moved 0.8 px");
        paint(&mut app);
    }
}

/// A one-shot whose every frame was skipped (0.1 px over 3 s) still ends on
/// time: the deadline is its end, and the turn at the end draws the cascaded
/// value back and asks for that frame.
#[test]
fn an_animation_whose_frames_were_skipped_ends_on_time() {
    let (mut app, t0) = mount(
        "@keyframes nudge { from { transform: translateX(0px); } to { transform: translateX(0.1px); } }",
        "nudge 3s linear 1",
    );
    // Within 250 ms of the end, so the end comes before the look-ahead's
    // horizon.
    set_clock(&app, t0 + 2900.0);
    assert!(!about_to_wait(&mut app));
    let w = wait(&app).expect("it still runs").as_secs_f64() * 1000.0;
    assert!((w - 100.0).abs() < 0.01, "due at its end, 100 ms on: {w}ms");
    set_clock(&app, t0 + 3000.0);
    assert!(about_to_wait(&mut app), "the end is a frame");
    paint(&mut app);
    assert!(!about_to_wait(&mut app));
    assert_eq!(wait(&app), None, "and nothing runs after it");
}

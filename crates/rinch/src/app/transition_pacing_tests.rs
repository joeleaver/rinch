//! Transition frames are paced as animation frames are (#3344): a tick
//! draws a transition only when its sample would be drawn differently from
//! the frame on screen, the app's rate cap holds it as it holds an
//! animation, and the tick at its end always draws its end value, on time.
//!
//! The scenario is rinchmon's dial, the issue's measurement: a value arc is
//! a dash along a `pathLength="100"` circle, `transition: stroke-dashoffset
//! 250ms ease-out`, and a new value steps it. The clock is pinned and
//! stepped at 144 Hz, the display the issue measured on.

use super::perf_expect::{about_to_wait, mount_settled, paint};
use super::*;
use rinch_dom::animation::schedule::SCAN_STEP_MS;
use rinch_dom::computed_style::LengthPercentageValue;
use std::cell::RefCell;
use std::rc::Rc;

/// The handle of the element whose class a test changes.
type Probe = Rc<RefCell<Option<NodeHandle>>>;

/// The dial: a 100×100 CSS px `<svg>` with `viewBox="0 0 100 100"` (one
/// user unit is one CSS px), a `r = 40` circle with `pathLength="100"` (a
/// path unit is 2π·40/100 ≈ 2.51 px along it), dashed by `css`, which names
/// it `.arc`.
fn dial(css: &'static str) -> (RinchApp, f64, Probe) {
    let probe: Probe = Rc::default();
    let slot = probe.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        style.append_child(&scope.create_text(css));
        root.append_child(&style);
        let svg = scope.create_element("svg");
        svg.set_attribute("viewBox", "0 0 100 100");
        svg.set_attribute("style", "width: 100px; height: 100px; display: block");
        let arc = scope.create_element("circle");
        for (k, v) in [
            ("class", "arc"),
            ("cx", "50"),
            ("cy", "50"),
            ("r", "40"),
            ("pathLength", "100"),
        ] {
            arc.set_attribute(k, v);
        }
        svg.append_child(&arc);
        root.append_child(&svg);
        *slot.borrow_mut() = Some(arc);
        root
    });
    let t0 = {
        let mut doc = app.doc.as_ref().unwrap().borrow_mut();
        let now = doc.animation_now_ms();
        doc.set_animation_clock_ms(Some(now));
        now
    };
    if about_to_wait(&mut app) {
        paint(&mut app);
    }
    (app, t0, probe)
}

/// The arc's dash offset is 58 and steps to 55 (3 of 100, the issue's
/// "a dial whose value moves 3 %"), or to `to`.
fn dial_css(to: f32) -> &'static str {
    Box::leak(
        format!(
            ".arc {{ fill: none; stroke: rgb(0, 0, 200); stroke-width: 8; \
             stroke-dasharray: 100; stroke-dashoffset: 58; \
             transition: stroke-dashoffset 250ms ease-out; }} \
             .arc.next {{ stroke-dashoffset: {to}; }}"
        )
        .into_boxed_str(),
    )
}

fn set_clock(app: &RinchApp, ms: f64) {
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(ms));
}

/// The arc's `stroke-dashoffset` as the document holds it now.
fn dashoffset(app: &RinchApp, probe: &Probe) -> f32 {
    let id = probe.borrow().as_ref().unwrap().node_id().0;
    let doc = app.doc.as_ref().unwrap().borrow();
    match doc
        .tree
        .get(id)
        .unwrap()
        .computed_style
        .svg
        .as_ref()
        .unwrap()
        .stroke_dashoffset
    {
        LengthPercentageValue::Length(px) => px,
        LengthPercentageValue::Zero => 0.0,
        other => panic!("a dash offset in user units: {other:?}"),
    }
}

/// Step the dial to its next value at `t0` and turn a 144 Hz loop from `t0`
/// through `t0 + 300 ms` (the 250 ms transition and a little after). Returns
/// how many turns drew, and whether the turn at exactly `t0 + 250` drew.
fn step_and_run(app: &mut RinchApp, t0: f64, probe: &Probe) -> (usize, bool) {
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "arc next");
    let step = 1000.0 / 144.0;
    let mut drew = 0;
    let mut end_drew = false;
    // The turns of the display, plus the end itself: the shell wakes there
    // (`animation_deadline`) whatever the display's phase.
    let mut times: Vec<f64> = (0..=43).map(|i| i as f64 * step).collect();
    times.push(250.0);
    times.sort_by(f64::total_cmp);
    for at in times {
        set_clock(app, t0 + at);
        if about_to_wait(app) {
            drew += 1;
            end_drew |= at == 250.0;
            paint(app);
        }
    }
    (drew, end_drew)
}

/// Before #3344 every turn of the 250 ms ease drew: about 36 at 144 Hz. A
/// tolerance of `0` (`set_animation_motion_tolerance`, every change drawn)
/// is that behaviour, and pins the turn count the skip is measured against.
#[test]
fn with_no_tolerance_a_dash_transition_draws_every_turn() {
    let (mut app, t0, probe) = dial(dial_css(55.0));
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_motion_tolerance(0.0);
    let (drew, end_drew) = step_and_run(&mut app, t0, &probe);
    assert!((36..=38).contains(&drew), "every turn draws: {drew}");
    assert!(end_drew, "the end is a frame");
    assert_eq!(dashoffset(&app, &probe), 55.0);
}

/// The skip rule: a dash end moves 3 × 2.51 ≈ 7.5 device px over the whole
/// transition, so at most ⌈7.5 / 0.25⌉ = 31 turns can each move it a quarter
/// pixel, and ease-out spends its last turns moving less than that. A turn
/// that draws nothing writes nothing: the offset on the document is the one
/// on screen. The end is drawn at its exact value, on time.
#[test]
fn a_dash_transition_draws_only_the_turns_that_move_its_end() {
    let (mut app, t0, probe) = dial(dial_css(55.0));
    let (drew, end_drew) = step_and_run(&mut app, t0, &probe);
    assert!(
        drew <= 26,
        "turns that move the dash end only: {drew} of 37"
    );
    assert!(drew >= 10, "a visible motion still draws: {drew}");
    assert!(end_drew, "the end is a frame");
    assert_eq!(dashoffset(&app, &probe), 55.0, "exactly the end value");
    assert!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .animations
            .active_transitions
            .is_empty(),
        "and it is over"
    );
}

/// A smaller step draws fewer frames: one path unit is 2.51 px, about ten
/// quarter pixels, so no more than eleven turns (ten moves and the end).
#[test]
fn a_smaller_step_draws_fewer_frames() {
    let (mut app, t0, probe) = dial(dial_css(57.0));
    let (drew, end_drew) = step_and_run(&mut app, t0, &probe);
    assert!(drew <= 11, "about ten quarter pixels of motion: {drew}");
    assert!(end_drew, "the end is a frame");
    assert_eq!(dashoffset(&app, &probe), 57.0);
}

/// Between the frames that draw, the shell is told to sleep until the next
/// visible change, not to come back at the next vsync: a turn that drew
/// nothing leaves a deadline in the future.
#[test]
fn a_turn_that_draws_nothing_sleeps_until_the_next_change() {
    let (mut app, t0, probe) = dial(dial_css(57.0));
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "arc next");
    let step = 1000.0 / 144.0;
    let mut slept = 0;
    for i in 0..36 {
        let at = t0 + i as f64 * step;
        set_clock(&app, at);
        if about_to_wait(&mut app) {
            paint(&mut app);
            continue;
        }
        let deadline = app
            .animation_deadline()
            .expect("a running transition has a deadline");
        let wait = deadline
            .saturating_duration_since(rinch_core::timer::now())
            .as_secs_f64()
            * 1000.0;
        assert!(wait > 0.0, "a skipped turn at {i} sleeps");
        assert!(
            at + wait <= t0 + 250.0 + 1e-6,
            "never past the end: {wait}ms"
        );
        slept += 1;
    }
    assert!(slept > 0, "some turns of a slow ease draw nothing");
}

/// The look-ahead's deadline is the next visible change, not later: after
/// each turn that drew nothing, no display turn before the deadline would
/// draw (to within the look-ahead's resolution, one `SCAN_STEP_MS`), and the
/// turn at the deadline does. A look-ahead that slept to the
/// end, or for a fixed stretch, would sleep through changes and the dash
/// would freeze, then jump.
#[test]
fn a_skipped_turn_s_deadline_is_the_next_visible_change() {
    let (mut app, t0, probe) = dial(dial_css(55.0));
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "arc next");
    let step = 1000.0 / 144.0;
    let running = |app: &RinchApp| {
        !app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .animations
            .active_transitions
            .is_empty()
    };
    let (mut at, mut drew, mut slept, mut probed) = (t0, 0, 0, 0);
    // The first turn restyles the class change and starts the transition;
    // the loop runs until its end has been drawn.
    while drew == 0 || running(&app) {
        assert!(at <= t0 + 250.0 + 1e-3, "past the end at {}", at - t0);
        set_clock(&app, at);
        if about_to_wait(&mut app) {
            paint(&mut app);
            drew += 1;
            at += step;
            continue;
        }
        // The deadline is an `Instant` on the wall clock, `wait` after the
        // moment it was asked for; read from before asking, it is at most a
        // few microseconds long, never short.
        let asked = rinch_core::timer::now();
        let wait = app
            .animation_deadline()
            .expect("a running transition has a deadline")
            .saturating_duration_since(asked)
            .as_secs_f64()
            * 1000.0;
        assert!(wait > 0.0, "a skipped turn at {}ms sleeps", at - t0);
        let due = at + wait;
        // Every display turn it sleeps through would have drawn nothing,
        // but for one in the scan step before the deadline: the look-ahead
        // samples `SCAN_STEP_MS` apart, so a change it finds may have begun
        // up to that much earlier. A turn that draws nothing changes
        // nothing, so asking is harmless.
        let mut g = at + step;
        while g <= due - SCAN_STEP_MS {
            set_clock(&app, g);
            assert!(
                !about_to_wait(&mut app),
                "slept through a visible change at {}ms (deadline {}ms)",
                g - t0,
                due - t0
            );
            probed += 1;
            g += step;
        }
        set_clock(&app, due);
        assert!(
            about_to_wait(&mut app),
            "the deadline at {}ms draws",
            due - t0
        );
        paint(&mut app);
        drew += 1;
        slept += 1;
        at = due + step;
    }
    assert_eq!(dashoffset(&app, &probe), 55.0);
    assert!(slept >= 2, "the ease's tail sleeps between frames: {slept}");
    assert!(probed >= 1, "some sleep spans a display turn: {probed}");
}

/// The app's rate cap holds a transition to at most that many frames a
/// second, as it holds an animation (#3329): 30 Hz over 250 ms is eight
/// frames, and the end is one of them.
#[test]
fn a_capped_dash_transition_draws_at_most_the_cap() {
    let (mut app, t0, probe) = dial(dial_css(40.0));
    crate::set_max_animation_rate(Some(30.0));
    let (drew, end_drew) = step_and_run(&mut app, t0, &probe);
    crate::set_max_animation_rate(None);
    assert!(drew <= 9, "30 Hz over 250 ms, and the end: {drew}");
    assert!(end_drew, "the end is a frame");
    assert_eq!(dashoffset(&app, &probe), 40.0);
}

/// A window that cannot be seen ticks no transition (#3328), and the first
/// turn after it is shown puts the transition where the timeline has it.
#[test]
fn an_occluded_window_draws_no_transition_frame() {
    let (mut app, t0, probe) = dial(dial_css(40.0));
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "arc next");
    set_clock(&app, t0);
    if about_to_wait(&mut app) {
        paint(&mut app);
    }
    app.set_occluded(true);
    let step = 1000.0 / 144.0;
    for i in 1..20 {
        set_clock(&app, t0 + i as f64 * step);
        assert!(!about_to_wait(&mut app), "turn {i} draws nothing");
    }
    assert!(app.animation_deadline().is_none(), "and asks for no wake");
    app.set_occluded(false);
    set_clock(&app, t0 + 300.0);
    assert!(about_to_wait(&mut app), "shown, it draws");
    paint(&mut app);
    assert_eq!(dashoffset(&app, &probe), 40.0, "at its end");
}

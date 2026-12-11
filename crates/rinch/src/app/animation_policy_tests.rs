//! The shell's animation policy: a window that cannot be seen ticks nothing
//! and asks for no wake, and catches its animations up to the timeline when
//! shown (#3328); an app's rate cap holds a fast animation or transition to
//! at most that many frames a second, ending each on time (#3329).
//!
//! The document's animation clock is pinned (`set_animation_clock_ms`), so
//! every turn samples a known time; nothing here sleeps. The policy is the UI
//! thread's, and each test runs on its own thread, so a test that sets it
//! sets it for itself alone.

use super::perf_expect::{about_to_wait, mount_settled, paint};
use super::*;
use std::cell::RefCell;
use std::rc::Rc;

/// The probed box, as a handle a test can restyle after mounting.
type Probe = Rc<RefCell<Option<NodeHandle>>>;

/// A 20px box styled by `css` (which names it `.a`), mounted and settled,
/// its clock pinned at the moment it was settled. Returns the app, the time
/// its animation started (or the pinned time, with no animation), and the
/// box's handle.
fn mount(css: &'static str) -> (RinchApp, f64, Probe) {
    let probe: Probe = Rc::default();
    let slot = probe.clone();
    let mut app = mount_settled(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let text = scope.create_text(&format!(
            ".a, .b {{ width: 20px; height: 20px; background: rgb(0, 0, 200); }} {css}"
        ));
        style.append_child(&text);
        root.append_child(&style);
        let b = scope.create_element("div");
        b.set_attribute("class", "a");
        root.append_child(&b);
        *slot.borrow_mut() = Some(b);
        root
    });
    // The clock is pinned at the animation's start, so the mount's own turn
    // (the cap's first frame) is at `start` exactly.
    let start = {
        let mut doc = app.doc.as_ref().unwrap().borrow_mut();
        let now = doc.animation_now_ms();
        let start = doc
            .tree
            .animations
            .active_animations
            .values()
            .next()
            .map_or(now, |anims| anims[0].start_time_ms);
        doc.set_animation_clock_ms(Some(start));
        start
    };
    if about_to_wait(&mut app) {
        paint(&mut app);
    }
    (app, start, probe)
}

fn set_clock(app: &RinchApp, ms: f64) {
    app.doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_animation_clock_ms(Some(ms));
}

/// The box's `opacity` as the document holds it now.
fn opacity(app: &RinchApp, probe: &Probe) -> f32 {
    let id = probe.borrow().as_ref().unwrap().node_id().0;
    let doc = app.doc.as_ref().unwrap().borrow();
    doc.tree.get(id).unwrap().computed_style.opacity
}

/// How long from now until the animation's deadline, in ms.
fn wait_ms(app: &RinchApp) -> Option<f64> {
    app.animation_deadline().map(|at| {
        at.saturating_duration_since(rinch_core::timer::now())
            .as_secs_f64()
            * 1000.0
    })
}

/// Turns of a 144 Hz display over `from_ms..to_ms` after `t0`: the clock set
/// to each, the loop turned, and a redraw painted when one was asked for.
/// Returns how many turns drew.
fn turns_at_144hz(app: &mut RinchApp, t0: f64, from_ms: f64, to_ms: f64) -> usize {
    let step = 1000.0 / 144.0;
    let turns = ((to_ms - from_ms) / step).round() as usize;
    let mut drew = 0;
    for i in 0..turns {
        set_clock(app, t0 + from_ms + i as f64 * step);
        if about_to_wait(app) {
            drew += 1;
            paint(app);
        }
    }
    drew
}

const FADE: &str = "@keyframes fade { from { opacity: 0; } to { opacity: 1; } }";

/// Every frame of `fade 1s linear infinite` changes its opacity by more than
/// one 8-bit step at 144 Hz, so each turn of a visible window draws.
fn fast() -> (RinchApp, f64, Probe) {
    mount(Box::leak(
        format!("{FADE} .a {{ animation: fade 1s linear infinite; }}").into_boxed_str(),
    ))
}

// ---- #3328: a window that cannot be seen ---------------------------------

/// Occluded, a fast animation ticks nothing: no turn asks for a redraw or
/// dirties the scene, its sample stays where it was, and the loop is given
/// no deadline to wake for.
#[test]
fn an_occluded_window_ticks_nothing_and_holds_no_wake() {
    let (mut app, t0, probe) = fast();
    set_clock(&app, t0 + 100.0);
    assert!(about_to_wait(&mut app), "visible, it draws");
    paint(&mut app);
    let shown = opacity(&app, &probe);
    app.set_occluded(true);
    assert!(app.is_hidden());
    assert_eq!(turns_at_144hz(&mut app, t0, 110.0, 900.0), 0);
    assert!(!app.scene_dirty);
    assert_eq!(opacity(&app, &probe), shown, "the sample did not move");
    assert_eq!(wait_ms(&app), None, "nothing wakes the loop for it");
}

/// Shown again, the first turn samples the timeline's time then, as a
/// browser does for a tab shown again: the animation is where it would have
/// been, not where it stopped.
#[test]
fn shown_again_an_animation_catches_up_to_the_timeline() {
    let (mut app, t0, probe) = fast();
    set_clock(&app, t0 + 100.0);
    about_to_wait(&mut app);
    paint(&mut app);
    app.set_occluded(true);
    set_clock(&app, t0 + 600.0);
    assert!(!about_to_wait(&mut app));
    app.set_occluded(false);
    assert!(about_to_wait(&mut app), "the turn after the show draws");
    let o = opacity(&app, &probe);
    assert!((o - 0.6).abs() < 0.01, "at 600 ms of 1 s, not 100: {o}");
}

/// A run that ended while the window was hidden ends in the first frame
/// after it is shown: a `forwards` fill is written, and nothing runs after.
#[test]
fn an_animation_that_ended_while_hidden_fills_when_shown() {
    let (mut app, t0, probe) = mount(Box::leak(
        format!("{FADE} .a {{ animation: fade 300ms linear 1 forwards; }}").into_boxed_str(),
    ));
    set_clock(&app, t0 + 50.0);
    about_to_wait(&mut app);
    paint(&mut app);
    app.set_occluded(true);
    set_clock(&app, t0 + 2000.0);
    assert!(
        !about_to_wait(&mut app),
        "hidden past its end: still nothing"
    );
    assert!(opacity(&app, &probe) < 0.5, "the end is not written yet");
    app.set_occluded(false);
    assert!(about_to_wait(&mut app), "the end is a frame");
    paint(&mut app);
    assert_eq!(opacity(&app, &probe), 1.0, "its fill");
    assert!(!about_to_wait(&mut app));
    assert_eq!(wait_ms(&app), None, "and nothing runs after it");
}

/// Without a fill, the run that ended while hidden hands the cascaded value
/// back in the first frame after the show.
#[test]
fn an_animation_without_a_fill_hands_back_the_cascade_when_shown() {
    let (mut app, t0, probe) = mount(Box::leak(
        format!("{FADE} .a {{ opacity: 0.25; animation: fade 300ms linear 1; }}").into_boxed_str(),
    ));
    set_clock(&app, t0 + 50.0);
    about_to_wait(&mut app);
    paint(&mut app);
    app.set_occluded(true);
    set_clock(&app, t0 + 2000.0);
    assert!(!about_to_wait(&mut app));
    app.set_occluded(false);
    assert!(about_to_wait(&mut app));
    paint(&mut app);
    assert_eq!(opacity(&app, &probe), 0.25, "the cascaded opacity is back");
}

/// A transition that ran its course while the window was hidden is at its
/// end value in the first frame after the show.
#[test]
fn a_transition_that_ended_while_hidden_is_at_its_end_when_shown() {
    let (mut app, t0, probe) =
        mount(".a { opacity: 1; transition: opacity 400ms linear; } .b { opacity: 0; }");
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "a b");
    set_clock(&app, t0 + 10.0);
    about_to_wait(&mut app);
    paint(&mut app);
    assert!(
        !app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .animations
            .active_transitions
            .is_empty(),
        "precondition: the transition runs"
    );
    app.set_occluded(true);
    set_clock(&app, t0 + 3000.0);
    assert!(!about_to_wait(&mut app));
    app.set_occluded(false);
    assert!(about_to_wait(&mut app), "the end value asks for its frame");
    paint(&mut app);
    assert_eq!(opacity(&app, &probe), 0.0, "its end value");
    assert!(
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .animations
            .active_transitions
            .is_empty()
    );
}

/// `set_animate_while_hidden(true)` is the escape hatch: an occluded window
/// keeps ticking as a visible one does.
#[test]
fn animate_while_hidden_keeps_an_occluded_window_ticking() {
    crate::animation_policy::set_animate_while_hidden(true);
    let (mut app, t0, _) = fast();
    app.set_occluded(true);
    let drew = turns_at_144hz(&mut app, t0, 10.0, 110.0);
    crate::animation_policy::set_animate_while_hidden(false);
    assert_eq!(drew, 14, "every 144 Hz turn of 100 ms drew");
}

/// A window the app hid is hidden too, and showing it forgets an occlusion
/// its old surface reported (the desktop shell gives it a new one).
#[test]
#[cfg(feature = "windowing")]
fn a_withdrawn_window_is_hidden_and_its_show_clears_the_occlusion() {
    let (mut app, t0, _) = fast();
    app.set_occluded(true);
    app.set_withdrawn(true);
    assert_eq!(turns_at_144hz(&mut app, t0, 10.0, 200.0), 0);
    app.set_withdrawn(false);
    assert!(!app.is_hidden());
    assert!(about_to_wait(&mut app));
}

// ---- #3329: the app's rate cap -------------------------------------------

/// Under a 30 Hz cap a fast animation draws at most 30 frames in a second
/// of 144 Hz turns; it draws every turn without one.
#[test]
fn a_capped_fast_animation_draws_at_most_the_cap() {
    // Off the iteration boundaries: the mount drew opacity 0 at `t0`, and
    // `t0 + 1000` is opacity 0 again, a frame rightly judged unchanged.
    let (mut app, t0, _) = fast();
    assert_eq!(
        turns_at_144hz(&mut app, t0, 1010.0, 2010.0),
        144,
        "uncapped"
    );
    crate::set_max_animation_rate(Some(30.0));
    let drew = turns_at_144hz(&mut app, t0, 2010.0, 3010.0);
    crate::set_max_animation_rate(None);
    assert!((28..=30).contains(&drew), "30 Hz cap, 144 Hz turns: {drew}");
    assert_eq!(
        turns_at_144hz(&mut app, t0, 3010.0, 3110.0),
        14,
        "uncapped again"
    );
}

/// After a capped frame the loop is told to come back when the next one is
/// allowed, and a turn sooner than that, whatever woke it, draws nothing.
#[test]
fn a_capped_animation_sleeps_for_the_interval() {
    crate::set_max_animation_rate(Some(20.0));
    let (mut app, t0, _) = fast();
    set_clock(&app, t0 + 100.0);
    assert!(about_to_wait(&mut app));
    paint(&mut app);
    let w = wait_ms(&app).expect("a timed wake, not the redraw");
    set_clock(&app, t0 + 120.0);
    let early = about_to_wait(&mut app);
    set_clock(&app, t0 + 150.0);
    let on_time = about_to_wait(&mut app);
    crate::set_max_animation_rate(None);
    assert!((w - 50.0).abs() < 0.01, "1/20 s after the frame: {w}ms");
    assert!(!early, "20 ms on is too soon");
    assert!(on_time, "50 ms on is allowed");
}

/// The end of a run is never held back by the cap: a 2 Hz cap would allow
/// the next frame 500 ms after the last, but the run ends 100 ms after it,
/// and the turn at its end writes the fill.
#[test]
fn a_capped_animation_ends_on_time() {
    let (mut app, t0, probe) = mount(Box::leak(
        format!("{FADE} .a {{ animation: fade 700ms linear 1 forwards; }}").into_boxed_str(),
    ));
    // The cap's interval starts at a frame this test draws, not at whatever
    // the mount's own turn did.
    set_clock(&app, t0 + 100.0);
    assert!(about_to_wait(&mut app), "precondition: an uncapped frame");
    paint(&mut app);
    crate::set_max_animation_rate(Some(2.0));
    set_clock(&app, t0 + 400.0);
    let early = about_to_wait(&mut app);
    set_clock(&app, t0 + 600.0);
    let capped = about_to_wait(&mut app);
    paint(&mut app);
    let w = wait_ms(&app);
    set_clock(&app, t0 + 650.0);
    let held = about_to_wait(&mut app);
    set_clock(&app, t0 + 700.0);
    let at_end = about_to_wait(&mut app);
    paint(&mut app);
    crate::set_max_animation_rate(None);
    let w = w.expect("a timed wake");
    assert!(
        !early,
        "sooner than 500 ms after the last frame, the cap holds"
    );
    assert!(capped, "a frame once the interval has passed");
    assert!(
        (w - 100.0).abs() < 0.01,
        "due at the end, not the cap: {w}ms"
    );
    assert!(!held, "between, the cap holds");
    assert!(at_end, "the end is a frame");
    assert_eq!(opacity(&app, &probe), 1.0, "with its fill");
}

/// A transition follows the cap too, and ends on time.
#[test]
fn a_capped_transition_draws_at_most_the_cap_and_ends_on_time() {
    let (mut app, t0, probe) =
        mount(".a { opacity: 1; transition: opacity 1s linear; } .b { opacity: 0; }");
    crate::set_max_animation_rate(Some(10.0));
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "a b");
    let drew = turns_at_144hz(&mut app, t0, 0.0, 990.0);
    // The wake is reckoned from the animation clock: 5 ms before the end,
    // the end is due in 5 ms, sooner than the cap's next frame.
    set_clock(&app, t0 + 995.0);
    let w = wait_ms(&app).expect("a timed wake for the transition");
    set_clock(&app, t0 + 1000.0);
    let at_end = about_to_wait(&mut app);
    paint(&mut app);
    crate::set_max_animation_rate(None);
    assert!((9..=11).contains(&drew), "10 Hz over a second: {drew}");
    assert!((w - 5.0).abs() < 0.01, "due at its end: {w}ms");
    assert!(at_end, "the end is a frame");
    assert_eq!(opacity(&app, &probe), 0.0);
}

/// An animation that starts on a turn the cap held back still gets its
/// wake: that turn did not tick, so the document's look-ahead knows nothing
/// of it, and the cap's next frame is when it is due.
#[test]
fn an_animation_started_on_a_held_turn_wakes_at_the_caps_next_frame() {
    let (mut app, t0, probe) = mount(Box::leak(
        format!(
            "{FADE} .a {{ opacity: 1; transition: opacity 100ms linear; }} \
             .b {{ opacity: 0; }} .c {{ animation: fade 1s linear infinite; }}"
        )
        .into_boxed_str(),
    ));
    crate::set_max_animation_rate(Some(5.0));
    // A transition whose end is the last frame that drew (its 100 ms is an
    // `f32`, a hair over 100 on the `f64` clock).
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "a b");
    set_clock(&app, t0);
    about_to_wait(&mut app);
    paint(&mut app);
    set_clock(&app, t0 + 101.0);
    assert!(about_to_wait(&mut app), "the transition's end draws");
    paint(&mut app);
    assert_eq!(wait_ms(&app), None, "nothing runs");
    // 50 ms later, inside the cap's 200 ms, an animation starts.
    probe
        .borrow()
        .as_ref()
        .unwrap()
        .set_attribute("class", "a b c");
    set_clock(&app, t0 + 151.0);
    about_to_wait(&mut app);
    paint(&mut app);
    let w = wait_ms(&app);
    set_clock(&app, t0 + 301.0);
    let next = about_to_wait(&mut app);
    crate::set_max_animation_rate(None);
    let w = w.expect("a wake for the new animation");
    assert!((w - 150.0).abs() < 0.01, "at the cap's next frame: {w}ms");
    assert!(next, "which draws it");
}

/// Values that are not a rate turn the cap off.
#[test]
fn a_rate_that_is_not_positive_and_finite_turns_the_cap_off() {
    for bad in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        crate::set_max_animation_rate(Some(30.0));
        crate::set_max_animation_rate(Some(bad));
        assert_eq!(crate::max_animation_rate(), None, "{bad}");
    }
}

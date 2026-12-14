//! A running transition is cancelled when its property stops *matching*
//! `transition-property`, not when its duration changes (#3416).
//!
//! css-transitions-1 §3, item 3: "If the element has a running transition for
//! the property, there is not a matching transition-property value, then
//! implementations must cancel the running transition". A changed
//! `transition-duration` or `-delay` is no reason: a transition that has
//! started keeps its own timing. Item 4.2 is the other cancel, and needs a new
//! after-change value: with a combined duration of zero or less, the running
//! transition is cancelled and the new value stands at once.
//!
//! Each case runs `width` 0 → 100px over 200ms `linear`, switches the
//! `transition` list 100ms in (at 50px), and reads the width at once and 50ms
//! later. Chrome 159 gives the same answers for the same documents: 50px then
//! 75px where the transition goes on, 100px where it is cancelled, and the new
//! target where one is set. `transition: width 0s`, a list of only `0s` items
//! and no `transition` at all (its initial value is `all 0s`) used to cancel,
//! while `opacity 200ms, width 0s` did not.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::time::Duration;

fn assert_near(what: &str, got: f32, want: f32) {
    assert!((got - want).abs() < 0.5, "{what}: {got}, want {want}");
}

const RUNNING: &str = "width:100px;transition:width 200ms linear";

/// Starts `#e`'s `width` transition, restyles it to `then` 100ms in, and
/// returns its width straight after that restyle and 50ms later.
fn switch_at_halfway(then: &'static str) -> (f32, f32) {
    let phase = Signal::new(0u8);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "e",
                  style: {move || format!("height:10px;{}", match phase.get() {
                      0 => "width:0;transition:width 200ms linear",
                      1 => RUNNING,
                      _ => then,
                  })} }
        }
    });
    app.settle();
    phase.set(1);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    assert_near("halfway, before the switch", app.bounds("#e").width, 50.0);
    phase.set(2);
    app.settle();
    let at_once = app.bounds("#e").width;
    app.advance_time(Duration::from_millis(50));
    (at_once, app.bounds("#e").width)
}

fn assert_goes_on(then: &'static str) {
    let (at_once, later) = switch_at_halfway(then);
    assert_near(&format!("`{then}`, at once"), at_once, 50.0);
    assert_near(&format!("`{then}`, 50ms later"), later, 75.0);
}

fn assert_cancelled_to(then: &'static str, want: f32) {
    let (at_once, later) = switch_at_halfway(then);
    assert_near(&format!("`{then}`, at once"), at_once, want);
    assert_near(&format!("`{then}`, 50ms later"), later, want);
}

/// The issue's two shapes: one `0s` item naming the property, alone or after
/// an item that transitions something else. Both still match `width`.
#[test]
fn a_zero_item_that_still_matches_keeps_it_running() {
    assert_goes_on("width:100px;transition:width 0s");
    assert_goes_on("width:100px;transition:opacity 200ms linear, width 0s");
}

/// A list of nothing but `0s` items, `all 0s`, and a combined duration below
/// zero all match `width` too.
#[test]
fn a_list_that_can_start_nothing_keeps_it_running() {
    assert_goes_on("width:100px;transition:opacity 0s, width 0s");
    assert_goes_on("width:100px;transition:all 0s");
    assert_goes_on("width:100px;transition:width 100ms linear -150ms");
}

/// Declaring no `transition` leaves its initial value, `all 0s`, which
/// matches every property: the running transition goes on.
#[test]
fn no_declared_transition_keeps_it_running() {
    assert_goes_on("width:100px");
}

/// A list that no longer names `width` does cancel it (§3 item 3), and the
/// after-change value stands.
#[test]
fn a_list_that_stops_matching_cancels_it() {
    assert_cancelled_to("width:100px;transition:none", 100.0);
    assert_cancelled_to("width:100px;transition:opacity 0s", 100.0);
    assert_cancelled_to("width:100px;transition:opacity 200ms linear", 100.0);
}

/// A new target under a list that still matches but has no combined duration
/// cancels the running transition (§3 item 4.2): the new value stands.
#[test]
fn a_new_target_with_no_combined_duration_cancels_it() {
    assert_cancelled_to("width:40px;transition:width 0s", 40.0);
    assert_cancelled_to("width:40px;transition:opacity 200ms linear, width 0s", 40.0);
    assert_cancelled_to("width:40px", 40.0);
    assert_cancelled_to("width:40px;transition:width 100ms linear -150ms", 40.0);
}

/// The delayed-hide overlay idiom still reopens when its shown state declares
/// no `transition` at all: that state's initial `all 0s` matches `visibility`
/// now, so §3 item 3 no longer cancels the pending hide, but item 4.1 does —
/// the hide's current value, `visible` during its delay, already equals the
/// reopened after-change value. Chrome stays visible here too.
#[test]
fn a_shown_state_with_no_transition_still_cancels_a_pending_hide() {
    let open = Signal::new(true);
    let mut app = TestApp::mount(move |__scope: &mut RenderScope| {
        rsx! {
            div { id: "o",
                  style: {move || if open.get() {
                      "width:10px;height:10px;visibility:visible"
                  } else {
                      "width:10px;height:10px;visibility:hidden;\
                       transition:visibility 0s linear 200ms"
                  }} }
        }
    });
    app.settle();
    open.set(false);
    app.settle();
    app.advance_time(Duration::from_millis(100));
    let vis = |app: &TestApp| app.computed_style("#o", "visibility");
    assert_eq!(
        vis(&app).as_deref(),
        Some("Visible"),
        "inside the hide's delay"
    );
    open.set(true);
    app.settle();
    app.advance_time(Duration::from_millis(300));
    assert_eq!(
        vis(&app).as_deref(),
        Some("Visible"),
        "reopened, after the delay"
    );
}

//! The frame requests a test makes are served, not kept (#3375): `TestApp`
//! once kept every `RequestRedraw` in its actions until the test called
//! `take_actions`, so a test playing a transition's frames grew its heap by
//! one action a frame, without bound.

use std::time::Duration;

use rinch_core::Signal;
use rinch_core::dom::RenderScope;
use rinch_platform::AppAction;

use super::TestApp;

/// A box whose width a signal sets, easing to each new width over 250 ms,
/// settled after its mount.
fn easing_box() -> (TestApp, Signal<u32>) {
    let width = std::rc::Rc::new(std::cell::Cell::new(None));
    let w = width.clone();
    let mut app = TestApp::builder(move |scope: &mut RenderScope| {
        let wide = Signal::new(40_u32);
        w.set(Some(wide));
        let bar = scope.create_element("div");
        let b = bar.clone();
        scope.create_effect(move || {
            b.set_attribute(
                "style",
                &format!(
                    "width: {}px; height: 10px; transition: width 250ms linear",
                    wide.get()
                ),
            );
        });
        bar
    })
    .mount();
    app.settle();
    let signal = width.get().expect("mounted");
    (app, signal)
}

#[test]
fn playing_a_transitions_frames_keeps_no_frame_requests() {
    let (mut app, wide) = easing_box();
    let mut frames = 0;
    let mut halfway = Vec::new();
    // Ten transitions, each played frame by frame at 144 Hz.
    for round in 0..10_u32 {
        wide.set(if round % 2 == 0 { 200 } else { 40 });
        for frame in 0..40 {
            app.advance_time(Duration::from_millis(7));
            frames += 1;
            if frame == 17 {
                halfway.push(app.bounds("div").width);
            }
        }
    }
    // The frames were played: halfway through each transition, the box was
    // between its two widths.
    assert!(
        halfway.iter().all(|w| *w > 40.0 && *w < 200.0),
        "the box did not ease: {halfway:?}"
    );
    assert!(
        !app.actions.contains(&AppAction::RequestRedraw),
        "{} frame requests kept after {frames} frames",
        app.actions
            .iter()
            .filter(|a| **a == AppAction::RequestRedraw)
            .count()
    );
}

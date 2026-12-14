//! A window's minimum and maximum size (#3296) through the public API, in
//! `rinch::testing` as the shell keeps them: `set_current_window_size` is
//! held inside the limits, and a limit changed while the window is open
//! resizes a window outside it and holds every later request.

use rinch::prelude::*;
use rinch::testing::{TestApp, WindowRequest};

fn component(__scope: &mut RenderScope) -> NodeHandle {
    rsx! { div {} }
}

#[test]
fn a_size_asked_for_is_held_inside_the_props_limits() {
    let mut app = TestApp::builder(component)
        .window_props(WindowProps {
            min_size: Some((400.0, 300.0)),
            max_size: Some((1000.0, 700.0)),
            ..WindowProps::default()
        })
        .mount();
    rinch::windows::set_current_window_size(100.0, 2000.0);
    app.settle();
    assert_eq!(
        app.take_window_requests(),
        [WindowRequest::SetSize(100.0, 2000.0)],
        "the request as the app made it"
    );
    assert_eq!(app.size(), (400, 700), "the size the window got");
}

#[test]
fn a_limit_set_while_open_resizes_the_window_and_holds_later_requests() {
    let mut app = TestApp::builder(component).size(800, 600).mount();
    rinch::windows::set_current_window_min_size(Some((1000.0, 500.0)));
    app.settle();
    assert_eq!(
        app.take_window_requests(),
        [WindowRequest::SetMinSize(Some((1000.0, 500.0)))]
    );
    assert_eq!(app.size(), (1000, 600), "raised to the new minimum");
    assert_eq!(app.window_props().min_size, Some((1000.0, 500.0)));

    rinch::windows::set_current_window_max_size(Some((1200.0, 550.0)));
    app.settle();
    assert_eq!(app.size(), (1000, 550), "lowered to the new maximum");

    // Cleared: the window may go anywhere again.
    rinch::windows::set_current_window_min_size(None);
    rinch::windows::set_current_window_max_size(None);
    rinch::windows::set_current_window_size(320.0, 240.0);
    app.settle();
    assert_eq!(app.size(), (320, 240));
}

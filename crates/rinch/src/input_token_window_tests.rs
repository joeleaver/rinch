//! A click's activation token reaches the window requests made inside its
//! callback (#3115), through the headless harness.

use crate::WindowProps;
use crate::input_token::with_input_token;
use crate::testing::{TestApp, WindowRequest};
use crate::windows::{focus_current_window, show_current_window};
use rinch_core::dom::RenderScope;

/// Inside a callback that came with a token, showing or focusing the window
/// is an activation with that token: a hidden window is shown, a covered
/// one raised. Outside, the same calls are the plain show and focus they
/// were.
#[test]
fn show_and_focus_inside_a_tokened_callback_activate_with_the_token_3115() {
    let mut app = TestApp::mount(|scope: &mut RenderScope| {
        crate::open_window(WindowProps::default(), |s: &mut RenderScope| {
            s.create_element("div")
        });
        scope.create_element("div")
    });
    with_input_token(Some("kwin-41".into()), show_current_window);
    with_input_token(Some("kwin-42".into()), focus_current_window);
    // No token: the plain requests they always were.
    with_input_token(None, show_current_window);
    focus_current_window();
    app.settle();
    assert_eq!(
        app.take_window_requests(),
        [
            WindowRequest::ActivateWithToken("kwin-41".into()),
            WindowRequest::ActivateWithToken("kwin-42".into()),
            WindowRequest::Show,
            WindowRequest::Focus,
        ]
    );

    // A handle's `show` and `focus` the same, for the window it names.
    let child = app.windows()[0];
    with_input_token(Some("kwin-43".into()), || child.show());
    with_input_token(Some("kwin-44".into()), || child.focus());
    child.show();
    child.focus();
    app.settle();
    assert_eq!(
        app.window(child).take_requests(),
        [
            WindowRequest::ActivateWithToken("kwin-43".into()),
            WindowRequest::ActivateWithToken("kwin-44".into()),
            WindowRequest::Show,
            WindowRequest::Focus,
        ]
    );
    assert!(
        app.take_window_requests().is_empty(),
        "not the main window's"
    );
}

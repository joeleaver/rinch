//! #1520: a hidden start and the window `can_create_surfaces` makes.

use super::*;
use rinch_core::element::WindowProps;

/// #1520: `visible: false` starts hidden; the default and absent props
/// do not.
#[test]
fn only_visible_false_starts_hidden() {
    assert!(!starts_hidden(None));
    assert!(!starts_hidden(Some(&WindowProps::default())));
    assert!(starts_hidden(Some(&WindowProps {
        visible: false,
        ..Default::default()
    })));
}

/// #1520 with #1519: a hidden start creates its sizing window invisible
/// even where the overlay steps would create it visible (a macOS
/// non-activating panel), and leaves every other start as the steps built
/// it — an ordinary window visible, an X11 overlay created hidden.
#[test]
fn a_hidden_start_overrides_the_overlay_visibility_and_nothing_else() {
    use super::overlay_window::{Backend, WindowSteps, apply_to_attributes};
    let panel = WindowProps {
        non_activating: true,
        ..Default::default()
    };
    let mac = WindowSteps::plan(&panel, false, Backend::MacOs);
    let built = || {
        apply_to_attributes(
            WindowAttributes::default(),
            mac,
            Backend::MacOs,
            None,
            None,
            None,
            None,
            None,
        )
    };
    assert!(built().visible, "the macOS panel itself is created visible");
    assert!(!hidden_start_attributes(built(), true).visible);
    assert!(
        !hidden_start_attributes(built(), true).active,
        "the steps' other attributes stay"
    );
    assert!(hidden_start_attributes(built(), false).visible);
    let x11 = WindowSteps::plan(&panel, false, Backend::X11);
    let x11_attrs = apply_to_attributes(
        WindowAttributes::default(),
        x11,
        Backend::X11,
        None,
        None,
        None,
        None,
        None,
    );
    assert!(
        !hidden_start_attributes(x11_attrs, false).visible,
        "the X11 overlay is created hidden as before"
    );
    assert!(hidden_start_attributes(WindowAttributes::default(), false).visible);
}

/// #1520: after a hidden start the document is mounted and the window
/// gone, and a later `can_create_surfaces` must not create (and mount)
/// again. Only the first call, with nothing mounted, creates one.
#[test]
fn surfaces_create_the_window_only_before_anything_is_mounted() {
    assert!(creates_window_on_surfaces(false, false), "first start");
    assert!(
        !creates_window_on_surfaces(false, true),
        "hidden start or tray: mounted, no window"
    );
    assert!(!creates_window_on_surfaces(true, true), "already shown");
}

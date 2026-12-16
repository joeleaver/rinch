use super::*;

#[test]
fn a_trusted_click_inside_a_pointer_gesture_is_suppressed() {
    assert!(!click_should_dispatch(true, true));
}

#[test]
fn a_trusted_click_with_no_gesture_in_flight_dispatches() {
    // The browser's keyboard-synthesised click on a focused <button>,
    // and an assistive-technology activation (trusted, no pointer of
    // its own on Firefox/WebKit).
    assert!(click_should_dispatch(false, true));
}

#[test]
fn an_untrusted_click_always_dispatches() {
    // element.click() / dispatchEvent: no pointerdown precedes it,
    // whatever gesture is in flight.
    assert!(click_should_dispatch(true, false));
    assert!(click_should_dispatch(false, false));
}

#[test]
fn native_activation_is_per_element_and_key() {
    assert_eq!(
        native_activation_selector("Enter"),
        Some("button, a[href], summary")
    );
    assert_eq!(native_activation_selector(" "), Some("button, summary"));
    assert_eq!(
        native_activation_selector("Spacebar"),
        Some("button, summary")
    );
    assert_eq!(native_activation_selector("Tab"), None);
    // A link is native on Enter only; Space on it is rinch's.
    assert!(
        native_activation_selector("Enter")
            .unwrap()
            .contains("a[href]")
    );
    assert!(!native_activation_selector(" ").unwrap().contains("a[href]"));
}

#[test]
fn only_enter_and_space_activate() {
    assert!(key_activates("Enter"));
    assert!(key_activates(" "));
    assert!(key_activates("Spacebar"));
    assert!(!key_activates("Tab"));
    assert!(!key_activates("a"));
    assert!(!key_activates("Escape"));
    assert!(!key_activates(""));
}

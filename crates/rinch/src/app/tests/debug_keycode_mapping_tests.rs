//! The debug channel's key names and typed characters map to the `KeyCode`s
//! a real keyboard reports.

use super::key_names::{char_to_keycode, keyname_to_keycode};
use rinch_platform::KeyCode;

#[test]
fn punctuation_maps_to_other_not_space() {
    // Punctuation must not masquerade as the spacebar (issue #151): with
    // `Other`, the hook's key string falls through to the `text` field.
    assert_eq!(char_to_keycode('.'), KeyCode::Other);
}

#[test]
fn space_char_keeps_its_named_keycode() {
    // Space-parity gotcha: an injected ' ' must still read as the
    // spacebar (`code = "Space"`), exactly like a physical press.
    assert_eq!(char_to_keycode(' '), KeyCode::Space);
}

#[test]
fn keyname_space_maps_to_space() {
    assert_eq!(keyname_to_keycode("Space"), Some(KeyCode::Space));
}

#[test]
fn keyname_single_char_punctuation_maps_to_other() {
    assert_eq!(keyname_to_keycode("."), Some(KeyCode::Other));
}

#[test]
fn unknown_multi_char_keyname_is_rejected() {
    // The KeyPress handler turns this into a DebugResult::Error rather
    // than a silent no-text `Other` press.
    assert_eq!(keyname_to_keycode("NoSuchKey"), None);
}

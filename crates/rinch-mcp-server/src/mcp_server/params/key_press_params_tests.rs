use super::KeyPressParams;

#[test]
fn modifiers_array_is_accepted_not_silently_dropped() {
    // The natural array shape from other automation protocols (issue #152):
    // it must land in `modifiers` for the tool to fold, not vanish into
    // serde's unknown-field handling.
    let p: KeyPressParams = serde_json::from_str(r#"{"key":"End","modifiers":["ctrl"]}"#).unwrap();
    assert_eq!(p.key, "End");
    assert_eq!(p.modifiers, vec!["ctrl".to_string()]);
    // Flat booleans stay defaulted; the key_press tool ORs the array in.
    assert!(!p.shift && !p.ctrl && !p.alt);
}

#[test]
fn flat_booleans_still_work_without_the_array() {
    let p: KeyPressParams =
        serde_json::from_str(r#"{"key":"End","ctrl":true,"shift":true}"#).unwrap();
    assert!(p.ctrl && p.shift && !p.alt);
    assert!(p.modifiers.is_empty());
}

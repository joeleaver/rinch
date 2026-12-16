use super::*;

#[test]
fn attr_truthiness_covers_both_emit_conventions() {
    // The rsx! macro stringifies bool closures.
    assert!(attr_is_truthy("true"));
    assert!(!attr_is_truthy("false"));
    // Components use the HTML presence form: an empty string is *present*,
    // hence true (e.g. a `hidden: {|| flag.get()}` binding rendering `""`).
    assert!(attr_is_truthy(""));
    // Other falsey spellings.
    assert!(!attr_is_truthy("0"));
    // Anything else (a stray value on a boolean attribute) is still "on",
    // matching HTML's "present attribute = true" rule.
    assert!(attr_is_truthy("on"));
    assert!(attr_is_truthy("checked"));
}

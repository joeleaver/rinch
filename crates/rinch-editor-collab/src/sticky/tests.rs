use super::walk::char_offset;
use crate::projection::u16_offset;

#[test]
fn char_and_utf16_offsets_are_inverse() {
    let s = "a😀b😀c";
    for chars in 0..=s.chars().count() {
        assert_eq!(char_offset(s, u16_offset(s, chars)), chars, "at {chars}");
    }
    // Inside the first surrogate pair (units 1..3): rounds up to after the emoji.
    assert_eq!(char_offset(s, 2), 2);
    assert_eq!(char_offset(s, 99), 5);
}

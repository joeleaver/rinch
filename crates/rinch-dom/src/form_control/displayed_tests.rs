//! What a text control shows ([`super::displayed`], #3817): the one rule
//! paint and the 1x readers share.

use super::{Displayed, displayed};
use crate::RinchDocument;
use rinch_core::dom::DomTree;

/// A control from `html` (an element with `id=f`), and what it shows for
/// `value`.
fn shown(html: &str, value: &str, check: impl FnOnce(Displayed<'_>)) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(body, html);
    let f = doc.query_selector("#f").expect("#f").0;
    check(displayed(doc.tree.get(f).expect("live"), value));
}

/// An empty field shows its placeholder, and the 1x readers measure
/// nothing for it: a placeholder never scrolls.
#[test]
fn an_empty_field_shows_its_placeholder_and_measures_nothing() {
    shown("<input id=f placeholder=Name>", "", |d| {
        assert_eq!(d.text, "Name");
        assert!(d.is_placeholder);
        assert_eq!(d.measured(), None);
    });
    shown("<input id=f>", "", |d| {
        assert_eq!(d.text, "");
        assert!(!d.is_placeholder);
        assert_eq!(d.measured(), None);
    });
}

/// A composition is spliced in at the caret, wins over the placeholder,
/// and puts the caret at its end; the 1x readers measure it.
#[test]
fn a_composition_is_spliced_in_at_the_caret() {
    let html = "<input id=f placeholder=Name data-focused=true \
                data-cursor-pos=1 data-preedit=xy>";
    shown(html, "ab", |d| {
        assert_eq!(d.text, "axyb");
        assert_eq!((d.cursor, d.anchor, d.preedit), (3, 3, Some((1, 3))));
        assert!(d.composing);
        assert_eq!(d.measured(), Some(("axyb", 3)));
    });
    shown(html, "", |d| {
        assert_eq!(d.text, "xy");
        assert!(!d.is_placeholder);
        assert_eq!(d.measured(), Some(("xy", 2)));
    });
    // Not while the field is blurred.
    shown(
        "<input id=f data-cursor-pos=1 data-preedit=xy>",
        "ab",
        |d| assert_eq!((&*d.text, d.composing), ("ab", false)),
    );
}

/// A password field shows a bullet per character, the caret and the anchor
/// moved onto them, and never a composition.
#[test]
fn a_password_shows_bullets_with_the_caret_on_them() {
    let html = "<input id=f type=password data-focused=true data-cursor-pos=3 \
                data-selection-start=1 data-preedit=xy>";
    shown(html, "aé b", |d| {
        assert_eq!(d.text, "\u{2022}".repeat(4));
        // Byte 3 is after `é` (two chars), byte 1 after `a`.
        assert_eq!((d.cursor, d.anchor), (6, 3));
        assert!(!d.composing);
        assert_eq!(d.measured(), Some((&*"\u{2022}".repeat(4), 6)));
    });
}

/// A caret or anchor inside a character, or past the value, is held to the
/// char boundary before it: a password's bullets are counted from it,
/// which sliced the value inside `é` and panicked.
#[test]
fn a_caret_inside_a_character_is_moved_back_onto_its_boundary() {
    let html = "<input id=f type=password data-cursor-pos=2 data-selection-start=9>";
    shown(html, "aé", |d| assert_eq!((d.cursor, d.anchor), (3, 6)));
    shown(
        "<input id=f data-cursor-pos=2 data-selection-start=9>",
        "aé",
        |d| assert_eq!((d.cursor, d.anchor), (1, 3)),
    );
}

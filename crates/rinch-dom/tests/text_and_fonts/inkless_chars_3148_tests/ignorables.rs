//! Default-ignorables beside the characters they shape with (#3148).
//!
//! The shaper hides a default-ignorable it did not substitute by putting the
//! face's space glyph, at zero advance, in its place. "Rinch Ink Test Vs"
//! makes that glyph blank and zero-advance, and then uses it to blank a base:
//! through cmap14 (`a` + U+FE00) and through a GSUB ligature (`b` + U+200D).
//! Its other glyphs are boxes. A rule that passes over "the space glyph at
//! zero advance" as a hidden ignorable cannot tell those apart; the shaped
//! text with the hidden ignorables removed can.

// One inkless character is a list of one range.
#![allow(clippy::single_range_in_vec_init)]

use super::*;

const VS_STACK: &str = "'Rinch Ink Test Vs'";

/// cmap14 maps `a` + U+FE00 to the blank space glyph: the selector is
/// consumed and the pair draws one blank glyph, so `a` draws nothing.
/// Followed by an inked mark, `a` still draws nothing, and the cluster's
/// blank glyph makes the mark inkless too (as for any cluster with one).
#[test]
fn a_base_a_variation_selector_blanks_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "a\u{FE00}", VS_STACK),
        vec![0..1, 1..4]
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "a\u{FE00}\u{301}", VS_STACK),
        vec![0..1, 1..4, 4..6]
    );
    // The selector merged into `a`'s cluster, which draws the space glyph.
    assert_eq!(clusters(&mut font_cx, "a\u{FE00}", VS_STACK), vec![0..4]);
    // `a` alone draws its box.
    assert_eq!(
        inkless_chars(&mut font_cx, "a", VS_STACK),
        Vec::<Range<usize>>::new()
    );
}

/// The face's `ccmp` ligates `b` + U+200D into the blank space glyph: GSUB
/// consumes the joiner, and `b` draws nothing.
#[test]
fn a_base_a_ligature_with_a_joiner_blanks_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "b\u{200D}", VS_STACK),
        vec![0..1, 1..4]
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "b\u{200D}\u{301}", VS_STACK),
        vec![0..1, 1..4, 4..6]
    );
}

/// The face's `ccmp` swaps `c` before U+200D for the blank space glyph and
/// the joiner after it for an inked box. The joiner, substituted, is drawn,
/// not hidden: its ink is not `c`'s, so `c` is reported.
#[test]
fn a_joiners_ink_does_not_stand_for_the_base_beside_it() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "c\u{200D}", VS_STACK),
        vec![0..1, 1..4]
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "c", VS_STACK),
        Vec::<Range<usize>>::new()
    );
}

/// What ordinary text does with default-ignorables stays inked; only the
/// ignorables themselves are reported. A letter with a variation selector
/// (cmap14 to an inked variant), an emoji with VS16 (cmap14, and the
/// one-glyph Noto Color Emoji subset, which hides it), ZWJ sequences an emoji
/// face ligates, one with VS16 inside, a ligature across a hidden U+2060, a
/// base with a mark, and a letter whose joiner the shaper hides in this face's
/// blank space glyph, left to right and right to left (where parley gathers
/// a cluster's glyphs in visual order).
#[test]
fn ordinary_text_with_ignorables_stays_inked() {
    let mut font_cx = context();
    let cases: [(&str, &str, Vec<Range<usize>>); 11] = [
        ("e\u{FE00}", VS_STACK, vec![1..4]),
        ("\u{2764}\u{FE0F}", VS_STACK, vec![3..6]),
        ("\u{1F600}\u{FE0F}", "'Noto Color Emoji'", vec![4..7]),
        ("\u{1F468}\u{200D}\u{1F469}", VS_STACK, vec![4..7]),
        (
            "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
            VS_STACK,
            vec![4..7, 7..10],
        ),
        ("fi", VS_STACK, vec![]),
        ("f\u{2060}i", VS_STACK, vec![1..4]),
        ("e\u{301}", VS_STACK, vec![]),
        ("e\u{FE00}\u{301}fi", VS_STACK, vec![1..4]),
        ("a\u{200D}", VS_STACK, vec![1..4]),
        ("\u{5D0}\u{200D}\u{5D0}", VS_STACK, vec![2..5]),
    ];
    for (text, stack, want) in cases {
        assert_eq!(
            inkless_chars(&mut font_cx, text, stack),
            want,
            "{text:?} under {stack}"
        );
    }
    // The family is one cluster (one grapheme, one ligature glyph).
    assert_eq!(
        clusters(&mut font_cx, "\u{1F468}\u{200D}\u{1F469}", VS_STACK),
        vec![0..11]
    );
}

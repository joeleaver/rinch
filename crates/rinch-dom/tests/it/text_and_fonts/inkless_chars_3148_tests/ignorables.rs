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
/// face ligates, one with VS16 inside, and a base with a mark. None of these
/// leaves a hidden ignorable's space glyph in a unit beside a base, so they
/// hold with nothing set apart too; the cases that need the glyphs set apart
/// are the next test's.
#[test]
fn ordinary_text_with_ignorables_stays_inked() {
    let mut font_cx = context();
    let cases: [(&str, &str, Vec<Range<usize>>); 8] = [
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
        ("e\u{301}", VS_STACK, vec![]),
        ("e\u{FE00}\u{301}fi", VS_STACK, vec![1..4]),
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

/// A default-ignorable the shaper hides in this face's blank space glyph,
/// in a unit with a base, leaves the base inked: the ligature `fi` across a
/// hidden U+2060, a letter and its joiner, and a joiner between two letters
/// right to left (where parley gathers a unit's glyphs in visual order).
/// Each needs the hidden ignorable's glyph set apart (`ink/drawn.rs`): with
/// nothing set apart, the blank glyph is judged with the base's and the
/// base is reported, as was measured for every case here (#3150's review).
#[test]
fn a_hidden_ignorables_glyph_does_not_blank_its_base() {
    let mut font_cx = context();
    let cases: [(&str, Vec<Range<usize>>); 3] = [
        ("f\u{2060}i", vec![1..4]),
        ("a\u{200D}", vec![1..4]),
        ("\u{5D0}\u{200D}\u{5D0}", vec![2..5]),
    ];
    for (text, want) in cases {
        assert_eq!(
            inkless_chars(&mut font_cx, text, VS_STACK),
            want,
            "{text:?}"
        );
    }
}

/// The run is shaped again with the script parley shaped it with (#3157).
/// "Rinch Ink Test Script" swaps `1` for another inked box under the `arab`
/// script only. In `ب1︀` the digit and its selector are a run of their own
/// (bidi level 2 in a right-to-left paragraph) with no script of their own,
/// which parley shapes as Arabic, the script before them. A script guessed
/// from the run's characters is none, which draws the plain `1`: the second
/// shaping no longer matched parley's, nothing was set apart, the hidden
/// selector's blank glyph was judged with the digit's, and the digit was
/// reported inkless.
#[test]
fn a_run_is_shaped_again_with_parleys_script() {
    const SCRIPT_STACK: &str = "'Rinch Ink Test Script'";
    let mut font_cx = context();
    let text = "\u{628}1\u{FE00}";
    assert_eq!(
        inkless_chars(&mut font_cx, text, SCRIPT_STACK),
        vec![3..6],
        "only the selector is inkless"
    );
    // The digit and its selector are one cluster, apart from the letter
    // (listed in visual order, the digit's run to the letter's left).
    assert_eq!(clusters(&mut font_cx, text, SCRIPT_STACK), vec![2..6, 0..2]);
}

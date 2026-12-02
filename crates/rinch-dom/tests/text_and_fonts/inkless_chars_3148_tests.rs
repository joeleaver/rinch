//! `rinch_dom::ink::inkless_chars` (#3148): which characters of a text are
//! drawn with no ink, per character, in the face the text actually picks.
//!
//! Host-independent: every stack here names a fixture face that covers the
//! characters asked about, so parley chooses it whatever the host has. The
//! faces are generated (`assets/fonts/ink-test/make_fonts.py`, which lists
//! each glyph's ink): "Rinch Ink Test" has an empty `.notdef`, "Rinch Ink
//! Test Boxed" a boxed one; both draw `A` and `B` as boxes and U+1D159, U+0301
//! and `x` as empty glyphs, and carry COLRv0 glyphs at U+E000 (a box layer),
//! U+E001 (an empty layer over a boxed outline) and U+E002 (a box layer in a
//! transparent palette colour over a boxed outline). The colour-bitmap face is
//! a one-glyph CBDT subset of Noto Color Emoji (U+1F600).

use std::ops::Range;

use rinch_core::dom::{DomContent, DomLayout, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::ink::inkless_chars;

const INK: &[u8] = include_bytes!("../../assets/fonts/ink-test/RinchInkTest.ttf");
const BOXED: &[u8] = include_bytes!("../../assets/fonts/ink-test/RinchInkTestBoxed.ttf");
const EMOJI: &[u8] = include_bytes!("../../assets/fonts/NotoColorEmoji-U1F600.ttf");

const STACK: &str = "'Rinch Ink Test'";
const BOXED_STACK: &str = "'Rinch Ink Test Boxed'";

/// A document's kind of context (the system fonts, the generic repair, the
/// defaults) with the fixture faces registered by their own family names.
fn context() -> parley::FontContext {
    use parley::fontique::Blob;
    let mut font_cx = rinch_dom::fonts::new_font_context();
    for face in [INK, BOXED, EMOJI] {
        let families = font_cx
            .collection
            .register_fonts(Blob::new(std::sync::Arc::new(face)), None);
        assert!(!families.is_empty(), "a fixture face did not register");
    }
    font_cx
}

fn inkless(text: &str, stack: &str) -> Vec<Range<usize>> {
    inkless_chars(&mut context(), text, stack)
}

#[test]
fn inked_text_is_reported_as_nothing() {
    assert_eq!(inkless("ABBA", STACK), Vec::<Range<usize>>::new());
    assert_eq!(inkless("", STACK), Vec::<Range<usize>>::new());
}

/// U+1D159 is `So`, an ordinary symbol; the face draws it as an empty glyph
/// with an advance, and that is what decides.
#[test]
fn a_symbol_the_face_draws_empty_is_reported() {
    let text = "A\u{1D159}B";
    assert_eq!(inkless(text, STACK), vec![1..5]);
    assert_eq!(&text[1..5], "\u{1D159}");
}

/// `A` + U+0301 is one cluster whose base is inked; the mark's own glyph is
/// empty, and it is still reported.
#[test]
fn a_blank_combining_mark_inside_an_inked_cluster_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "A\u{301}B", STACK),
        vec![1..3],
        "the mark is reported and neither inked letter is"
    );
    // One cluster, so the per-cluster answer ("Á has ink") is the one the
    // per-character rule has to beat.
    assert_eq!(clusters(&mut font_cx, "A\u{301}", STACK), vec![0..3]);
}

/// U+FE0E after `B`: one cluster, inked base. Under the boxed face the face
/// has no glyph for the selector, so its `.notdef` (a box) would answer a
/// plain cmap look-up; the shaper hides the selector instead, and it is
/// reported.
#[test]
fn a_variation_selector_inside_an_inked_cluster_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "B\u{FE0E}", BOXED_STACK),
        vec![1..4]
    );
    assert_eq!(clusters(&mut font_cx, "B\u{FE0E}", BOXED_STACK), vec![0..4]);
    // ZWJ between two inked letters, likewise.
    assert_eq!(
        inkless_chars(&mut font_cx, "A\u{200D}B", BOXED_STACK),
        vec![1..4]
    );
}

/// U+0378 is unassigned: no face maps it, so its cluster stays in the
/// stack's face and is drawn as that face's `.notdef`.
#[test]
fn an_empty_notdef_is_reported_and_a_boxed_one_is_not() {
    assert_eq!(inkless("A\u{378}", STACK), vec![1..3]);
    assert_eq!(inkless("A\u{378}", BOXED_STACK), Vec::<Range<usize>>::new());
}

/// Byte ranges, not char indices: two- three- and four-byte characters
/// around and between the reported ones.
#[test]
fn ranges_are_byte_ranges_of_multi_byte_text() {
    let text = "\u{1D159}A\u{301}\u{1D159}B \u{1D159}";
    let got = inkless(text, STACK);
    assert_eq!(got, vec![0..4, 5..7, 7..11, 12..13, 13..17]);
    let pieces: Vec<&str> = got.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(
        pieces,
        ["\u{1D159}", "\u{301}", "\u{1D159}", " ", "\u{1D159}"]
    );
}

/// A COLR glyph is judged by its colour layers, not by the outline a
/// renderer does not draw: a box layer is ink, an empty layer and a layer in
/// a transparent palette colour are not (both over a boxed outline).
#[test]
fn a_colr_glyph_is_judged_by_its_layers() {
    assert_eq!(inkless("\u{E000}", STACK), Vec::<Range<usize>>::new());
    assert_eq!(inkless("\u{E001}", STACK), vec![0..3]);
    assert_eq!(inkless("\u{E002}", STACK), vec![0..3]);
}

/// A CBDT emoji has no outline at all; its bitmap is its ink.
#[test]
fn a_colour_bitmap_glyph_is_ink() {
    assert_eq!(
        inkless("\u{1F600}", "'Noto Color Emoji'"),
        Vec::<Range<usize>>::new()
    );
}

/// The stack goes through the same family resolution a document's text
/// does: a document's computed `font-family`, read back, gives the same
/// answer as the stack written by hand.
#[test]
fn a_documents_computed_stack_answers_alike() {
    let mut doc = RinchDocument::new();
    {
        use parley::fontique::Blob;
        doc.font_cx
            .collection
            .register_fonts(Blob::new(std::sync::Arc::new(INK)), None);
    }
    let body = doc.body();
    let input = doc.create_element("input");
    doc.set_attribute(input, "style", "font-family: 'Rinch Ink Test', serif");
    doc.append_child(body, input);
    let text = doc.create_text("x");
    let span = doc.create_element("span");
    doc.append_child(span, text);
    doc.append_child(body, span);
    doc.resolve_layout(800.0, 600.0);
    let stack = doc.computed_font_family(input.0).expect("styled");
    assert!(stack.contains("Rinch Ink Test"), "got {stack:?}");
    assert_eq!(inkless_chars(&mut doc.font_cx, "Ax", &stack), vec![1..2]);
    // A text node answers its parent's.
    assert_eq!(
        doc.computed_font_family(text.0),
        doc.computed_font_family(span.0)
    );
}

/// The byte ranges of `text`'s clusters as parley shapes it under `stack`.
fn clusters(font_cx: &mut parley::FontContext, text: &str, stack: &str) -> Vec<Range<usize>> {
    use parley::style::StyleProperty;
    let family = rinch_dom::fonts::parley_text_family(font_cx, stack, text);
    let mut layout_cx: parley::LayoutContext<()> = parley::LayoutContext::new();
    let mut builder = layout_cx.ranged_builder(font_cx, text, 1.0, true);
    builder.push_default(StyleProperty::FontSize(16.0));
    family.push_to(&mut builder);
    let mut layout = builder.build(text);
    layout.break_all_lines(None);
    let mut out = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                out.extend(run.run().clusters().map(|c| c.text_range()));
            }
        }
    }
    out
}

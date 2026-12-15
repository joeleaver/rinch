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
//! transparent palette colour over a boxed outline), and COLRv1-only glyphs at
//! U+E003 (an opaque box over an empty base outline), U+E004 (the same over
//! a boxed one) and U+E005 (a 3 em square). "Rinch Ink Test Cbdt" and "Rinch
//! Ink Test Sbix" hold bitmap glyphs whose ink differs between strikes and
//! formats (U+E010 to U+E019, U+E020 to U+E023; the script lists each), and
//! glyphs on both sides of the least alpha that counts as ink (U+E006 to
//! U+E008, U+E018, U+E019). "Rinch Ink Test Ccmp" draws `a` + U+0301 as a
//! blank glyph and the accent, and `fi` as an inked ligature. "Rinch Ink
//! Test Vs" blanks a base with the glyph a shaper hides a default-ignorable
//! with (the `ignorables` tests), and "Rinch Ink Test Script" swaps a digit
//! for another glyph only when shaped as Arabic (#3157). The
//! emoji face is a one-glyph CBDT subset of Noto Color Emoji (U+1F600), and
//! "Rinch Colr Test" is the software COLR painter's fixture
//! (`assets/fonts/colr-test/make_colr_font.py`, #3151).
//!
//! A glyph is inked only if Vello and the software painter both draw ink,
//! each asked through its own code (`rinch_dom::ink::painters`; that it stays
//! their own code is guarded by `rinch_dom::ink::tests` and the vello fork's
//! `glyph_source::tests`). The software painter is compiled with the
//! `glyph-atlas` feature (on in the default features); where an answer
//! depends on it, the test states both ([`by_painters`]; for a colour-bitmap
//! face, which swash draws only as the software painter, `filter-raster`:
//! [`by_bitmap_painters`]), so a build without it (`--no-default-features`,
//! #3189) is held to its own answer.

// An expected answer is a list of byte ranges, often holding one range: the
// lint's reading of `vec![0..3]` as a mistaken `(0..3).collect()` does not
// apply.
#![expect(clippy::single_range_in_vec_init)]

mod ignorables;

use std::ops::Range;

use rinch_core::dom::{DomContent, DomLayout, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::ink::inkless_chars;

const INK: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTest.ttf");
const BOXED: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestBoxed.ttf");
const CBDT: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestCbdt.ttf");
const SBIX: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestSbix.ttf");
const EMOJI: &[u8] = include_bytes!("../../../assets/fonts/NotoColorEmoji-U1F600.ttf");
const COLR: &[u8] = include_bytes!("../../../assets/fonts/colr-test/RinchColrTest.ttf");
const CCMP: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestCcmp.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const VS: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestVs.ttf");
const SCRIPT: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestScript.ttf");

const STACK: &str = "'Rinch Ink Test'";
const CCMP_STACK: &str = "'Rinch Ink Test Ccmp'";
const BOXED_STACK: &str = "'Rinch Ink Test Boxed'";
const CBDT_STACK: &str = "'Rinch Ink Test Cbdt'";
const SBIX_STACK: &str = "'Rinch Ink Test Sbix'";
const COLR_STACK: &str = "'Rinch Colr Test'";

/// A document's kind of context (the system fonts, the generic repair, the
/// defaults) with the fixture faces registered by their own family names.
fn context() -> parley::FontContext {
    use parley::fontique::Blob;
    let mut font_cx = rinch_dom::fonts::new_font_context();
    for face in [INK, BOXED, CBDT, SBIX, EMOJI, COLR, CCMP, INTER, VS, SCRIPT] {
        let families = font_cx
            .collection
            .register_fonts(Blob::new(std::sync::Arc::new(face)), None);
        assert!(!families.is_empty(), "a fixture face did not register");
    }
    font_cx
}

/// The answer where the software painter is compiled (`glyph-atlas`), and
/// where it is not, as `rinch_dom::ink` documents that build: Vello's
/// verdict alone decides an outline or a bitmap, and no COLR glyph is
/// inked, as there is no software COLR painter to hold Vello's to.
fn by_painters<T>(with_software: T, vello_only: T) -> T {
    if cfg!(feature = "glyph-atlas") {
        with_software
    } else {
        vello_only
    }
}

/// [`by_painters`] for a face with colour bitmaps (CBDT, sbix): swash draws
/// such a face only as the software painter (`filter-raster`, on in the
/// default features). With the atlas alone the Vello painter draws it itself
/// (`GlyphAtlas::face_has_color`), so Vello's verdict alone decides
/// (`rinch_dom::ink::painters`, "The software painter").
fn by_bitmap_painters<T>(with_software: T, vello_only: T) -> T {
    if cfg!(feature = "filter-raster") {
        with_software
    } else {
        vello_only
    }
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
/// empty, and it is still reported. So is the base: a glyph the cluster
/// draws is blank, and which character it stands for no table says.
#[test]
fn a_blank_combining_mark_inside_an_inked_cluster_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "A\u{301}B", STACK),
        vec![0..1, 1..3],
        "the cluster holding the blank mark is reported, the letter after it not"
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

/// The fixture's `ccmp` swaps `a` for a blank glyph before U+0301, so
/// `a` + U+0301 draws only the (inked) accent, though `a`'s own cmap glyph is
/// a box: the cluster's shaped glyphs decide, and both characters are
/// reported. `e` + U+0301 draws both and is inked, and so is `a` alone.
#[test]
fn a_base_the_shaper_swaps_for_a_blank_glyph_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "a\u{301}e\u{301}a", CCMP_STACK),
        vec![0..1, 1..3]
    );
    assert_eq!(
        clusters(&mut font_cx, "a\u{301}e\u{301}a", CCMP_STACK),
        vec![0..3, 3..6, 6..7]
    );
}

/// A `liga` ligature whose glyph has ink (`fi` drawn as `f_i`, a box) is
/// inked, as are the characters of an ordinary base and mark. Inter
/// (decomposed `é`, `fi`, `office`, a base with two marks) answers alike.
#[test]
fn ligatures_and_marks_that_draw_ink_are_inked() {
    let mut font_cx = context();
    assert_eq!(
        ligature_starts(&mut font_cx, "fi", CCMP_STACK),
        vec![true, false],
        "the face forms its ligature"
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "fie\u{301}", CCMP_STACK),
        Vec::<Range<usize>>::new()
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "e\u{301}fiofficeE\u{301}\u{323}", "'Inter'"),
        Vec::<Range<usize>>::new()
    );
}

/// Faint is no ink (`rinch_dom::ink`, "Ink"): a pixel needs 32/255. A CBDT
/// PNG and a COLRv0 layer at 31/255 are reported, at 32/255 they are not; an
/// outline a third of a pixel on a side is reported at 16px.
#[test]
fn a_glyph_whose_ink_is_faint_is_reported() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E018}\u{E019}", CBDT_STACK),
        vec![0..3]
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E007}\u{E008}\u{E006}A", STACK),
        by_painters(vec![0..3, 6..9], vec![0..3, 3..6, 6..9]),
        "COLRv0 layers at 31/255 and 32/255, a third-of-a-pixel outline"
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
    assert_eq!(got, vec![0..4, 4..5, 5..7, 7..11, 12..13, 13..17]);
    let pieces: Vec<&str> = got.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(
        pieces,
        ["\u{1D159}", "A", "\u{301}", "\u{1D159}", " ", "\u{1D159}"]
    );
}

/// A COLR glyph is judged by its colour layers, not by the outline a
/// renderer does not draw: a box layer is ink, an empty layer and a layer in
/// a transparent palette colour are not (both over a boxed outline).
#[test]
fn a_colr_glyph_is_judged_by_its_layers() {
    assert_eq!(inkless("\u{E000}", STACK), by_painters(vec![], vec![0..3]));
    assert_eq!(inkless("\u{E001}", STACK), vec![0..3]);
    assert_eq!(inkless("\u{E002}", STACK), vec![0..3]);
}

/// A COLRv1-only glyph is drawn from its v1 paint by both painters (the
/// software painter through its COLR painter, #3151), whatever its base
/// outline: an opaque box is ink over an empty base outline and over a boxed
/// one. A COLRv0 glyph is drawn from its layers by both.
#[test]
fn a_colrv1_glyph_is_judged_by_its_paint_not_its_base_outline() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E003}", STACK),
        by_painters(vec![], vec![0..3]),
        "COLRv1 paint over an empty base outline"
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E004}", STACK),
        by_painters(vec![], vec![0..3]),
        "COLRv1 paint over a boxed base outline"
    );
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E000}", STACK),
        by_painters(vec![], vec![0..3]),
        "COLRv0 layer"
    );
}

/// A COLR glyph is ink only where the software COLR painter draws a pixel
/// and Vello can be held to that pixel (`rinch_dom::ink`, "Ink"; the COLR
/// fixture's script lists each glyph): a solid box (U+E100), COLRv0 layers
/// (U+E110), a sweep gradient (U+E107) and a blend mode (U+E10D) are ink
/// (Vello draws them to the spec since #3153, and is held to them since
/// #3565); a `clear` composite (U+E101), a collapsed transform (U+E103) and
/// a clip box that misses the clip glyph (U+E104) draw nothing; a sweep whose
/// angles coincide (U+E12F) is ink, as both painters draw it since #3593; and
/// a graph nested too deep for Vello's blend stack (U+E116) is not judged
/// inked.
#[test]
fn a_colr_glyph_is_ink_only_where_both_painters_are_held_to_it() {
    let text = "\u{E100}\u{E110}\u{E101}\u{E103}\u{E104}\u{E107}\u{E10D}\u{E12F}\u{E116}";
    assert_eq!(
        inkless(text, COLR_STACK),
        by_painters(
            vec![6..9, 9..12, 12..15, 24..27],
            vec![
                0..3,
                3..6,
                6..9,
                9..12,
                12..15,
                15..18,
                18..21,
                21..24,
                24..27
            ]
        )
    );
}

/// A COLR glyph is asked at a large size as well as the shaped one: U+E005,
/// a 3 em square, is past the software COLR painter's pixel cap at 512px,
/// where that painter draws nothing, so it is reported though it is ink at
/// 16px. A query cannot say it is ink at every size.
#[test]
fn a_colr_glyph_the_painter_refuses_at_a_large_size_is_reported() {
    assert_eq!(
        inkless("\u{E004}\u{E005}", STACK),
        by_painters(vec![3..6], vec![0..3, 3..6])
    );
}

/// The strike a painter draws a bitmap glyph from depends on the device size,
/// which a query does not know, so a glyph is inked only if every strike
/// holding it is: blank in one strike (U+E011 at 64 ppem) is blank. A bitmap
/// with no opaque pixel (U+E012) is blank in every one.
#[test]
fn a_cbdt_glyph_needs_ink_in_every_strike() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E010}\u{E011}\u{E012}", CBDT_STACK),
        vec![3..6, 6..9]
    );
}

/// A mask-format CBDT strike: Vello draws a bit-aligned mask in the text
/// colour, and the software painter rejects it and draws the outline. Ink in
/// the mask over an empty outline (U+E013) is blank there; over a boxed
/// outline (U+E014) both draw ink; an all-zero mask over a boxed outline
/// (U+E015) is blank in Vello. A byte-aligned mask (U+E016) Vello does not
/// draw at all, so the boxed outline the software painter draws does not
/// make it inked.
#[test]
fn a_mask_strike_is_judged_as_each_painter_draws_it() {
    // U+E017: a strike that claims 0 ppem, whose bitmap Vello scales by
    // `font_size / 0`: no ink Vello is held to, over the box the software
    // painter draws.
    assert_eq!(inkless("\u{E014}\u{E017}", CBDT_STACK), vec![3..6]);
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E013}\u{E014}\u{E015}\u{E016}", CBDT_STACK),
        // Without the software painter only Vello is asked, and it draws the
        // mask's ink over U+E013's empty outline.
        by_bitmap_painters(vec![0..3, 6..9, 9..12], vec![6..9, 9..12])
    );
}

/// An sbix `dupe` (U+E023) of a fully transparent PNG, over a boxed outline.
/// skrifa reads no bitmap for a `dupe`, so Vello draws the box; swash follows
/// the `dupe` to the transparent PNG, and the software painter draws nothing.
/// Blank in one painter is blank.
#[test]
fn an_sbix_dupe_of_a_blank_bitmap_is_reported_over_an_inked_outline() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E020}\u{E023}", SBIX_STACK),
        // Without the software painter only Vello's box is asked: ink.
        by_bitmap_painters(vec![3..6], vec![])
    );
}

/// `sbix`, as CBDT: every strike holding the glyph must have ink.
#[test]
fn an_sbix_glyph_needs_ink_in_every_strike() {
    let mut font_cx = context();
    assert_eq!(
        inkless_chars(&mut font_cx, "\u{E020}\u{E021}\u{E022}", SBIX_STACK),
        vec![3..6, 6..9]
    );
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
    shaped(font_cx, text, stack, |c| c.text_range())
}

/// Whether each of `text`'s clusters starts a ligature.
fn ligature_starts(font_cx: &mut parley::FontContext, text: &str, stack: &str) -> Vec<bool> {
    shaped(font_cx, text, stack, |c| c.is_ligature_start())
}

/// `f` of each of `text`'s clusters as parley shapes it under `stack`.
fn shaped<T>(
    font_cx: &mut parley::FontContext,
    text: &str,
    stack: &str,
    f: impl Fn(&parley::layout::Cluster<'_, ()>) -> T,
) -> Vec<T> {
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
                out.extend(run.run().clusters().map(|c| f(&c)));
            }
        }
    }
    out
}

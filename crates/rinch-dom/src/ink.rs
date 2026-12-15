//! Which characters of a text are drawn with no ink (#3148).
//!
//! An app that shows a value for a person to approve (a mail rule an agent
//! proposes, say) must refuse a value whose characters draw nothing, or text
//! can hide behind a run of blank glyphs. Unicode categories cannot answer
//! that: U+1D159 MUSICAL SYMBOL NULL NOTEHEAD is an ordinary symbol (`So`), yet
//! Noto Music and FreeSerif draw it as an empty glyph with an advance. Whether
//! a character draws ink depends on the face the text actually picks for it,
//! so [`inkless_chars`] shapes the text the way the documents do, in the
//! context it is given, and reads the ink of the glyphs it gets.
//!
//! # The face
//!
//! The text is shaped by parley, in `font_cx`, under the families
//! [`parley_text_family`](crate::fonts::parley_text_family) gives the stack:
//! the families every ranged layout rinch builds from a computed `font-family`
//! takes (stack finishing, the emoji stack of #1204), then parley's own
//! per-cluster face choice and fontique's script fallback. Nothing here picks
//! a face itself, so the answer cannot drift from what a document draws in the
//! same context. The shaping is `white-space: pre` on one line: the stack's
//! first face, at 16px, normal weight and style, no language.
//!
//! # The rule, per character
//!
//! A cluster can hold several characters (a base and its combining marks, an
//! emoji and its variation selector), and an inked base must not hide a blank
//! mark beside it, so the answer is **per character, not per cluster**.
//!
//! **The units judged.** A unit is one of parley's clusters (a ligature's
//! clusters together), or several where a hidden default-ignorable joins
//! them, and its glyphs are the ones the shaper drew for its characters **but
//! for the glyphs that stand in for the default-ignorables it hid**
//! (`ink/drawn.rs`). The shaper (harfrust, as HarfBuzz) hides a
//! default-ignorable that no lookup substituted by giving it the face's space
//! glyph at zero advance, and a face can give a base character that very
//! glyph (cmap14 mapping `a` + U+FE00 to it, a GSUB ligature of `b` + U+200D
//! into it), so no rule that reads the glyphs parley drew can tell which is
//! which. The run is shaped again by harfrust, with parley's inputs (its
//! script included, which the parley fork reports; `ink/drawn.rs`, "The
//! inputs"), and with `REMOVE_DEFAULT_IGNORABLES`, which deletes exactly the
//! glyphs it would have hidden and changes no other; the glyphs left are what
//! the characters drew. The same shaping without the flag must match what parley drew,
//! glyph for glyph, and each cluster with the flag must be whole clusters
//! without it less only space glyphs; where either fails, nothing is set
//! apart and every glyph parley drew counts, a stricter judgment, never a
//! looser one.
//!
//! - **A default-ignorable code point** (`Default_Ignorable_Code_Point`: the
//!   variation selectors, ZWJ and ZWNJ, U+200B, the bidi controls, U+2060,
//!   U+FEFF, the tags, ...) is inkless. The shaper hides one that no lookup
//!   substituted, whether or not the face maps it, and one that a lookup did
//!   substitute has no glyph of its own.
//! - **A unit drawing no glyph** draws nothing: every character in it is
//!   inkless.
//! - **A unit of one character that is not default-ignorable, whose
//!   default-ignorables (if any) were all hidden**, is judged by the glyphs
//!   left, every one of them that character's: inked if any has ink. That
//!   covers what a cmap does not say: a control character, a space the shaper
//!   synthesised, a character decomposed into several glyphs. Each hidden
//!   ignorable gave exactly one glyph, so the count of glyphs set apart
//!   equalling the count of ignorables means no ignorable's ink is among
//!   the glyphs left.
//! - **Any other character** (beside another character that is not
//!   default-ignorable, in a ligature, or beside an ignorable a lookup
//!   substituted) must pass two checks. Every glyph left in its unit must
//!   have ink; one blank glyph makes every character of the unit inkless,
//!   since which character it stands for is not known. A `ccmp` that swaps a
//!   base for a blank glyph before a mark is caught here (the unit draws only
//!   the mark), and so is a variation selector or a joiner a lookup turns,
//!   with its base, into a blank glyph. And the character's own glyph,
//!   through the cmap of the face chosen for its unit, must have ink; a
//!   character the face does not map is its `.notdef`.
//! - A character no unit holds (nothing drew it) is inkless.
//!
//! **Not caught: a ligature that draws ink, but none of one of its
//! characters** (`ab` drawn as a glyph showing only `a`). Each character's
//! cmap glyph has ink, and so does the ligature; which strokes stand for
//! which character no table says. The faces are the system's and the app's
//! own, so text typed into a field cannot add such a ligature, and the
//! standard ones (`fi`, `ffl`) draw every letter.
//!
//! # Ink
//!
//! A character is inked only if **every painter compiled into this build that
//! can draw its glyph draws ink**: Vello on a GPU window, and the software
//! painter (tiny-skia, its glyphs rasterised by the glyph atlas) on every
//! desktop build and inside a `filter` on either. The painters read
//! different sources of one glyph, so a glyph one of them draws blank is
//! blank, and a glyph a painter cannot be asked about, or that it could not
//! rasterise, is blank too: a false "inked" would let a caller show text
//! that hides, while a false "inkless" only refuses a value.
//!
//! Each painter is asked through its own code where it can be
//! (`ink/painters.rs`): Vello through the fork's `GlyphSources::get` and
//! `bitmap_image`, which its `DrawGlyphs::draw` calls to choose a glyph's
//! source (COLR, a bitmap strike, the outline) and decode a bitmap; the
//! software painter by rasterising the glyph through the glyph atlas's
//! `lookup`, the function both painters draw text masks from, and looking for
//! a pixel of coverage. The strike either takes depends on the size drawn at,
//! which a query does not know, so the glyph is asked at every size where
//! that choice changes, and blank at any of them is blank.
//!
//! What counts as ink: **a pixel of at least 1/8 opacity** (32 of 255,
//! `painters::MIN_INK_ALPHA`, one constant every check below reads). A glyph
//! that leaves only a fainter trace changes pixels yet shows a reader
//! nothing, so it is inkless.
//!
//! - the **outline** (Vello): a bounding box that can cover some pixel to
//!   that alpha at the size asked (skrifa, unhinted, at the run's variation
//!   coordinates); a box under a third of a pixel on both sides cannot. The
//!   box is an upper bound on the outline's coverage, not the coverage: an
//!   outline whose contours enclose no area, or too little, inside a large
//!   box passes it. With the `glyph-atlas` feature (on in `rinch`'s desktop
//!   and embed builds) the software painter's mask of the same outline is
//!   asked as well and decides; **without it, this bound is the only outline check, and
//!   such a glyph is reported inked**;
//! - a **bitmap** (Vello): a pixel of the image Vello decodes of at least
//!   that alpha, placed at a finite scale (a bitmap Vello does not decode
//!   draws nothing);
//! - a **COLR** glyph, v0 or v1: a pixel the software painter's COLR painter
//!   draws at that alpha (`paint::colr`; a layer's palette alpha times its
//!   paint's). Vello's COLR drawing is not modelled in general (it follows
//!   the spec since #3153, and Chrome's pixels since #3592); it counts only
//!   for a paint graph Vello can be held to the software painter's pixels
//!   for (`ink/colr.rs`, #3565: fills whose every brush reaches that alpha
//!   or none, clips, and composites in modes that keep ink, not too deeply
//!   nested), and any other COLR glyph is inkless;
//! - any **mask** the software painter rasterises: a pixel whose coverage or
//!   alpha reaches it.
//!
//! `.notdef` is no exception: an empty `.notdef` is inkless, a boxed one inked.

mod colr;
mod drawn;
mod painters;
mod readers;
#[cfg(all(test, feature = "filter-raster"))]
mod tests;

use std::ops::Range;

use skrifa::instance::LocationRef;
use skrifa::raw::types::F2Dot14;
use skrifa::{FontRef, GlyphId, MetadataProvider};

/// The byte ranges of the characters in `text` that, shaped in `font_cx`
/// under the CSS `stack` as an inline formatting context shapes it, are drawn
/// with no ink: one range per such character, in text order. See the
/// [module docs](self) for the face, the per-character rule, and what counts
/// as ink.
///
/// Whitespace is reported too (U+0020's glyph has no ink), as are control
/// characters and default-ignorable code points: which of them a value may
/// hold is the caller's choice.
pub fn inkless_chars(
    font_cx: &mut parley::FontContext,
    text: &str,
    stack: &str,
) -> Vec<Range<usize>> {
    use parley::style::StyleProperty;
    if text.is_empty() {
        return Vec::new();
    }
    let family = crate::fonts::parley_text_family(font_cx, stack, text);
    let mut layout_cx: parley::LayoutContext<()> = parley::LayoutContext::new();
    let mut builder = layout_cx.ranged_builder(font_cx, text, 1.0, true);
    builder.push_default(StyleProperty::FontSize(16.0));
    family.push_to(&mut builder);
    let mut layout = builder.build(text);
    layout.break_all_lines(None);

    let mut painters = painters::Painters::new();
    // Each character's verdict, at its first byte: `None` until a cluster
    // holds it.
    let mut inked: Vec<Option<bool>> = vec![None; text.len()];
    for line in layout.lines() {
        for item in line.items() {
            let parley::layout::PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let font = run.font();
            let Ok(font_ref) = FontRef::from_index(font.data.as_ref(), font.index) else {
                // A face skrifa cannot read is one no painter can draw.
                continue;
            };
            let raw_coords: &[i16] = bytemuck::cast_slice(run.normalized_coords());
            let coords: Vec<F2Dot14> = raw_coords.iter().map(|c| F2Dot14::from_bits(*c)).collect();
            let face = Face {
                font: font_ref,
                location: LocationRef::new(&coords),
                data: font,
                coords: raw_coords,
            };
            let space = face.font.charmap().map(' ').map(|g| g.to_u32());
            for unit in drawn::units(text, run, space) {
                judge(text, &unit, &face, &mut painters, &mut inked);
            }
        }
    }
    text.char_indices()
        .filter(|(i, _)| inked[*i] != Some(true))
        .map(|(i, ch)| i..i + ch.len_utf8())
        .collect()
}

/// Record the verdict of each character of `unit` (the module docs, "The
/// rule, per character").
fn judge(
    text: &str,
    unit: &drawn::Unit,
    face: &Face<'_>,
    painters: &mut painters::Painters,
    inked: &mut [Option<bool>],
) {
    let Some(chars) = text.get(unit.range.clone()) else {
        return;
    };
    let ignorables = chars.chars().filter(|c| is_default_ignorable(*c)).count();
    let others = chars.chars().count() - ignorables;
    // Every glyph left is one character's when the unit holds one character
    // that is not default-ignorable and each ignorable's glyph was set apart.
    let one_character = others == 1 && ignorables == unit.hidden;
    let mut drawn_inked = !unit.glyphs.is_empty();
    if drawn_inked {
        let mut any = false;
        for glyph in &unit.glyphs {
            let ink = painters.glyph_has_ink(face, GlyphId::new(*glyph));
            any |= ink;
            if !ink && !one_character {
                drawn_inked = false;
                break;
            }
        }
        drawn_inked &= any;
    }
    for (offset, ch) in chars.char_indices() {
        let verdict = !is_default_ignorable(ch)
            && drawn_inked
            && (one_character || painters.glyph_has_ink(face, face.glyph_for(ch)));
        inked[unit.range.start + offset] = Some(verdict);
    }
}

/// Whether `ch` has `Default_Ignorable_Code_Point`.
fn is_default_ignorable(ch: char) -> bool {
    use icu_properties::CodePointSetData;
    use icu_properties::props::DefaultIgnorableCodePoint;
    CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(ch)
}

/// One face of a run, at the run's variation coordinates.
struct Face<'a> {
    /// The face, as skrifa (and Vello) read it.
    font: FontRef<'a>,
    /// The run's variation coordinates, as skrifa takes them.
    location: LocationRef<'a>,
    /// The face, as a painter is handed it (read by the swash check, so
    /// only with `glyph-atlas`).
    #[cfg_attr(not(feature = "glyph-atlas"), allow(dead_code))]
    data: &'a parley::FontData,
    /// The run's variation coordinates, as a painter is handed them.
    #[cfg_attr(not(feature = "glyph-atlas"), allow(dead_code))]
    coords: &'a [i16],
}

impl Face<'_> {
    /// `ch`'s glyph through this face's cmap; `.notdef` where it has none.
    fn glyph_for(&self, ch: char) -> GlyphId {
        self.font.charmap().map(ch).unwrap_or(GlyphId::NOTDEF)
    }
}

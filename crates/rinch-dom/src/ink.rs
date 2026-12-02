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
//! mark beside it, so the answer is per character:
//!
//! - **A default-ignorable code point** (`Default_Ignorable_Code_Point`: the
//!   variation selectors, ZWJ and ZWNJ, U+200B, the bidi controls, U+2060,
//!   U+FEFF, the tags, ...) is inkless. The shaper (harfrust, as HarfBuzz)
//!   hides one that no lookup substituted, whether or not the face maps it, and
//!   one that a lookup did substitute has no glyph of its own.
//! - **A cluster of one character, not part of a ligature**, is judged by the
//!   glyphs the shaper actually gave it: inked if any of them has ink. That
//!   covers what a cmap does not say: a control character, a space the shaper
//!   synthesised, a character decomposed into several glyphs.
//! - **Any other character** (in a cluster of several, or in a ligature) is
//!   looked up through the cmap of the face chosen for its cluster, and that
//!   glyph's ink decides; a character the face does not map is its `.notdef`.
//! - A character no cluster holds (nothing drew it) is inkless.
//!
//! # Ink
//!
//! A character is inked only if **every painter compiled into this build that
//! can draw its glyph draws ink**: Vello on a GPU window, and the software
//! painter (tiny-skia, its glyphs rasterised by swash) on every desktop build
//! and inside a `filter` on either. The painters read different sources of
//! one glyph, so a glyph one of them draws blank is blank. What each painter
//! draws a glyph from, and the rule built on it, is in `ink/painters.rs`: a COLR
//! glyph, a bitmap strike, or the outline, with the facts about each painter
//! that decide which (swash reads COLRv0 only; the strike depends on the size
//! drawn at, which a query does not know; a mask strike is drawn by Vello and
//! not by swash).
//!
//! What counts as ink in each source (`ink/readers.rs`):
//!
//! - a **COLR** glyph: some fill that is not fully transparent (its brush
//!   alpha and its `CPAL` colour's alpha, the text colour counting as opaque)
//!   inside clips that are all non-empty (a clip glyph's outline box, a clip
//!   box);
//! - a **bitmap**: non-zero size and a pixel that is not fully transparent
//!   (a PNG that does not decode has none);
//! - the **outline**: a bounding box of non-zero width and height (skrifa,
//!   unhinted, at the run's variation coordinates).
//!
//! `.notdef` is no exception: an empty `.notdef` is inkless, a boxed one inked.

mod painters;
mod readers;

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
            let coords: &[i16] = bytemuck::cast_slice(run.normalized_coords());
            let coords: Vec<F2Dot14> = coords.iter().map(|c| F2Dot14::from_bits(*c)).collect();
            let face = Face::new(font_ref, &coords);
            for cluster in run.clusters() {
                let range = cluster.text_range();
                let Some(chars) = text.get(range.clone()) else {
                    continue;
                };
                let single = chars.chars().nth(1).is_none()
                    && !cluster.is_ligature_start()
                    && !cluster.is_ligature_continuation();
                for (offset, ch) in chars.char_indices() {
                    let verdict = if is_default_ignorable(ch) {
                        false
                    } else if single {
                        cluster
                            .glyphs()
                            .any(|g| face.glyph_has_ink(GlyphId::new(g.id)))
                    } else {
                        face.glyph_has_ink(face.glyph_for(ch))
                    };
                    inked[range.start + offset] = Some(verdict);
                }
            }
        }
    }
    text.char_indices()
        .filter(|(i, _)| inked[*i] != Some(true))
        .map(|(i, ch)| i..i + ch.len_utf8())
        .collect()
}

/// Whether `ch` has `Default_Ignorable_Code_Point`.
fn is_default_ignorable(ch: char) -> bool {
    use icu_properties::CodePointSetData;
    use icu_properties::props::DefaultIgnorableCodePoint;
    CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(ch)
}

/// One face of a run, at the run's variation coordinates.
struct Face<'a> {
    font: FontRef<'a>,
    location: LocationRef<'a>,
}

impl<'a> Face<'a> {
    fn new(font: FontRef<'a>, coords: &'a [F2Dot14]) -> Self {
        Self {
            font,
            location: LocationRef::new(coords),
        }
    }

    /// `ch`'s glyph through this face's cmap; `.notdef` where it has none.
    fn glyph_for(&self, ch: char) -> GlyphId {
        self.font.charmap().map(ch).unwrap_or(GlyphId::NOTDEF)
    }

    /// Whether every painter that can draw `glyph` draws it with ink
    /// (`ink/painters.rs`).
    fn glyph_has_ink(&self, glyph: GlyphId) -> bool {
        painters::glyph_has_ink(self, glyph)
    }
}

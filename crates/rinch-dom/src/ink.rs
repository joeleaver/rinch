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
//! A glyph has ink when the source a renderer draws it from has content, in
//! the order the painters prefer them:
//!
//! 1. a **COLR** glyph (v1, else v0): some fill that is not fully transparent
//!    (its brush alpha and its `CPAL` colour's alpha, the text colour counting
//!    as opaque) inside clips that are all non-empty (a clip glyph's outline
//!    box, a clip box);
//! 2. else a colour **bitmap** (`sbix`, else `CBDT`/`CBLC`) in any strike:
//!    non-zero size and a pixel that is not fully transparent;
//! 3. else the **outline**: a bounding box of non-zero width and height
//!    (skrifa, unhinted, at the run's variation coordinates).
//!
//! `.notdef` is no exception: an empty `.notdef` is inkless, a boxed one inked.

use std::ops::Range;

use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapGlyph, BitmapStrikes};
use skrifa::color::{Brush, ColorPainter, ColorStop, CompositeMode, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::{BoundingBox, F2Dot14};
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

    /// Whether `glyph` is drawn with ink: its colour glyph, else its colour
    /// bitmap, else its outline (the module docs, "Ink").
    fn glyph_has_ink(&self, glyph: GlyphId) -> bool {
        if let Some(color) = self.font.color_glyphs().get(glyph) {
            let mut painter = InkPainter::new(self);
            return color.paint(self.location, &mut painter).is_ok() && painter.ink;
        }
        if let Some(ink) = self.bitmap_ink(glyph) {
            return ink;
        }
        self.outline_has_ink(glyph)
    }

    /// `Some(ink)` when a colour bitmap strike (`sbix`, else `CBDT`) holds
    /// `glyph`; `None` when none does, and the outline decides.
    fn bitmap_ink(&self, glyph: GlyphId) -> Option<bool> {
        for format in [BitmapFormat::Sbix, BitmapFormat::Cbdt] {
            let Some(strikes) = BitmapStrikes::with_format(&self.font, format) else {
                continue;
            };
            let mut held = false;
            for strike in strikes.iter() {
                if let Some(bitmap) = strike.get(glyph) {
                    held = true;
                    if bitmap_has_ink(&bitmap) {
                        return Some(true);
                    }
                }
            }
            if held {
                return Some(false);
            }
        }
        None
    }

    /// Whether `glyph`'s outline has a bounding box of non-zero width and
    /// height.
    fn outline_has_ink(&self, glyph: GlyphId) -> bool {
        let Some(outline) = self.font.outline_glyphs().get(glyph) else {
            return false;
        };
        let mut pen = BoundsPen::default();
        outline
            .draw(
                DrawSettings::unhinted(Size::unscaled(), self.location),
                &mut pen,
            )
            .is_ok()
            && pen.has_area()
    }

    /// The alpha (0 to 1) of palette entry `index` in the face's first
    /// palette; the text colour (`0xFFFF`) and a face without one are opaque.
    fn palette_alpha(&self, index: u16) -> f32 {
        if index == 0xFFFF {
            return 1.0;
        }
        self.font
            .color_palettes()
            .get(0)
            .and_then(|palette| palette.colors().get(usize::from(index)).copied())
            .map_or(1.0, |color| f32::from(color.alpha) / 255.0)
    }
}

/// Whether a colour bitmap has a pixel that is not fully transparent. A PNG is
/// decoded to look; one that cannot be decoded draws nothing.
fn bitmap_has_ink(bitmap: &BitmapGlyph<'_>) -> bool {
    if bitmap.width == 0 || bitmap.height == 0 {
        return false;
    }
    match &bitmap.data {
        BitmapData::Png(data) => image::load_from_memory_with_format(data, image::ImageFormat::Png)
            .is_ok_and(|img| img.to_rgba8().pixels().any(|p| p.0[3] != 0)),
        // Premultiplied BGRA: the fourth byte of each pixel.
        BitmapData::Bgra(data) => data.as_chunks::<4>().0.iter().any(|px| px[3] != 0),
        BitmapData::Mask(mask) => mask
            .decode(bitmap.width, bitmap.height)
            .is_ok_and(|alpha| alpha.iter().any(|a| *a != 0)),
    }
}

/// The box around every point an outline draws, control points included.
#[derive(Default)]
struct BoundsPen {
    bounds: Option<(f32, f32, f32, f32)>,
}

impl BoundsPen {
    fn point(&mut self, x: f32, y: f32) {
        self.bounds = Some(match self.bounds {
            None => (x, y, x, y),
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
        });
    }

    fn has_area(&self) -> bool {
        self.bounds
            .is_some_and(|(x0, y0, x1, y1)| x1 > x0 && y1 > y0)
    }
}

impl OutlinePen for BoundsPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.point(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.point(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.point(cx0, cy0);
        self.point(x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.point(cx0, cy0);
        self.point(cx1, cy1);
        self.point(x, y);
    }
    fn close(&mut self) {}
}

/// Paints a COLR glyph into nothing, noting whether any fill would be seen:
/// one that is not fully transparent, inside clips that all have area.
struct InkPainter<'f, 'a> {
    face: &'f Face<'a>,
    /// For each clip pushed and not yet popped, whether it has area.
    clips: Vec<bool>,
    ink: bool,
}

impl<'f, 'a> InkPainter<'f, 'a> {
    fn new(face: &'f Face<'a>) -> Self {
        Self {
            face,
            clips: Vec::new(),
            ink: false,
        }
    }

    fn stops_visible(&self, stops: &[ColorStop]) -> bool {
        stops
            .iter()
            .any(|s| s.alpha * self.face.palette_alpha(s.palette_index) > 0.0)
    }

    fn brush_visible(&self, brush: &Brush<'_>) -> bool {
        match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => *alpha * self.face.palette_alpha(*palette_index) > 0.0,
            Brush::LinearGradient { color_stops, .. }
            | Brush::RadialGradient { color_stops, .. }
            | Brush::SweepGradient { color_stops, .. } => self.stops_visible(color_stops),
        }
    }
}

impl ColorPainter for InkPainter<'_, '_> {
    fn push_transform(&mut self, _transform: Transform) {}
    fn pop_transform(&mut self) {}
    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let area = self.face.outline_has_ink(glyph_id);
        self.clips.push(area);
    }
    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        self.clips
            .push(clip_box.x_max > clip_box.x_min && clip_box.y_max > clip_box.y_min);
    }
    fn pop_clip(&mut self) {
        self.clips.pop();
    }
    fn fill(&mut self, brush: Brush<'_>) {
        if self.clips.iter().all(|c| *c) && self.brush_visible(&brush) {
            self.ink = true;
        }
    }
    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

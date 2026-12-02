//! The software painter's ink: masks rasterised through the glyph atlas's
//! own `lookup` (the parent module's docs, "The software painter").

use std::ops::Range;

use skrifa::{GlyphId, MetadataProvider};

use super::{Face, MIN_INK_ALPHA};
use crate::paint::glyph_atlas::{
    AtlasStats, GlyphAtlas, GlyphMask, Looked, MaskKind, RunSpec, SUBPIXEL_BUCKETS,
};

/// The software painter's rasteriser, asked through an atlas of the query's
/// own (never a painter's: a query must not evict or count in a frame's).
pub(super) struct Software {
    atlas: GlyphAtlas,
    /// The lookups' counts; the guard test reads the misses to see that the
    /// query rasterised through [`GlyphAtlas::lookup`].
    pub(super) stats: AtlasStats,
}

/// What `lookup` handed back for a set of masks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    /// Every mask has ink, and is a coverage mask (an outline).
    Coverage,
    /// Every mask has ink, and is a colour mask (a COLR glyph or a colour
    /// strike's bitmap).
    Colour,
    /// Some mask has no pixel of ink ([`Looked::Empty`], or a mask whose
    /// every pixel is under [`MIN_INK_ALPHA`]).
    Blank,
    /// The atlas could not rasterise some glyph ([`Looked::Failed`]), or
    /// could not read the face.
    Failed,
}

impl Outcome {
    fn inked(self) -> bool {
        matches!(self, Outcome::Coverage | Outcome::Colour)
    }
}

impl Software {
    pub(super) fn new() -> Self {
        Self {
            atlas: GlyphAtlas::default(),
            stats: AtlasStats::default(),
        }
    }

    /// Whether swash draws this face's glyphs in this build: always with the
    /// software painter (`filter-raster`); with the atlas alone, where the
    /// Vello painter does not leave the face to Vello.
    pub(super) fn draws(&mut self, face: &Face<'_>) -> bool {
        cfg!(feature = "filter-raster") || !self.atlas.face_has_color(face.data)
    }

    /// Whether every mask `lookup` rasterises for `glyph` at `sizes`, in
    /// every variant `rasterise` draws differently (the parent module's
    /// docs), has a pixel of ink.
    pub(super) fn draws_ink(&mut self, face: &Face<'_>, glyph: GlyphId, sizes: &[f32]) -> bool {
        let colr = face.font.color_glyphs().get(glyph).is_some();
        sizes
            .iter()
            .all(|&size| self.draws_ink_at(face, glyph, size, colr))
    }

    fn draws_ink_at(&mut self, face: &Face<'_>, glyph: GlyphId, size: f32, colr: bool) -> bool {
        let rest = 1..SUBPIXEL_BUCKETS;
        match self.lookup(face, glyph, size, true, 0..1) {
            // A colour strike's bitmap (a colour mask, not a COLR glyph):
            // `color_bitmap_glyph` takes the size alone, so every hinting and
            // sub-pixel variant is this one.
            Outcome::Colour if !colr => true,
            // A COLR glyph: drawn at each sub-pixel offset, never hinted.
            Outcome::Colour => self.lookup(face, glyph, size, true, rest).inked(),
            Outcome::Coverage => {
                self.lookup(face, glyph, size, true, rest).inked()
                    && self
                        .lookup(face, glyph, size, false, 0..SUBPIXEL_BUCKETS)
                        .inked()
            }
            // No ink, or no answer: either way not inked (the parent
            // module's docs: "could not rasterise" is never "inked").
            Outcome::Blank | Outcome::Failed => false,
        }
    }

    /// Rasterise `glyph` at `size` and the sub-pixel `buckets` through
    /// [`GlyphAtlas::lookup`], and say what the masks are.
    fn lookup(
        &mut self,
        face: &Face<'_>,
        glyph: GlyphId,
        size: f32,
        hint: bool,
        buckets: Range<u8>,
    ) -> Outcome {
        let keys: Vec<(u32, u8)> = buckets.map(|bucket| (glyph.to_u32(), bucket)).collect();
        let spec = RunSpec {
            font: face.data,
            size,
            hint,
            embolden: 0.0,
            synthetic_bold: 0.0,
            skew: 0.0,
            coords: face.coords,
            lcd: None,
            // Opaque black: the text colour changes a COLR glyph's colours,
            // not its alpha.
            foreground: [0, 0, 0],
        };
        let mut outcome: Option<Outcome> = None;
        let read = self
            .atlas
            .lookup(&spec, &keys, false, &mut self.stats, |_, looked| {
                let this = match looked {
                    Looked::Mask(mask) if !mask_has_ink(mask) => Outcome::Blank,
                    Looked::Mask(mask) => match mask.kind {
                        MaskKind::Color { .. } => Outcome::Colour,
                        MaskKind::Coverage | MaskKind::Subpixel => Outcome::Coverage,
                    },
                    Looked::Empty => Outcome::Blank,
                    // Swash failed, or the COLR painter refused the raster
                    // (`Colr::OverLimit`): this painter draws nothing for it,
                    // and the query cannot say it draws ink.
                    Looked::Failed => Outcome::Failed,
                };
                outcome = Some(match (outcome, this) {
                    (None, this) => this,
                    (Some(Outcome::Failed), _) | (_, Outcome::Failed) => Outcome::Failed,
                    (Some(Outcome::Blank), _) | (_, Outcome::Blank) => Outcome::Blank,
                    (Some(before), this) if before == this => this,
                    // Masks of both kinds for one glyph and size: not the
                    // atlas's way; judged as a failure, not as ink.
                    (Some(_), _) => Outcome::Failed,
                });
            });
        if !read {
            return Outcome::Failed;
        }
        outcome.unwrap_or(Outcome::Failed)
    }

    /// What the atlas hands a painter for `glyph` at `size`, hinted, at
    /// sub-pixel position 0.
    #[cfg(all(test, feature = "filter-raster"))]
    pub(super) fn outcome(&mut self, face: &Face<'_>, glyph: GlyphId, size: f32) -> Outcome {
        self.lookup(face, glyph, size, true, 0..1)
    }
}

/// Whether a mask has a pixel of ink: a coverage byte, or a colour pixel's
/// alpha, of at least [`MIN_INK_ALPHA`]. A coverage mask is drawn in the
/// text colour (taken as opaque), so its coverage is the drawn pixel's
/// alpha; a colour mask's alpha is the pixel's own. (The query asks for
/// grey masks; a subpixel mask's bytes are each channel's coverage.)
fn mask_has_ink(mask: &GlyphMask) -> bool {
    match mask.kind {
        MaskKind::Coverage | MaskKind::Subpixel => mask.data.iter().any(|c| *c >= MIN_INK_ALPHA),
        MaskKind::Color { .. } => mask
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] >= MIN_INK_ALPHA),
    }
}

/// The ppem of every colour strike swash reads in the face (`sbix`, else
/// `CBDT`): where the atlas's choice of strike changes.
pub(super) fn strike_sizes(face: &Face<'_>) -> Vec<f32> {
    let data: &[u8] = face.data.data.as_ref();
    swash::FontRef::from_index(data, face.data.index as usize)
        .map(|font| font.color_strikes().map(|s| f32::from(s.ppem())).collect())
        .unwrap_or_default()
}

//! Whether the painters draw a glyph with ink, asked of the painters' own
//! code (#3148).
//!
//! **A glyph is inked only if every painter compiled into this build that
//! can draw it draws ink.** Nothing here models a painter: each is asked
//! through the function it draws with, so a change to a painter changes the
//! answer with it.
//!
//! # Vello (`paint::vello_painter`, always compiled)
//!
//! `DrawGlyphs::draw` (the pinned vello fork) takes each glyph from the
//! source [`vello::GlyphSources::get`] names for the run's font size: its
//! COLR glyph, a bitmap strike's glyph, or its outline; a bitmap is drawn as
//! the image [`vello::bitmap_image`] decodes, and not at all where that gives
//! none. `draw` calls both, and so does this module. What it measures on the
//! source is in `ink/readers.rs` (a COLR paint's visible fills, the outline's
//! box) and [`image_has_ink`] (a pixel that is not fully transparent).
//!
//! With the `glyph-atlas` feature the Vello painter draws a face without
//! colour tables from the glyph atlas instead (swash, below), and still
//! through `draw` where the atlas declines a run (too big, a gradient brush,
//! a faux italic, a size animating). So Vello's own source is judged for
//! every face, and the atlas's too where it can take the face.
//!
//! # The software painter (`glyph-atlas`: swash)
//!
//! Every glyph the tiny-skia painter draws, and every one the Vello painter
//! takes from the atlas, is a mask [`GlyphAtlas::lookup`] rasterised (its
//! `rasterise`: a COLRv0 glyph, else a colour strike's bitmap, else the
//! outline). This module rasterises the glyph through that same `lookup`,
//! into an atlas of its own, and the glyph has ink there if a mask has a
//! pixel of non-zero coverage (or alpha, for a colour mask). Swash draws a
//! face when the software painter is compiled (`filter-raster`, every desktop
//! build), or when only the atlas is and [`GlyphAtlas::face_has_color`] (the
//! Vello painter's own test) leaves the face to it.
//!
//! # The sizes
//!
//! Which strike each painter takes depends on the size it draws at (Vello:
//! the run's font size; the software painter: the device size), which a
//! query does not know. Both choices change only at a strike's ppem
//! (`BitmapStrikes::glyph_for_size` and the atlas's `pick_strike` compare the
//! size with strike ppems and nothing else), so the glyph is asked at every
//! ppem of a strike either painter reads (and each bitmap's own `ppem_y`),
//! one above the largest, and at 16px, the size the text is shaped at. A
//! glyph that draws blank at any of them is blank: at those sizes, and at
//! every size that takes the same strike.
//!
//! The software painter is asked at each of those sizes hinted and
//! unhinted (the thread's policy decides which a frame uses), at every
//! sub-pixel position ([`SUBPIXEL_BUCKETS`]), with no stem darkening, faux
//! bold or faux italic (each only adds ink or moves it) and in grey, not
//! subpixel, masks.

use skrifa::{GlyphId, MetadataProvider};

use super::Face;

/// The size the text is shaped at, and the outline's representative size.
const SHAPED_SIZE: f32 = 16.0;

/// The painters this build draws with, and what a query keeps between
/// glyphs: the software painter's scratch atlas.
pub(super) struct Painters {
    #[cfg(feature = "glyph-atlas")]
    software: software::Software,
}

impl Painters {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(feature = "glyph-atlas")]
            software: software::Software::new(),
        }
    }

    /// Whether every painter that can draw `glyph` in this build draws it
    /// with ink (the module docs).
    pub(super) fn glyph_has_ink(&mut self, face: &Face<'_>, glyph: GlyphId) -> bool {
        let sizes = self.sizes(face, glyph);
        if !vello_draws_ink(face, glyph, &sizes) {
            return false;
        }
        #[cfg(feature = "glyph-atlas")]
        if self.software.draws(face) && !self.software.draws_ink(face, glyph, &sizes) {
            return false;
        }
        true
    }

    /// The sizes `glyph` is asked at (the module docs, "The sizes").
    fn sizes(&mut self, face: &Face<'_>, glyph: GlyphId) -> Vec<f32> {
        let mut sizes = vec![SHAPED_SIZE];
        for strike in face.font.bitmap_strikes().iter() {
            sizes.push(strike.ppem());
            if let Some(bitmap) = strike.get(glyph) {
                sizes.push(bitmap.ppem_y);
            }
        }
        #[cfg(feature = "glyph-atlas")]
        sizes.extend(software::strike_sizes(face));
        let largest = sizes.iter().copied().fold(SHAPED_SIZE, f32::max);
        if largest > SHAPED_SIZE {
            sizes.push(largest + 1.0);
        }
        sizes.retain(|s| s.is_finite() && *s > 0.0);
        sizes.sort_by(f32::total_cmp);
        sizes.dedup();
        sizes
    }
}

/// Whether Vello draws `glyph` with ink at every one of `sizes`, from the
/// source its `DrawGlyphs::draw` takes.
fn vello_draws_ink(face: &Face<'_>, glyph: GlyphId, sizes: &[f32]) -> bool {
    use vello::GlyphSource;
    let sources = vello::GlyphSources::new(&face.font);
    sizes.iter().all(|size| match sources.get(glyph, *size) {
        GlyphSource::Outline => face.outline_has_ink(glyph),
        GlyphSource::Colr(color) => face.color_glyph_has_ink(&color),
        GlyphSource::Bitmap(bitmap) => {
            vello::bitmap_image(&bitmap).is_some_and(|image| image_has_ink(&image))
        }
    })
}

/// Whether an RGBA8 image (as [`vello::bitmap_image`] gives one) has a pixel
/// that is not fully transparent.
fn image_has_ink(image: &vello::peniko::ImageData) -> bool {
    image.width > 0
        && image.height > 0
        && image
            .data
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] != 0)
}

#[cfg(feature = "glyph-atlas")]
mod software {
    use skrifa::GlyphId;

    use super::Face;
    use crate::paint::glyph_atlas::{
        AtlasStats, GlyphAtlas, GlyphMask, MaskKind, RunSpec, SUBPIXEL_BUCKETS,
    };

    /// The software painter's rasteriser, asked through an atlas of the
    /// query's own (never a painter's: a query must not evict or count in a
    /// frame's).
    pub(super) struct Software {
        atlas: GlyphAtlas,
        /// The lookups' counts; the guard test reads the misses to see that
        /// the query rasterised through [`GlyphAtlas::lookup`].
        pub(super) stats: AtlasStats,
    }

    impl Software {
        pub(super) fn new() -> Self {
            Self {
                atlas: GlyphAtlas::default(),
                stats: AtlasStats::default(),
            }
        }

        /// Whether swash draws this face's glyphs in this build: always with
        /// the software painter (`filter-raster`); with the atlas alone, where
        /// the Vello painter does not leave the face to Vello.
        pub(super) fn draws(&mut self, face: &Face<'_>) -> bool {
            cfg!(feature = "filter-raster") || !self.atlas.face_has_color(face.data)
        }

        /// Whether every mask `lookup` rasterises for `glyph` at `sizes`,
        /// hinted and not, at every sub-pixel position, has a pixel of ink. A
        /// face swash cannot read draws nothing.
        pub(super) fn draws_ink(&mut self, face: &Face<'_>, glyph: GlyphId, sizes: &[f32]) -> bool {
            let keys: Vec<(u32, u8)> = (0..SUBPIXEL_BUCKETS)
                .map(|bucket| (glyph.to_u32(), bucket))
                .collect();
            for &size in sizes {
                for hint in [true, false] {
                    let spec = RunSpec {
                        font: face.data,
                        size,
                        hint,
                        embolden: 0.0,
                        synthetic_bold: 0.0,
                        skew: 0.0,
                        coords: face.coords,
                        lcd: None,
                        foreground: [0, 0, 0],
                    };
                    let mut inked = true;
                    let read =
                        self.atlas
                            .lookup(&spec, &keys, false, &mut self.stats, |_, looked| {
                                inked &= looked.mask().is_some_and(mask_has_ink);
                            });
                    if !read || !inked {
                        return false;
                    }
                }
            }
            true
        }
    }

    /// Whether a mask covers any pixel: a coverage byte, or a colour pixel's
    /// alpha, that is not zero.
    fn mask_has_ink(mask: &GlyphMask) -> bool {
        match mask.kind {
            MaskKind::Coverage | MaskKind::Subpixel => mask.data.iter().any(|c| *c != 0),
            MaskKind::Color { .. } => mask.data.as_chunks::<4>().0.iter().any(|px| px[3] != 0),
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
}

#[cfg(all(test, feature = "filter-raster"))]
impl Painters {
    /// The atlas misses the software check has rasterised so far.
    pub(super) fn software_misses(&self) -> u64 {
        self.software.stats.misses
    }

    /// The software painter's verdict alone, at one size.
    pub(super) fn software_draws_ink(
        &mut self,
        face: &Face<'_>,
        glyph: GlyphId,
        size: f32,
    ) -> bool {
        self.software.draws_ink(face, glyph, &[size])
    }
}

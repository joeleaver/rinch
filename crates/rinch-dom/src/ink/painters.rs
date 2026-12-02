//! Whether the painters draw a glyph with ink, asked of the painters' own
//! code where it can be (#3148).
//!
//! **A glyph is inked only if every painter compiled into this build that
//! can draw it draws ink.** Each verdict below can only take ink away from
//! another: a painter that cannot be asked, or a glyph one cannot judge,
//! leaves the glyph inkless, never inked.
//!
//! # Vello (`paint::vello_painter`, always compiled)
//!
//! `DrawGlyphs::draw` (the pinned vello fork) takes each glyph from the
//! source [`vello::GlyphSources::get`] names for the run's font size: its
//! COLR glyph, a bitmap strike's glyph, or its outline; a bitmap is drawn as
//! the image [`vello::bitmap_image`] decodes, and not at all where that gives
//! none. `draw` calls both, and so does this module.
//!
//! A pixel is ink only at [`MIN_INK_ALPHA`] or more, in every check below.
//!
//! - **Outline:** a bounding box that can cover some pixel to that alpha at
//!   the size asked (skrifa, unhinted, at the run's variation coordinates;
//!   `ink/readers.rs`). The box bounds what an area-coverage rasteriser
//!   draws; the pixels themselves are the software painter's to show.
//! - **Bitmap:** a pixel of the decoded image of at least that alpha
//!   ([`image_has_ink`]), placed by a finite transform: a strike that claims
//!   0 ppem has Vello scale the image by `font_size / 0`, and a face whose
//!   `head` gives 0 units per em has it offset by an infinite amount, so
//!   neither is held to have ink.
//! - **COLR:** not read from the table. Vello's COLR drawing is not the
//!   spec's (#3153), and this module does not model it. A COLR glyph is
//!   inked under Vello only if the software painter draws it with ink
//!   (below; it is asked whether or not it draws the face in this build,
//!   and without the `glyph-atlas` feature there is no software painter to
//!   ask, so no COLR glyph is inked) **and** [`super::colr`] vouches that
//!   Vello inks every pixel the software painter inks for that graph.
//!
//! With the `glyph-atlas` feature the Vello painter draws a face without
//! colour tables from the glyph atlas instead (swash, below), and still
//! through `draw` where the atlas declines a run (too big, a gradient brush,
//! a faux italic, a size animating). So Vello's own source is judged for
//! every face, and the atlas's too where it can take the face.
//!
//! # The software painter (`glyph-atlas`: swash, and `paint::colr`)
//!
//! Every glyph the tiny-skia painter draws, and every one the Vello painter
//! takes from the atlas, is a mask [`GlyphAtlas::lookup`] rasterised (its
//! `rasterise`: a COLR glyph through `paint::colr`, else a colour strike's
//! bitmap, else the outline). This module rasterises the glyph through that
//! same `lookup`, into an atlas of its own, and the glyph has ink there if
//! every mask has a pixel whose coverage (or alpha, for a colour mask)
//! reaches [`MIN_INK_ALPHA`].
//! A glyph the atlas could not rasterise ([`Looked::Failed`]: swash failed,
//! or the COLR painter refused a raster past its pixel cap or byte budget)
//! is one this module cannot judge, and so is inkless: a caller that refuses
//! inkless characters refuses it.
//!
//! Swash draws a face when the software painter is compiled
//! (`filter-raster`, every desktop build), or when only the atlas is and
//! [`GlyphAtlas::face_has_color`] (the Vello painter's own test) leaves the
//! face to it.
//!
//! # The sizes
//!
//! A query does not know the size the text will be drawn at (Vello: the
//! run's font size; the software painter: the device size). The glyph is
//! asked at these sizes, and blank at any of them is blank:
//!
//! - every ppem where either painter's choice of bitmap strike changes: each
//!   strike's ppem and each bitmap's own `ppem_y` (skrifa's
//!   `BitmapStrikes::glyph_for_size` compares the size with both), and each
//!   colour strike swash reads (the atlas's `pick_strike`). A strike is taken
//!   from just above the next smaller ppem up to its own, so each of these
//!   sizes takes the strike that every size in its range takes; one size
//!   past the largest takes the largest strike, which every larger size
//!   takes;
//! - 16px, the size the text is shaped at;
//! - for a COLR glyph, [`COLR_CAP_SIZE`]: the software COLR painter's caps
//!   grow with the size, so a graph within them there is within them at
//!   every smaller size.
//!
//! That covers which source each painter takes at every size. It does not
//! cover how a source scales between those sizes: a bitmap drawn smaller than
//! its strike is averaged down, and ink so sparse and faint that averaging
//! rounds it to nothing can be blank at a size between two of them, as an
//! outline can be at a size below any of them. Nor does it cover a COLR
//! glyph drawn above [`COLR_CAP_SIZE`] device pixels, where the software
//! painter may refuse a large graph it drew at the sizes asked.
//!
//! The software painter is asked at each size hinted and unhinted (the
//! thread's policy decides which a frame uses) at every sub-pixel position
//! ([`SUBPIXEL_BUCKETS`]), except where `rasterise` takes neither: a colour
//! strike's bitmap is drawn from the size alone, and a COLR glyph from the
//! size and the sub-pixel position, never hinted. It is asked with no stem
//! darkening, faux bold or faux italic (each only adds ink or moves it), in
//! grey, not subpixel, masks, and in an opaque text colour (a COLR glyph's
//! foreground layers; the colour changes no pixel's alpha).
//!
//! [`GlyphAtlas::lookup`]: crate::paint::glyph_atlas::GlyphAtlas::lookup
//! [`GlyphAtlas::face_has_color`]: crate::paint::glyph_atlas::GlyphAtlas::face_has_color
//! [`Looked::Failed`]: crate::paint::glyph_atlas::Looked::Failed
//! [`SUBPIXEL_BUCKETS`]: crate::paint::glyph_atlas::SUBPIXEL_BUCKETS

use skrifa::raw::TableProvider;
use skrifa::{GlyphId, MetadataProvider};

use super::Face;

/// The least alpha (of 255) a drawn pixel needs for the glyph to count as
/// ink: 32, about 1/8 opacity. A glyph is ink only if some pixel of it
/// reaches this in every painter.
///
/// Not "any alpha above zero": a glyph that draws only a trace (a layer at
/// 1/255, a bitmap at 2% alpha, an outline a tenth of a pixel wide) changes
/// pixels yet shows a reader nothing, so a field that refuses blank
/// characters would pass it, and the text after it could hide as behind an
/// empty glyph. 1/8 opacity is well below any glyph meant to be read (the
/// stems of body text cover whole pixels) and well above a trace nobody
/// sees.
///
/// Every check reads it: an outline's best coverage under Vello
/// (`ink/readers.rs`), a bitmap Vello decodes ([`image_has_ink`]), every mask
/// the software painter rasterises (`painters/software.rs`), and the alpha a
/// COLR brush must reach for Vello to be held to the software painter's
/// pixels (`ink/colr.rs`).
pub(super) const MIN_INK_ALPHA: u8 = 32;

/// The size the text is shaped at, and the outline's representative size.
const SHAPED_SIZE: f32 = 16.0;

/// The largest device size a COLR glyph is asked at: about the largest an
/// emoji is drawn in an interface (a heading at a high zoom on a HiDPI
/// screen). A real colour emoji (its clip box near 1.25 em) is well inside
/// the COLR painter's pixel cap here (`colr::MAX_PIXELS`, 1024 x 1024).
pub(super) const COLR_CAP_SIZE: f32 = 512.0;

/// The painters this build draws with, and what a query keeps between
/// glyphs: the software painter's scratch atlas.
pub(super) struct Painters {
    #[cfg(feature = "glyph-atlas")]
    software: software::Software,
}

/// What Vello's source says of a glyph, when it does not say "no ink".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Vello {
    /// Vello draws ink at every size asked.
    Inked,
    /// A COLR glyph Vello is held to the software painter's ink for: inked
    /// only if the software painter inks it.
    IfSoftwareInks,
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
        let Some(vello) = vello_verdict(face, glyph, &sizes) else {
            return false;
        };
        let witness = vello == Vello::IfSoftwareInks;
        #[cfg(feature = "glyph-atlas")]
        if (witness || self.software.draws(face)) && !self.software.draws_ink(face, glyph, &sizes) {
            return false;
        }
        // Without the atlas there is no software painter to hold Vello's
        // COLR drawing to.
        #[cfg(not(feature = "glyph-atlas"))]
        if witness {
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
        if face.font.color_glyphs().get(glyph).is_some() {
            sizes.push(COLR_CAP_SIZE);
        }
        sizes.retain(|s| s.is_finite() && *s > 0.0);
        sizes.sort_by(f32::total_cmp);
        sizes.dedup();
        sizes
    }
}

/// What Vello draws `glyph` from at each of `sizes`, through its
/// `DrawGlyphs::draw`'s own choice of source: `None` where any of them has
/// no ink Vello can be held to.
pub(super) fn vello_verdict(face: &Face<'_>, glyph: GlyphId, sizes: &[f32]) -> Option<Vello> {
    use vello::GlyphSource;
    let sources = vello::GlyphSources::new(&face.font);
    let mut verdict = Vello::Inked;
    // A glyph's COLR record does not depend on the size: judged once.
    let mut colr_vouched: Option<bool> = None;
    for &size in sizes {
        let inked = match sources.get(glyph, size) {
            GlyphSource::Outline => face.outline_has_ink(glyph, size),
            GlyphSource::Bitmap(bitmap) => bitmap_has_ink(face, &bitmap, size),
            GlyphSource::Colr(color) => {
                verdict = Vello::IfSoftwareInks;
                *colr_vouched
                    .get_or_insert_with(|| super::colr::vello_follows_software(face, &color))
            }
        };
        if !inked {
            return None;
        }
    }
    Some(verdict)
}

/// Whether Vello draws `bitmap` at `size` with ink: placed by a finite
/// transform (the module docs, "Bitmap"), and decoded to an image with a
/// pixel that is not fully transparent.
fn bitmap_has_ink(face: &Face<'_>, bitmap: &skrifa::bitmap::BitmapGlyph<'_>, size: f32) -> bool {
    let upem = face
        .font
        .head()
        .map_or(0.0, |h| f32::from(h.units_per_em()));
    let placed = [
        size / bitmap.ppem_y,
        size / upem,
        bitmap.bearing_x,
        bitmap.bearing_y,
        bitmap.inner_bearing_x,
        bitmap.inner_bearing_y,
    ]
    .iter()
    .all(|v| v.is_finite());
    placed && vello::bitmap_image(bitmap).is_some_and(|image| image_has_ink(&image))
}

/// Whether an RGBA8 image (as [`vello::bitmap_image`] gives one) has a pixel
/// of at least [`MIN_INK_ALPHA`]. A bitmap glyph is drawn in its own colours
/// (or a mask in the text colour, taken as opaque), so its alpha is the
/// drawn pixel's.
fn image_has_ink(image: &vello::peniko::ImageData) -> bool {
    image.width > 0
        && image.height > 0
        && image
            .data
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] >= MIN_INK_ALPHA)
}

#[cfg(feature = "glyph-atlas")]
pub(super) mod software;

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

    /// What the software painter's atlas hands a painter for `glyph` at
    /// `size`, hinted, at sub-pixel position 0.
    pub(super) fn software_looked(
        &mut self,
        face: &Face<'_>,
        glyph: GlyphId,
        size: f32,
    ) -> software::Outcome {
        self.software.outcome(face, glyph, size)
    }

    /// The sizes `glyph` is asked at.
    pub(super) fn sizes_for(&mut self, face: &Face<'_>, glyph: GlyphId) -> Vec<f32> {
        self.sizes(face, glyph)
    }
}

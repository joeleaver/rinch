//! What each painter draws a glyph from, and so which of the glyph's sources
//! must have ink (#3148).
//!
//! **A glyph is inked only if every painter compiled into this build that can
//! draw it draws ink.** The painters read different sources of one glyph, so
//! a glyph either of them draws blank is reported. This module mirrors the
//! painters' own choice of source, and **is to change with them**: the sites
//! below carry a comment pointing here.
//!
//! # Vello (`paint::vello_painter`, always compiled)
//!
//! A run in a face with COLR and CPAL, or with bitmap strikes, is Vello's
//! `DrawGlyphs::draw` (`scene.rs` of the pinned vello fork, rev `b800513`);
//! the glyph atlas declines such a face (`GlyphAtlas::face_has_color`).
//! Per glyph, the first that applies:
//!
//! 1. skrifa's `color_glyphs().get`: the glyph's **COLRv1** record, else its
//!    **COLRv0** one, painted through skrifa's `ColorPainter`. Vello draws
//!    COLRv1 in full (gradients, clips, composites).
//! 2. skrifa's `bitmap_strikes().glyph_for_size`: the strikes of the first
//!    table the face has of `sbix`, `CBDT`, `EBDT`; the strike of the run's
//!    size, else the nearest larger, else the nearest smaller. PNG and BGRA
//!    are drawn as images, a **mask** (1 to 8 bits a pixel) in the text
//!    colour.
//! 3. The outline.
//!
//! Any other face's glyphs are Vello's outlines, or masks from the glyph
//! atlas (swash's outline; the software rule below, which for such a face is
//! the outline) where the atlas takes the run.
//!
//! # The software painter (swash 0.2.6)
//!
//! `rasterise` in `paint/glyph_atlas.rs`, which
//! the tiny-skia painter draws every glyph through: compiled with
//! `filter-raster`, so on every desktop build (tiny-skia is always on there)
//! and wherever a `filter` is rasterised. Per glyph:
//!
//! 1. A **COLRv0** glyph (`Source::ColorOutline`), where the face has both
//!    `COLR` and `CPAL`. swash reads the v0 base glyph records and nothing of
//!    COLRv1: **a COLRv1-only glyph falls through**, usually to an empty base
//!    outline.
//! 2. A colour bitmap (`color_bitmap_glyph`): the `sbix` strikes if the face
//!    has that table, else `CBDT`'s (never `EBDT`), the strike `pick_strike`
//!    takes for the size. Only a PNG or a 32-bit bitmap (`Content::Color`) is
//!    drawn; **a mask-format strike falls through to the outline**.
//! 3. The outline.
//!
//! # The size
//!
//! Which strike either painter takes depends on the size it draws at: the
//! field's font size times the window's scale factor and zoom, none of which
//! a query knows. So **every strike holding the glyph must give ink**: a
//! glyph blank in one strike is blank at the sizes that strike is drawn for.
//!
//! The COLRv0 layers and the COLRv1 paint are judged at the run's variation
//! coordinates, as both painters draw them.

use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapGlyph, BitmapStrikes};
use skrifa::color::ColorGlyphFormat;
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;
use skrifa::{GlyphId, MetadataProvider};

use super::Face;
use super::readers::bitmap_has_ink;

/// Whether every painter that can draw `glyph` in this build draws it with
/// ink (the module docs).
pub(super) fn glyph_has_ink(face: &Face<'_>, glyph: GlyphId) -> bool {
    vello_draws_ink(face, glyph) && (!swash_draws(face) || swash_draws_ink(face, glyph))
}

/// Whether swash rasterises this face's glyphs in this build: in the software
/// painter (`filter-raster`), and in the glyph atlas the Vello painter draws
/// a face without colour tables from (`glyph-atlas`).
fn swash_draws(face: &Face<'_>) -> bool {
    cfg!(feature = "filter-raster") || (cfg!(feature = "glyph-atlas") && !face.has_color_tables())
}

/// Vello's choice: COLR (v1, else v0), else a bitmap strike of the first
/// table of `sbix`, `CBDT`, `EBDT`, else the outline.
fn vello_draws_ink(face: &Face<'_>, glyph: GlyphId) -> bool {
    if face.font.colr().is_ok()
        && face.font.cpal().is_ok()
        && let Some(color) = face.font.color_glyphs().get(glyph)
    {
        return face.color_glyph_has_ink(&color);
    }
    let strikes = BitmapStrikes::new(&face.font);
    if let Some(ink) = every_strike(&strikes, glyph, bitmap_has_ink) {
        return ink;
    }
    face.outline_has_ink(glyph)
}

/// swash's choice, as `paint::glyph_atlas::rasterise` asks for it: COLRv0
/// only, else a colour bitmap (`sbix`, else `CBDT`) whose strike is PNG or
/// 32-bit (a mask strike is drawn as the outline), else the outline.
fn swash_draws_ink(face: &Face<'_>, glyph: GlyphId) -> bool {
    if face.has_table(b"COLR")
        && face.has_table(b"CPAL")
        && let Some(v0) = face
            .font
            .color_glyphs()
            .get_with_format(glyph, ColorGlyphFormat::ColrV0)
    {
        return face.color_glyph_has_ink(&v0);
    }
    let format = if face.has_table(b"sbix") {
        Some(BitmapFormat::Sbix)
    } else if face.has_table(b"CBLC") && face.has_table(b"CBDT") {
        Some(BitmapFormat::Cbdt)
    } else {
        None
    };
    if let Some(strikes) = format.and_then(|f| BitmapStrikes::with_format(&face.font, f))
        && let Some(ink) = every_strike(&strikes, glyph, |bitmap| match bitmap.data {
            BitmapData::Png(_) | BitmapData::Bgra(_) => bitmap_has_ink(bitmap),
            BitmapData::Mask(_) => face.outline_has_ink(glyph),
        })
    {
        return ink;
    }
    face.outline_has_ink(glyph)
}

/// `None` when no strike of `strikes` holds `glyph`; else whether `ink` holds
/// for every strike that does (the module docs, "The size").
fn every_strike(
    strikes: &BitmapStrikes<'_>,
    glyph: GlyphId,
    ink: impl Fn(&BitmapGlyph<'_>) -> bool,
) -> Option<bool> {
    let mut held = false;
    for strike in strikes.iter() {
        if let Some(bitmap) = strike.get(glyph) {
            held = true;
            if !ink(&bitmap) {
                return Some(false);
            }
        }
    }
    held.then_some(true)
}

impl Face<'_> {
    fn has_table(&self, tag: &[u8; 4]) -> bool {
        self.font.table_data(Tag::new(tag)).is_some()
    }

    /// Whether the glyph atlas leaves this face to Vello: it has `COLR`,
    /// `CBDT` or `sbix`, as `GlyphAtlas::face_has_color` asks.
    fn has_color_tables(&self) -> bool {
        [b"COLR", b"CBDT", b"sbix"]
            .into_iter()
            .any(|tag| self.has_table(tag))
    }
}

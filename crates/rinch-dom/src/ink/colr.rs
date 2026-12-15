//! Whether Vello can be held to the software painter's ink for a COLR glyph
//! (#3148).
//!
//! Vello draws a COLR glyph through the fork's `DrawColorGlyphs`. Until
//! #3153 (joeleaver/vello-fork#26) that was not the spec: it drew the
//! separable blend modes as source-over, its sweep gradients mirrored, and a
//! `fill` over a rectangle it did not transform. (Until #3155 it also left
//! its layer stack unbalanced where a clip glyph had no outline.) It follows
//! the spec now, but this module still does not model Vello's drawing in
//! general, and holds it only to the operations below; widening them is
//! #3565. Nothing here says a glyph has ink.
//!
//! What it answers instead is narrower: whether the glyph's paint graph uses
//! only operations Vello draws exactly as the software COLR painter
//! (`paint::colr`) does, so that **any pixel the software painter inks for
//! it, Vello inks too**. The caller asks the software painter for the ink
//! ([`super::painters`]); a glyph is inked under Vello only where both
//! agree. A graph this module cannot vouch for leaves the glyph inkless.
//!
//! A graph is vouched for when every call skrifa makes into the painter is
//! one of:
//!
//! - `push_transform`/`pop_transform` with finite entries;
//! - `push_clip_box`/`pop_clip` of a finite box (Vello pushes it as a clip
//!   layer, under the same transform);
//! - `fill_glyph` of a glyph with a drawable outline, whose brush is
//!   **uniform**: either visible at every point it can reach (every stop's
//!   alpha, as Vello resolves the palette, at least the alpha a pixel needs
//!   to count as ink, `MIN_INK_ALPHA`), or
//!   invisible to both painters (every stop's alpha zero as each resolves
//!   it). A visible gradient must also be defined at every point by its own
//!   geometry: a linear one with distinct ends, a radial one whose circles
//!   nest, and a brush transform that can be inverted. A sweep gradient is
//!   never vouched for (Vello mirrored it until #3153; #3565).
//!
//! That is every COLRv0 glyph (skrifa draws each layer as `fill_glyph` of a
//! solid colour) and the common COLRv1 shapes (`PaintColrLayers` of
//! `PaintGlyph` over a solid, linear or radial brush, under transforms and
//! clip boxes). Any `push_layer` (`PaintComposite`), a bare `fill` or
//! `push_clip_glyph` (a `PaintGlyph` whose child is not a brush), a sweep, a
//! paint error, or a face without `CPAL` is not. (A glyph skrifa cannot
//! paint does not get here: both painters draw it from its outline, and the
//! fork's `GlyphSources::get` names the outline for it, #3155.)
//!
//! Why that suffices: with no layers, every fill lands source-over on the
//! glyph's image in both painters, so a pixel the software painter inks lies
//! inside some fill's outline and clip boxes, under the same transforms, with
//! a brush that is not invisible to it. That brush is then visible at every
//! point in Vello, which fills the same outline, inside the same clips: the
//! pixel is inked there too.

use skrifa::color::{Brush, ColorGlyph, ColorPainter, ColorStop, CompositeMode, Transform};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::BoundingBox;
use skrifa::{GlyphId, MetadataProvider};

use super::Face;
use super::painters::MIN_INK_ALPHA;

/// The least alpha a brush must have, as Vello resolves it (the palette
/// entry's alpha times the paint's), for Vello to be held to the software
/// painter's pixels under it: the alpha a pixel needs to count as ink
/// ([`MIN_INK_ALPHA`]). A fainter brush cannot ink a pixel alone, and
/// several can reach that alpha only together, which this module does not
/// model: such a brush is not vouched for, unless it is invisible to both
/// painters.
const MIN_VISIBLE_ALPHA: f32 = MIN_INK_ALPHA as f32 / 255.0;

/// The palette index COLR uses for the text's foreground colour.
const FOREGROUND: u16 = 0xFFFF;

/// Whether Vello inks every pixel the software COLR painter inks for
/// `color` (the module docs). `false` means "not vouched for", never "no
/// ink".
pub(super) fn vello_follows_software(face: &Face<'_>, color: &ColorGlyph<'_>) -> bool {
    // Vello's `DrawGlyphs::draw` unwraps the face's CPAL for a COLR glyph.
    let Ok(cpal) = face.font.cpal() else {
        return false;
    };
    let records: Vec<u8> = match cpal.color_records_array() {
        Some(Ok(records)) => records.iter().map(|c| c.alpha).collect(),
        _ => return false,
    };
    let software: Vec<u8> = face
        .font
        .color_palettes()
        .get(0)
        .map(|p| p.colors().iter().map(|c| c.alpha).collect())
        .unwrap_or_default();
    let mut check = Check {
        face,
        palettes: Palettes { records, software },
        sound: true,
    };
    color.paint(face.location, &mut check).is_ok() && check.sound
}

/// The alpha (0 to 255) of each palette entry as each painter resolves an
/// index: Vello from the whole `CPAL` colour record array, the software
/// painter from the first palette. An index either cannot resolve, and
/// 0xFFFF, is the text colour, taken as opaque (text drawn in a visible
/// colour; the colour's own alpha is the whole glyph's in both painters).
struct Palettes {
    records: Vec<u8>,
    software: Vec<u8>,
}

impl Palettes {
    fn vello(&self, index: u16) -> f32 {
        Self::resolve(&self.records, index)
    }

    fn software(&self, index: u16) -> f32 {
        Self::resolve(&self.software, index)
    }

    fn resolve(alphas: &[u8], index: u16) -> f32 {
        match alphas.get(usize::from(index)) {
            Some(a) if index != FOREGROUND => f32::from(*a) / 255.0,
            _ => 1.0,
        }
    }
}

/// How a brush's colours read, at every point it can reach.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Uniform {
    /// Every stop visible to Vello.
    Visible,
    /// Every stop invisible to both painters.
    Invisible,
    /// Neither: where it has ink depends on geometry this module does not
    /// hold Vello to.
    Mixed,
}

impl Palettes {
    /// One colour (palette index, the paint's alpha) as both painters read
    /// it. Vello multiplies the alpha in unclamped; the software painter
    /// clamps it to 0..=1.
    fn colour(&self, index: u16, alpha: f32) -> Uniform {
        let vello = self.vello(index) * alpha;
        let software = self.software(index) * alpha.clamp(0.0, 1.0);
        if vello >= MIN_VISIBLE_ALPHA {
            Uniform::Visible
        } else if vello <= 0.0 && software <= 0.0 {
            Uniform::Invisible
        } else {
            Uniform::Mixed
        }
    }

    /// Every stop of a gradient, as one: the same for all, else mixed. A
    /// gradient with no stops draws nothing in the software painter.
    fn stops(&self, stops: &[ColorStop]) -> Uniform {
        let mut all = stops.iter().map(|s| self.colour(s.palette_index, s.alpha));
        let Some(first) = all.next() else {
            return Uniform::Invisible;
        };
        if all.all(|u| u == first) {
            first
        } else {
            Uniform::Mixed
        }
    }
}

/// Walks a paint graph, clearing `sound` at the first call Vello is not
/// held to.
struct Check<'f, 'a> {
    face: &'f Face<'a>,
    palettes: Palettes,
    sound: bool,
}

impl Check<'_, '_> {
    /// Whether `brush` under `brush_transform` is uniform in the sense the
    /// module docs give, with a geometry Vello paints at every point.
    fn brush_sound(&self, brush: &Brush<'_>, brush_transform: Option<&Transform>) -> bool {
        let uniform = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => return self.palettes.colour(*palette_index, *alpha) != Uniform::Mixed,
            Brush::LinearGradient { color_stops, .. }
            | Brush::RadialGradient { color_stops, .. }
            | Brush::SweepGradient { color_stops, .. } => self.palettes.stops(color_stops),
        };
        match uniform {
            Uniform::Invisible => true,
            Uniform::Mixed => false,
            Uniform::Visible => {
                brush_transform.is_none_or(invertible) && gradient_defined_everywhere(brush)
            }
        }
    }

    /// Whether `glyph` has an outline skrifa draws, as both painters read it
    /// (unhinted, at the run's coordinates).
    fn outline_drawable(&self, glyph: GlyphId) -> bool {
        struct Nothing;
        impl OutlinePen for Nothing {
            fn move_to(&mut self, _: f32, _: f32) {}
            fn line_to(&mut self, _: f32, _: f32) {}
            fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
            fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
            fn close(&mut self) {}
        }
        self.face
            .font
            .outline_glyphs()
            .get(glyph)
            .is_some_and(|outline| {
                outline
                    .draw(
                        DrawSettings::unhinted(Size::unscaled(), self.face.location),
                        &mut Nothing,
                    )
                    .is_ok()
            })
    }
}

/// Whether a transform's entries are finite and its linear part can be
/// inverted.
fn invertible(t: &Transform) -> bool {
    let entries = [t.xx, t.yx, t.xy, t.yy, t.dx, t.dy];
    let det = t.xx * t.yy - t.xy * t.yx;
    entries.iter().all(|e| e.is_finite()) && det != 0.0 && det.is_finite()
}

fn finite_transform(t: &Transform) -> bool {
    [t.xx, t.yx, t.xy, t.yy, t.dx, t.dy]
        .iter()
        .all(|e| e.is_finite())
}

/// Whether a gradient's own geometry gives every point a colour: a linear
/// gradient with distinct ends; a radial one whose circles nest, one strictly
/// inside the other, so every point lies on some circle of the cone. Never a
/// sweep (Vello's was mirrored until #3153; vouching for it is #3565).
fn gradient_defined_everywhere(brush: &Brush<'_>) -> bool {
    match brush {
        Brush::Solid { .. } => true,
        Brush::LinearGradient { p0, p1, .. } => {
            [p0.x, p0.y, p1.x, p1.y].iter().all(|v| v.is_finite()) && (p0.x, p0.y) != (p1.x, p1.y)
        }
        Brush::RadialGradient { c0, r0, c1, r1, .. } => {
            let finite = [c0.x, c0.y, *r0, c1.x, c1.y, *r1]
                .iter()
                .all(|v| v.is_finite());
            let distance = (c1.x - c0.x).hypot(c1.y - c0.y);
            finite && *r0 >= 0.0 && *r1 >= 0.0 && distance + r0.min(*r1) < r0.max(*r1)
        }
        Brush::SweepGradient { .. } => false,
    }
}

impl ColorPainter for Check<'_, '_> {
    fn push_transform(&mut self, transform: Transform) {
        self.sound &= finite_transform(&transform);
    }

    fn pop_transform(&mut self) {}

    fn push_clip_glyph(&mut self, _glyph: GlyphId) {
        // Vello's clip glyph and the `fill` inside it are not the spec's
        // (the fill's rectangle is not transformed; a missing outline pops
        // a layer it never pushed).
        self.sound = false;
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        self.sound &= [
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        ]
        .iter()
        .all(|v| v.is_finite());
    }

    fn pop_clip(&mut self) {}

    fn fill(&mut self, _brush: Brush<'_>) {
        self.sound = false;
    }

    fn fill_glyph(
        &mut self,
        glyph_id: GlyphId,
        brush_transform: Option<Transform>,
        brush: Brush<'_>,
    ) {
        if !self.sound {
            return;
        }
        self.sound = brush_transform.as_ref().is_none_or(finite_transform)
            && self.outline_drawable(glyph_id)
            && self.brush_sound(&brush, brush_transform.as_ref());
    }

    fn push_layer(&mut self, _mode: CompositeMode) {
        // A composite can take ink away (`clear`, `dest_out`), which is not
        // modelled (#3565; Vello drew the blends as source-over until #3153).
        self.sound = false;
    }
}

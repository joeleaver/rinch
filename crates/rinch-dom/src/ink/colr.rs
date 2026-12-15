//! Whether Vello can be held to the software painter's ink for a COLR glyph
//! (#3148).
//!
//! Vello draws a COLR glyph through the fork's `DrawColorGlyphs`. Since
//! #3153 (joeleaver/vello-fork#26) it draws to the spec: blend modes blend,
//! sweeps turn counter-clockwise, and a bare `fill` covers its clip wherever
//! the glyph is drawn; joeleaver/vello-fork#27 (#3592) holds sweeps, brush
//! transforms, every blend mode and clip boxes under transforms to Chrome's
//! pixels, and `gpu_colr_glyphs_3153` holds the two painters to each other
//! on every glyph of the COLR fixture face. This module still does not model
//! Vello's drawing in general. Nothing here says a glyph has ink.
//!
//! What it answers instead is narrower: whether the glyph's paint graph uses
//! only operations under which **any pixel the software painter inks for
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
//! - `push_clip_glyph` of a glyph with a drawable outline (both painters
//!   clip to it; a glyph with none clips everything out in both, but its
//!   outline is not read the same way, so it is not vouched for);
//! - `fill_glyph` of a glyph with a drawable outline, or a bare `fill` (of
//!   the clips around it), whose brush is **uniform**: either visible at
//!   every point it can reach (every stop's alpha, as Vello resolves the
//!   palette, at least the alpha a pixel needs to count as ink,
//!   `MIN_INK_ALPHA`), or invisible to both painters (every stop's alpha
//!   zero as each resolves it). A visible gradient must also be defined at
//!   every point by its own geometry: a linear one with distinct ends, a
//!   radial one whose circles nest, a sweep whose start and end angles are
//!   apart (Vello draws a sweep with coinciding angles as nothing, #3593,
//!   where the software painter draws its end colours), and a brush
//!   transform that can be inverted;
//! - `push_layer`/`pop_layer` (a `PaintComposite`) in a mode that **keeps
//!   ink**: one whose result is inked wherever its source or its backdrop is,
//!   or that keeps only one of them whole, or that clears both (below);
//!
//! and no more than `MAX_NESTED_LAYERS` composite layers (two composites)
//! and `MAX_NESTED_CLIPS_AND_LAYERS` clips and layers together are open at
//! once: deeper, Vello's blend stack can outgrow its buffer, and then it
//! draws nothing at all.
//!
//! That is every COLRv0 glyph (skrifa draws each layer as `fill_glyph` of a
//! solid colour) and the common COLRv1 shapes: `PaintColrLayers` of
//! `PaintGlyph` over solid, linear, radial and sweep brushes, under
//! transforms and clip boxes, and composites of them in the blend modes. A
//! composite in `src_in`, `dest_in`, `src_out`, `dest_out`, `xor` or a mode
//! skrifa does not know, a brush that is neither uniformly visible nor
//! invisible, a graph nested deeper than those caps, a paint error, or a
//! face without `CPAL` is not. (A glyph skrifa
//! cannot paint does not get here: both painters draw it from its outline,
//! and the fork's `GlyphSources::get` names the outline for it, #3155.)
//!
//! Why that suffices. Each painter builds the glyph's image from fills
//! inside clips, composited through layers. Call a picture *covered* when
//! Vello's alpha is visible (at least `MIN_INK_ALPHA`) wherever the software
//! painter's is not zero. A vouched-for fill is covered: where the software
//! painter paints it, the point is inside the same outline and clips, under
//! the same transforms, and its brush is visible to Vello there. Clipping
//! two covered pictures to the same clip keeps them covered. A layer's
//! result is covered when its source and its backdrop are, in each mode
//! allowed: with source alpha `s` and backdrop alpha `b`,
//!
//! - `src_over`, `dest_over` and every blend mode (the W3C blends composite
//!   source-over) give `s + b - s b`, and `plus` gives `min(1, s + b)`: at
//!   least each of `s` and `b`, so visible wherever either is in Vello, and
//!   zero in the software painter only where both are;
//! - `src` and `dest_atop` give the source's picture alpha (`s`), `dest`
//!   and `src_atop` the backdrop's (`b`): covered as that one is;
//! - `clear` gives nothing in the software painter, so it inks no pixel and
//!   nothing is asked of Vello.
//!
//! The refused modes multiply or subtract alphas (`s b`, `s (1 - b)`, ...),
//! where two visible alphas can make an invisible one, or where Vello's
//! larger alpha takes away more. A layer's extent does not change this.
//! Vello composites a layer only inside the current clip box (the glyph's,
//! else a box far larger than any glyph), where the software painter's layer
//! spans its whole canvas: outside the box, the software painter's result
//! has no ink of the layer's (everything in it is clipped by the same box),
//! so there is nothing for Vello to cover.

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
        layers: 0,
        depth: 0,
    };
    color.paint(face.location, &mut check).is_ok() && check.sound
}

/// Whether the painter calls `calls` makes leave a graph vouched for, as
/// [`vello_follows_software`] walks one, in `face` (which must have `CPAL`):
/// the calls skrifa would make, for graphs the fixture face has no glyph of.
/// Built with the tests that use it (`ink::tests`).
#[cfg(all(test, feature = "filter-raster"))]
pub(super) fn vouches_for_calls(
    face: &Face<'_>,
    calls: impl FnOnce(&mut dyn ColorPainter),
) -> bool {
    let cpal = face.font.cpal().expect("a CPAL table");
    let records: Vec<u8> = match cpal.color_records_array() {
        Some(Ok(records)) => records.iter().map(|c| c.alpha).collect(),
        _ => panic!("CPAL colour records"),
    };
    let mut check = Check {
        face,
        palettes: Palettes {
            software: records.clone(),
            records,
        },
        sound: true,
        layers: 0,
        depth: 0,
    };
    calls(&mut check);
    check.sound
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

/// The deepest nesting of composite layers (`push_layer`) vouched for:
/// Vello's `BLEND_STACK_SPLIT`, so a glyph's composites never spill a tile's
/// blend stack by themselves, two composites deep (skrifa opens two layers
/// for each). Past 4 open blend layers a tile spills `2 x (depth - 4) x 256`
/// words into a buffer that never grows past 2^20 words, and a frame that
/// needs more is not drawn at all. `coarse.wgsl` begins a blend layer in
/// every tile of its bounds, and the fork bounds a layer by the glyph's clip
/// box, or by a box far larger than the window when it has none: three
/// composites deep (6 layers), one glyph spills about 8.4M words at 1080p,
/// and `nested`, 60 layers deep, leaves even a 100px glyph's frame blank.
/// The cap counts the glyph's own layers only: rinch's layers around it
/// (an `opacity` group, a text clip) share the frame's blend stack and its
/// one spill buffer with every other box, a budget no glyph's verdict can
/// know, as five nested full-window opacity groups overflow it with no
/// glyph at all.
const MAX_NESTED_LAYERS: u32 = 4;

/// The deepest nesting of clips and layers together vouched for. A clip
/// (a clip box or clip glyph) begins a blend layer only in the tiles its
/// edge crosses, and skips those wholly inside, so deeper clips spill only
/// along their edges: at 8 a 512px glyph spills about 160 edge tiles x 4 x
/// 512 words, a third of the buffer.
const MAX_NESTED_CLIPS_AND_LAYERS: u32 = 8;

/// Walks a paint graph, clearing `sound` at the first call Vello is not
/// held to.
struct Check<'f, 'a> {
    face: &'f Face<'a>,
    palettes: Palettes,
    sound: bool,
    /// The composite layers open (`push_layer`).
    layers: u32,
    /// The clips and composite layers open, each a layer in Vello.
    depth: u32,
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

    /// One more clip or layer open in Vello: not vouched for past
    /// [`MAX_NESTED_CLIPS_AND_LAYERS`].
    fn open(&mut self) {
        self.depth += 1;
        self.sound &= self.depth <= MAX_NESTED_CLIPS_AND_LAYERS;
    }

    fn close(&mut self) {
        self.depth = self.depth.saturating_sub(1);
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

/// The least span, in degrees, between a sweep's start and end angles for
/// Vello to draw it: it draws a sweep whose angles are under 1/32768 of a
/// turn apart as nothing (`encode_sweep_gradient`, #3593), where the
/// software painter draws its end colours. Twice that, clear of rounding.
const SWEEP_MIN_SPAN_DEGREES: f32 = 360.0 / 16384.0;

/// Whether a gradient's own geometry gives every point a colour: a linear
/// gradient with distinct ends; a radial one whose circles nest, one strictly
/// inside the other, so every point lies on some circle of the cone; a sweep
/// (every direction from its centre has an angle, and both painters give its
/// centre one) whose start and end angles are at least
/// [`SWEEP_MIN_SPAN_DEGREES`] apart.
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
        Brush::SweepGradient {
            c0,
            start_angle,
            end_angle,
            ..
        } => {
            [c0.x, c0.y, *start_angle, *end_angle]
                .iter()
                .all(|v| v.is_finite())
                && (end_angle - start_angle).abs() >= SWEEP_MIN_SPAN_DEGREES
        }
    }
}

impl ColorPainter for Check<'_, '_> {
    fn push_transform(&mut self, transform: Transform) {
        self.sound &= finite_transform(&transform);
    }

    fn pop_transform(&mut self) {}

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        self.open();
        self.sound &= self.outline_drawable(glyph);
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        self.open();
        self.sound &= [
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        ]
        .iter()
        .all(|v| v.is_finite());
    }

    fn pop_clip(&mut self) {
        self.close();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        // A fill of the clips around it, under the current transform: the
        // brush has no transform of its own.
        self.sound &= self.brush_sound(&brush, None);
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

    fn push_layer(&mut self, mode: CompositeMode) {
        self.open();
        self.layers += 1;
        self.sound &= self.layers <= MAX_NESTED_LAYERS && keeps_ink(mode);
    }

    fn pop_layer(&mut self) {
        self.close();
        self.layers = self.layers.saturating_sub(1);
    }
}

/// Whether a composite in `mode` of two covered pictures is covered (the
/// module docs): its alpha is at least the source's or the backdrop's, or
/// is exactly one of them, or is nothing.
pub(super) fn keeps_ink(mode: CompositeMode) -> bool {
    use CompositeMode as M;
    match mode {
        M::Clear
        | M::Src
        | M::Dest
        | M::SrcOver
        | M::DestOver
        | M::SrcAtop
        | M::DestAtop
        | M::Plus => true,
        M::Screen
        | M::Overlay
        | M::Darken
        | M::Lighten
        | M::ColorDodge
        | M::ColorBurn
        | M::HardLight
        | M::SoftLight
        | M::Difference
        | M::Exclusion
        | M::Multiply
        | M::HslHue
        | M::HslSaturation
        | M::HslColor
        | M::HslLuminosity => true,
        M::SrcIn | M::DestIn | M::SrcOut | M::DestOut | M::Xor | M::Unknown => false,
    }
}

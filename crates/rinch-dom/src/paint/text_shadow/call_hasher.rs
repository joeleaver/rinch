//! The mask cache's key: a painter that hashes every call it is handed.

use peniko::Brush;
use peniko::kurbo::Affine;

use crate::paint::painter::{BlendMode, PaintShape, Painter};

/// A [`Painter`] that draws nothing and hashes every call it is handed, in
/// the terms that decide its pixels: the font file and size, every transform,
/// every glyph and its position, every stroke and its shape.
#[cfg(feature = "software-renderer")]
#[derive(Default)]
pub(super) struct CallHasher(pub(super) rustc_hash::FxHasher);

#[cfg(all(test, feature = "software-renderer"))]
#[path = "call_hasher_synthesis_tests.rs"]
mod call_hasher_synthesis_tests;

/// How far from a half pixel a position has to be for [`CallHasher`] to key
/// it by the pixel it rounds to rather than by its exact value. Closer than
/// this, float error in the painter could round it either way.
#[cfg(feature = "software-renderer")]
const TIE_GUARD_PX: f64 = 1.0 / 64.0;

#[cfg(feature = "software-renderer")]
impl CallHasher {
    /// A glyph's device x as the software painter places it: on the glyph
    /// atlas's grid (#2286), the nearest quarter pixel picks both the whole
    /// pixel and the sub-pixel mask (`glyph_atlas::place`), so the quarter is
    /// keyed. Near a tie between two quarters the exact value is keyed too,
    /// so an ambiguous position misses rather than reuses the other rounding.
    fn glyph_x(&mut self, p: f64) {
        use std::hash::Hasher;
        let q = p * crate::paint::glyph_atlas::SUBPIXEL_BUCKETS as f64;
        self.0.write_i64(q.round() as i64);
        if (q - q.floor() - 0.5).abs()
            < TIE_GUARD_PX * crate::paint::glyph_atlas::SUBPIXEL_BUCKETS as f64
        {
            self.0.write_u64(p.to_bits());
        }
    }

    /// A glyph's device baseline as the software painter places it: on the
    /// nearest row, half up (`glyph_atlas::place`); near the tie, exactly.
    fn glyph_y(&mut self, p: f64) {
        use std::hash::Hasher;
        self.0.write_i64((p + 0.5).floor() as i64);
        let frac = p - p.floor();
        if (frac - 0.5).abs() < TIE_GUARD_PX {
            self.0.write_u64(p.to_bits());
        }
    }

    /// An anti-aliased coordinate (a decoration's stroke or fill), keyed to
    /// a quarter pixel: two copies with one key differ by at most 1/8 px
    /// there, under a blur of at least a quarter pixel.
    fn aa_pos(&mut self, p: f64) {
        use std::hash::Hasher;
        self.0.write_i64((p * 4.0).round() as i64);
    }

    /// The translation of `a` when it is a pure translation.
    fn translation(a: Affine) -> Option<(f64, f64)> {
        let c = a.as_coeffs();
        (c[0] == 1.0 && c[1] == 0.0 && c[2] == 0.0 && c[3] == 1.0).then_some((c[4], c[5]))
    }

    /// A shape drawn under `transform`: its device coordinates to a quarter
    /// pixel when the transform is a translation, else exactly.
    fn placed_shape(&mut self, transform: Affine, shape: &PaintShape) {
        use std::hash::Hasher;
        let Some((tx, ty)) = Self::translation(transform) else {
            self.affine(transform);
            self.shape(shape);
            return;
        };
        self.0.write_u8(0xA0);
        let b = shape.bounding_box();
        for (v, t) in [(b.x0, tx), (b.y0, ty), (b.x1, tx), (b.y1, ty)] {
            self.aa_pos(v + t);
        }
        if let PaintShape::BezPath(p) = shape {
            for el in p.elements() {
                if let Some(pt) = el.end_point() {
                    self.aa_pos(pt.x + tx);
                    self.aa_pos(pt.y + ty);
                }
            }
        }
    }

    fn affine(&mut self, a: Affine) {
        use std::hash::Hasher;
        for c in a.as_coeffs() {
            self.0.write_u64(c.to_bits());
        }
    }

    fn shape(&mut self, shape: &PaintShape) {
        use std::hash::Hasher;
        let b = shape.bounding_box();
        for v in [b.x0, b.y0, b.x1, b.y1] {
            self.0.write_u64(v.to_bits());
        }
        if let PaintShape::BezPath(p) = shape {
            for el in p.elements() {
                for pt in [el.end_point()].into_iter().flatten() {
                    self.0.write_u64(pt.x.to_bits());
                    self.0.write_u64(pt.y.to_bits());
                }
            }
        }
    }
}

#[cfg(feature = "software-renderer")]
impl Painter for CallHasher {
    fn reset(&mut self) {}
    fn fill(&mut self, fill: peniko::Fill, transform: Affine, _: &Brush, shape: &PaintShape) {
        use std::hash::Hasher;
        self.0.write_u8(1 + fill as u8);
        self.placed_shape(transform, shape);
    }
    fn stroke(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        _: &Brush,
        shape: &PaintShape,
    ) {
        use std::hash::Hasher;
        self.0.write_u8(3);
        self.0.write_u64(stroke.width.to_bits());
        self.placed_shape(transform, shape);
    }
    fn draw_glyphs(
        &mut self,
        font: &peniko::FontData,
        font_size: f32,
        transform: Affine,
        synthesis: crate::paint::painter::GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[crate::paint::painter::PaintGlyph],
    ) {
        use std::hash::Hasher;
        self.0.write_u8(4);
        // What the painter rasterises the run with under this thread's
        // text-rendering policy (#2286): its hinting and its stem darkening,
        // which the brush's colour decides; the colour itself is no part of
        // a coverage mask.
        let policy = crate::paint::text_rasterization::thread_policy();
        self.0.write_u32(
            policy
                .run_darkening_px(brush, font_size, transform)
                .to_bits(),
        );
        self.0.write_u8(policy.hint() as u8);
        self.0.write_u64(font.data.id());
        self.0.write_u32(font.index);
        self.0.write_u32(font_size.to_bits());
        let place = Self::translation(transform);
        match place {
            Some(_) => self.0.write_u8(0xA1),
            None => self.affine(transform),
        }
        // The run's faux bold and italic (#2296): the same glyphs of the
        // same face, emboldened or slanted, are other pixels.
        self.0.write_u32(synthesis.embolden.to_bits());
        self.0.write_u32(synthesis.skew.to_bits());
        self.0.write_u8(hint as u8);
        for c in normalized_coords {
            self.0.write_i16(*c);
        }
        self.0.write_usize(glyphs.len());
        for g in glyphs {
            self.0.write_u32(g.id);
            match place {
                // The painter places the glyph's origin on the atlas's grid
                // and adds the mask's whole-pixel bearing to that.
                Some((tx, ty)) => {
                    self.glyph_x(tx + g.x as f64);
                    self.glyph_y(ty + g.y as f64);
                }
                None => {
                    self.0.write_u32(g.x.to_bits());
                    self.0.write_u32(g.y.to_bits());
                }
            }
        }
    }
    fn draw_image(&mut self, _: &crate::paint::painter::PaintImage<'_>, transform: Affine) {
        use std::hash::Hasher;
        self.0.write_u8(5);
        self.affine(transform);
    }
    fn push_clip(&mut self, _: peniko::Fill, transform: Affine, shape: &PaintShape) {
        use std::hash::Hasher;
        self.0.write_u8(6);
        self.affine(transform);
        self.shape(shape);
    }
    fn push_layer(&mut self, _: BlendMode, opacity: f32, transform: Affine, shape: &PaintShape) {
        use std::hash::Hasher;
        self.0.write_u8(7);
        self.0.write_u32(opacity.to_bits());
        self.affine(transform);
        self.shape(shape);
    }
    fn pop_layer(&mut self) {
        use std::hash::Hasher;
        self.0.write_u8(8);
    }
}

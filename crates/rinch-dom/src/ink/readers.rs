//! Whether a glyph's outline can have ink, as Vello draws it. Which source a
//! glyph is drawn from is the painters' own answer ([`super::painters`]); a
//! COLR glyph is judged by the software painter's pixels, with Vello held to
//! them by [`super::colr`].

use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{GlyphId, MetadataProvider};

use super::Face;
use super::painters::MIN_INK_ALPHA;

impl Face<'_> {
    /// Whether `glyph`'s outline, drawn at `size` pixels per em, can cover
    /// some pixel to at least [`MIN_INK_ALPHA`]: an area-coverage rasteriser
    /// (Vello's) covers a pixel at most by the part of it the outline's
    /// bounding box takes, `min(width, 1) * min(height, 1)` in pixels. An
    /// outline that cannot reach that alpha anywhere is no ink; one that can
    /// is held to the other painters' pixels where they are compiled.
    pub(super) fn outline_has_ink(&self, glyph: GlyphId, size: f32) -> bool {
        let Some(outline) = self.font.outline_glyphs().get(glyph) else {
            return false;
        };
        let mut pen = BoundsPen::default();
        outline
            .draw(
                DrawSettings::unhinted(Size::new(size), self.location),
                &mut pen,
            )
            .is_ok()
            && pen.most_coverage() * 255.0 >= f32::from(MIN_INK_ALPHA)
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

    /// The most of one pixel the box can take (0 to 1); 0 for a box with
    /// no area.
    fn most_coverage(&self) -> f32 {
        self.bounds.map_or(0.0, |(x0, y0, x1, y1)| {
            let w = (x1 - x0).clamp(0.0, 1.0);
            let h = (y1 - y0).clamp(0.0, 1.0);
            if w.is_finite() && h.is_finite() {
                w * h
            } else {
                0.0
            }
        })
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

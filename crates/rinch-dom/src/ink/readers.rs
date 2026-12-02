//! Whether a glyph's outline has ink, as Vello draws it. Which source a
//! glyph is drawn from is the painters' own answer ([`super::painters`]); a
//! COLR glyph is judged by the software painter's pixels, with Vello held to
//! them by [`super::colr`].

use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{GlyphId, MetadataProvider};

use super::Face;

impl Face<'_> {
    /// Whether `glyph`'s outline has a bounding box of non-zero width and
    /// height.
    pub(super) fn outline_has_ink(&self, glyph: GlyphId) -> bool {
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

//! Whether one source of a glyph has ink: its outline, a COLR glyph painted
//! into nothing, a bitmap's pixels. Which sources a glyph is drawn from is
//! [`super::painters`]' question.

use skrifa::bitmap::{BitmapData, BitmapGlyph};
use skrifa::color::{Brush, ColorGlyph, ColorPainter, ColorStop, CompositeMode, Transform};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::BoundingBox;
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

    /// Whether `color`, painted, fills anything that is seen.
    pub(super) fn color_glyph_has_ink(&self, color: &ColorGlyph<'_>) -> bool {
        let mut painter = InkPainter::new(self);
        color.paint(self.location, &mut painter).is_ok() && painter.ink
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

/// Whether a bitmap has a pixel that is not fully transparent. A PNG is
/// decoded to look; one that cannot be decoded draws nothing. A mask is
/// coverage, drawn in the text colour.
pub(super) fn bitmap_has_ink(bitmap: &BitmapGlyph<'_>) -> bool {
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

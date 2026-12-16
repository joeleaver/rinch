//! Heights measured from a face's hinted `x` and `H` glyphs, for a face whose
//! OS/2 table does not give them (`crate::font_metrics`' module docs).

use super::lru::Lru;
use skrifa::raw::types::Tag;
use std::sync::Mutex;

/// The tops of `x` and `H`, in device pixels.
pub(super) type Tops = (Option<f32>, Option<f32>);

/// A face whose x-height or cap height is not in its OS/2 table, so it is
/// measured from the top of its `x` and `H` glyphs. Chrome 157 on Linux
/// (Skia's FreeType scaler, `slight` hinting, which FreeType's light target
/// serves with its autohinter whatever the font's own instructions) measures
/// the **hinted** outline at the used size. skrifa's autohinter in its light
/// mode gives Chrome's number for every face and size measured: Times New
/// Roman, Arial, Georgia, Verdana, Courier New, DejaVu Sans, Serif and Sans
/// Mono, at 11, 12, 13, 14, 16, 18, 20 and 24px (both `ex` and `cap`). The
/// unhinted top rounded to a pixel misses a quarter of them (Times New Roman
/// 16px: 7.16 rounds to 7, the hinted `x` is 8).
pub(crate) struct MeasuredFace {
    pub(super) blob: parley::fontique::Blob<u8>,
    pub(super) index: u32,
    pub(super) variations: Vec<(Tag, f32)>,
    /// `(x top, H top)` in device pixels, per ppem (its bits); the least
    /// recently used goes first once [`TOPS_PER_FACE`] are kept (#3466).
    pub(super) tops: Mutex<Lru<u32, Tops>>,
}

impl std::fmt::Debug for MeasuredFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeasuredFace")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

/// Sizes one measured face keeps.
pub(super) const TOPS_PER_FACE: usize = 64;

impl MeasuredFace {
    /// The tops of `x` and `H` at `ppem` device pixels, hinted.
    pub(super) fn tops(&self, ppem: f32) -> Tops {
        if !(ppem.is_finite() && ppem > 0.0) {
            return (None, None);
        }
        let key = ppem.to_bits();
        if let Some(found) = self
            .tops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return found;
        }
        let found = self.measure(ppem);
        self.tops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, found);
        found
    }

    fn measure(&self, ppem: f32) -> Tops {
        use skrifa::MetadataProvider;
        use skrifa::instance::Size;
        use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions};
        use skrifa::outline::{SmoothMode, Target};
        let Ok(face) = skrifa::FontRef::from_index(self.blob.as_ref(), self.index) else {
            return (None, None);
        };
        let location = face.axes().location(self.variations.iter().copied());
        let outlines = face.outline_glyphs();
        let charmap = face.charmap();
        let options = HintingOptions {
            engine: Engine::Auto(None),
            target: Target::Smooth {
                mode: SmoothMode::Light,
                symmetric_rendering: true,
                preserve_linear_metrics: false,
            },
        };
        let hinter = HintingInstance::new(&outlines, Size::new(ppem), &location, options).ok();
        let top = |c: char| -> Option<f32> {
            let glyph = outlines.get(charmap.map(c)?)?;
            let hinted = hinter.as_ref().and_then(|hinter| {
                let mut pen = TopPen(None);
                glyph
                    .draw(DrawSettings::hinted(hinter, false), &mut pen)
                    .ok()?;
                pen.0
            });
            // No hinter for this face: the unhinted top, on a whole pixel.
            let top = hinted.or_else(|| {
                let mut pen = TopPen(None);
                glyph
                    .draw(DrawSettings::unhinted(Size::new(ppem), &location), &mut pen)
                    .ok()?;
                pen.0.map(f32::round)
            })?;
            (top > 0.0).then_some(top)
        };
        (top('x'), top('H'))
    }
}

/// The highest point of an outline (its control points: exact for the
/// straight-topped `x` and `H` these measure).
struct TopPen(Option<f32>);

impl TopPen {
    fn point(&mut self, y: f32) {
        self.0 = Some(self.0.map_or(y, |top| top.max(y)));
    }
}

impl skrifa::outline::OutlinePen for TopPen {
    fn move_to(&mut self, _x: f32, y: f32) {
        self.point(y);
    }
    fn line_to(&mut self, _x: f32, y: f32) {
        self.point(y);
    }
    fn quad_to(&mut self, _cx0: f32, cy0: f32, _x: f32, y: f32) {
        self.point(cy0);
        self.point(y);
    }
    fn curve_to(&mut self, _cx0: f32, cy0: f32, _cx1: f32, cy1: f32, _x: f32, y: f32) {
        self.point(cy0);
        self.point(cy1);
        self.point(y);
    }
    fn close(&mut self) {}
}

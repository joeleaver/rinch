//! COLR colour glyphs for the glyph atlas (#3151): COLRv0 and COLRv1 drawn
//! through skrifa's paint-graph traversal
//! ([`ColorGlyph::paint`](skrifa::color::ColorGlyph::paint)) into a tiny-skia
//! pixmap.
//!
//! swash 0.2 reads COLRv0 only, so a COLRv1-only glyph (the Noto Color Emoji
//! COLRv1 build, for one) fell back to its base outline, usually empty, and
//! the software painter drew it blank. skrifa is already the font reader
//! parley and Vello use, so one traversal covers both versions; COLRv0 goes
//! this way too, which also gives its foreground layers (palette index
//! 0xFFFF) the text colour, as Vello's do, where swash drew them black.
//!
//! The GPU painter does not come here: a colour face is Vello's to draw
//! (`DrawColorGlyphs` in the Vello fork). This module is the software
//! painter's reading of the same graph, to the spec. Since #3153 the fork
//! follows the spec too. It used to draw blend modes as source-over and
//! sweeps mirrored. They still differ on the text colour's alpha, which
//! Vello does not apply to palette layers. See
//! `docs/internals/paint-and-damage.md`, "Colour glyphs on the software
//! painter".
//!
//! Two passes: [`Bounds`] finds the area the paint can reach (the union of
//! its clips, as glifo, Vello's CPU glyph cache, finds it), then
//! [`raster::RasterPainter`] draws into a pixmap of that size.

mod raster;
mod shade;
#[cfg(test)]
mod tests;

use skrifa::color::{Brush, ColorPainter, CompositeMode, Transform as ColrTransform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::{BoundingBox, F2Dot14};
use skrifa::{GlyphId, MetadataProvider};
use tiny_skia::{Path, PathBuilder, Rect, Transform};

/// What one glyph's colour image is.
pub(crate) enum Colr {
    /// The glyph has no COLR record, or one skrifa cannot paint: draw it
    /// some other way (its outline).
    NotColour,
    /// A colour glyph that paints no pixel.
    Empty,
    /// The glyph's pixels.
    Image(ColrImage),
    /// A colour glyph this painter will not draw: its raster would pass
    /// [`MAX_PIXELS`], or its layers and clip masks [`MAX_LIVE_BYTES`].
    /// That is no statement about its ink (a hostile font reaches it, and so
    /// does a real emoji at an enormous size), so it is never [`Self::Empty`]:
    /// the atlas reports it as a glyph it could not rasterise
    /// (`Raster::Failed`, `Looked::Failed`), not as one with no pixels.
    OverLimit,
}

/// A colour glyph's pixels, premultiplied RGBA, placed as the atlas places
/// a mask: `left` from the glyph's whole-pixel origin, `top` above the
/// baseline.
pub(crate) struct ColrImage {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// How a glyph is drawn: the run's device size, variation coordinates and
/// faux-italic shear, the glyph's sub-pixel offset, and the text colour.
pub(crate) struct ColrSpec<'a> {
    pub size: f32,
    pub coords: &'a [i16],
    pub skew: f32,
    pub x: f32,
    pub foreground: [u8; 3],
}

/// How far from its origin, in em, a colour glyph may reach before it is
/// cut: a guard against a malformed font's enormous clip box allocating a
/// pixmap to match (Vello's own fallback clip is a 100,000-unit square). A
/// real glyph, even a tall stacked emoji, stays within one or two em.
const MAX_REACH_EM: f32 = 8.0;

/// The most pixels one colour glyph's raster may have: 1024 x 1024, about a
/// 900px emoji. Past it the glyph is [`Colr::OverLimit`]. Each layer and the
/// gradient scratch are a pixmap this size (4 bytes a pixel), each clip a
/// mask (1 byte a pixel), and the atlas has no size limit of its own on the
/// software painter, so without this one a 10,000px glyph would ask for
/// gigabytes.
pub(super) const MAX_PIXELS: u64 = 1 << 20;

/// The most bytes one glyph's live pixmaps and masks may hold at once: the
/// base, the gradient scratch, each pushed layer and each clip mask. skrifa
/// lets a graph nest 64 deep, and each `PaintComposite` level holds two
/// layers, so a hostile graph at [`MAX_PIXELS`] would reach over 500 MB;
/// past this the glyph is [`Colr::OverLimit`]. 64 MiB is a dozen layers at
/// the largest size, and over a thousand at an ordinary emoji's.
pub(super) const MAX_LIVE_BYTES: u64 = 64 << 20;

/// Whether the face `index` in `data` has COLR glyphs: a COLR and a CPAL
/// table, the condition the atlas draws COLR on (swash's
/// `has_color_outlines`; the spec requires CPAL beside COLR).
pub(crate) fn face_has_colr(data: &[u8], index: u32) -> bool {
    use skrifa::raw::types::Tag;
    skrifa::FontRef::from_index(data, index).is_ok_and(|f| {
        f.table_data(Tag::new(b"COLR")).is_some() && f.table_data(Tag::new(b"CPAL")).is_some()
    })
}

/// Rasterise glyph `glyph` of the face `index` in `data`, if it is a COLR
/// colour glyph (COLRv1 preferred over v0, as skrifa and Vello choose).
pub(crate) fn rasterise(data: &[u8], index: u32, glyph: u16, spec: &ColrSpec<'_>) -> Colr {
    let Ok(font) = skrifa::FontRef::from_index(data, index) else {
        return Colr::NotColour;
    };
    let gid = GlyphId::new(glyph as u32);
    let Some(colour) = font.color_glyphs().get(gid) else {
        return Colr::NotColour;
    };
    let Ok(upem) = font.head().map(|h| h.units_per_em()) else {
        return Colr::NotColour;
    };
    if upem == 0 || !(spec.size > 0.0 && spec.size.is_finite()) {
        return Colr::Empty;
    }
    let coords: Vec<F2Dot14> = spec.coords.iter().map(|&c| F2Dot14::from_bits(c)).collect();
    let location = LocationRef::new(&coords);
    let outlines = Outlines {
        glyphs: font.outline_glyphs(),
        location,
    };
    // Font units (y up) to device pixels (y down) about the glyph's origin
    // at its sub-pixel offset, with the faux italic's shear (`x + skew * y`
    // in the y-up space, as the atlas shears an outline).
    let s = spec.size / upem as f32;
    let to_device = Transform::from_row(s, 0.0, spec.skew * s, -s, spec.x, 0.0);

    let mut bounds = Bounds::new(&outlines, to_device);
    // A graph skrifa cannot paint (a cycle, nesting past its depth limit, an
    // offset or format that does not read) is not a colour glyph: it is
    // drawn from its outline, as Chrome draws it and as the Vello fork's
    // `GlyphSources::get` chooses (#3155). The errors come from the table's
    // structure, so this pass, which reaches every paint the raster pass
    // will, finds any there is.
    if colour.paint(location, &mut bounds).is_err() {
        return Colr::NotColour;
    }
    let Some(reach) = bounds.union else {
        return Colr::Empty;
    };
    let limit = MAX_REACH_EM * spec.size;
    // An `8 em` box too large for an `f32` is far past `MAX_PIXELS` anyway.
    let Some(cap) = Rect::from_ltrb(-limit, -limit, limit, limit) else {
        return Colr::OverLimit;
    };
    let Some(reach) = reach.intersect(&cap) else {
        return Colr::Empty;
    };
    // In `f64`, so no size overflows the arithmetic before the cap rules on it.
    let (l, t) = (reach.left().floor() as f64, reach.top().floor() as f64);
    let (w, h) = (
        reach.right().ceil() as f64 - l,
        reach.bottom().ceil() as f64 - t,
    );
    if w < 1.0 || h < 1.0 {
        return Colr::Empty;
    }
    if w * h > MAX_PIXELS as f64 {
        return Colr::OverLimit;
    }
    let Some((left, top)) = device_origin(l, t) else {
        return Colr::OverLimit;
    };
    // Under `MAX_PIXELS`, the size fits a `u32` exactly.
    let (width, height) = (w as u32, h as u32);

    let palettes = font.color_palettes();
    let palette = palettes.get(0);
    let palette = palette.as_ref().map_or(&[][..], |p| p.colors());
    let to_pixmap = to_device.post_translate(-left as f32, -top as f32);
    let Some(mut painter) = raster::RasterPainter::new(
        &outlines,
        palette,
        spec.foreground,
        to_pixmap,
        width,
        height,
        MAX_LIVE_BYTES,
    ) else {
        // Only a raster over the byte budget before it draws gets here.
        return Colr::OverLimit;
    };
    // The bounds pass painted this graph without an error, so this one
    // does too; `finish` still closes anything an aborted graph left open.
    let _ = colour.paint(location, &mut painter);
    let Some(pixmap) = painter.finish() else {
        return Colr::OverLimit;
    };
    let data = pixmap.take();
    if data.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return Colr::Empty;
    }
    Colr::Image(ColrImage {
        left,
        top: -top,
        width,
        height,
        data,
    })
}

/// The raster's top-left pixel, from the floored `f64` origin, or `None` when
/// it is too far from the glyph origin to negate safely in an `i32`.
///
/// `MAX_PIXELS` bounds a raster's size, not its position: at a huge font size a
/// small clip can sit billions of pixels away. `as` would saturate such a value
/// to `i32::MIN`, whose negation (the pixmap translation, the image's `top`)
/// overflows.
fn device_origin(left: f64, top: f64) -> Option<(i32, i32)> {
    const MAX_ORIGIN: f64 = (1u32 << 30) as f64;
    if !(left.abs() <= MAX_ORIGIN && top.abs() <= MAX_ORIGIN) {
        return None;
    }
    Some((left as i32, top as i32))
}

/// `t`'s inverse, or `None` for a transform that collapses the plane (a
/// `PaintScale(0)`, a flattened skew) or is not finite: what every site that
/// maps device pixels back into paint space, or decides whether a paint
/// under `t` can reach a pixel, asks. Such a transform draws nothing, as
/// Skia draws nothing under a non-invertible matrix, and a clip under it
/// lets nothing through.
///
/// tiny-skia's own [`Transform::invert`] is not enough: for a scale and
/// translate it divides by the scale with no check, so a zero scale comes
/// back as `Some` with infinite entries, and every pixel then maps to NaN.
pub(super) fn inverse(t: Transform) -> Option<Transform> {
    let det = t.sx as f64 * t.sy as f64 - t.kx as f64 * t.ky as f64;
    if !(t.is_finite() && det.is_finite() && det != 0.0) {
        return None;
    }
    t.invert().filter(Transform::is_finite)
}

/// The face's outlines, read unhinted in font units at the run's variation
/// location: what a paint graph clips to and fills.
pub(super) struct Outlines<'a> {
    glyphs: skrifa::outline::OutlineGlyphCollection<'a>,
    location: LocationRef<'a>,
}

impl Outlines<'_> {
    /// Glyph `id`'s outline in font units, `None` for a glyph with none.
    pub(super) fn path(&self, id: GlyphId) -> Option<Path> {
        let glyph = self.glyphs.get(id)?;
        let mut pen = Pen(PathBuilder::new());
        glyph
            .draw(
                DrawSettings::unhinted(Size::unscaled(), self.location),
                &mut pen,
            )
            .ok()?;
        pen.0.finish()
    }
}

struct Pen(PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, cy0, cx1, cy1, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// The device-space area a paint graph can draw in: the union of every clip
/// in force (each intersected with the ones around it). A fill reaches only
/// what its clips let through, so the union bounds every pixel drawn; a
/// fill under no clip at all (which the spec's clip boxes and glyph paints
/// leave to a malformed graph) adds nothing.
struct Bounds<'a> {
    outlines: &'a Outlines<'a>,
    transforms: Vec<Transform>,
    /// Each clip in force, intersected with those outside it; `None` for
    /// one that lets nothing through.
    clips: Vec<Option<Rect>>,
    union: Option<Rect>,
}

impl<'a> Bounds<'a> {
    fn new(outlines: &'a Outlines<'a>, transform: Transform) -> Self {
        Self {
            outlines,
            transforms: vec![transform],
            clips: Vec::new(),
            union: None,
        }
    }

    fn push_clip_path(&mut self, path: Option<Path>) {
        let t = *self.transforms.last().unwrap_or(&Transform::identity());
        // A transform that collapses the plane lets nothing through.
        let rect = path
            .filter(|_| inverse(t).is_some())
            .and_then(|p| p.transform(t))
            .map(|p| p.bounds());
        let active = match (self.clips.last(), rect) {
            (_, None) | (Some(None), _) => None,
            (None, Some(r)) => Some(r),
            (Some(Some(outer)), Some(r)) => outer.intersect(&r),
        };
        if let Some(a) = active {
            self.union = Some(match self.union {
                None => a,
                Some(u) => Rect::from_ltrb(
                    u.left().min(a.left()),
                    u.top().min(a.top()),
                    u.right().max(a.right()),
                    u.bottom().max(a.bottom()),
                )
                .unwrap_or(u),
            });
        }
        self.clips.push(active);
    }
}

impl ColorPainter for Bounds<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        let t = self
            .transforms
            .last()
            .unwrap_or(&Transform::identity())
            .pre_concat(Transform::from_row(
                transform.xx,
                transform.yx,
                transform.xy,
                transform.yy,
                transform.dx,
                transform.dy,
            ));
        self.transforms.push(t);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let path = self.outlines.path(glyph_id);
        self.push_clip_path(path);
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let path = Rect::from_ltrb(
            clip_box.x_min,
            clip_box.y_min,
            clip_box.x_max,
            clip_box.y_max,
        )
        .map(PathBuilder::from_rect);
        self.push_clip_path(path);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, _brush: Brush<'_>) {}

    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

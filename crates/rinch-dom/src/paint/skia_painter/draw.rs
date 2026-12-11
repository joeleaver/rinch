//! The painter's path and glyph drawing: fills, erases, repeating tiles,
//! strokes and glyph runs.

use peniko::color::AlphaColor;
use peniko::kurbo::{Affine, Stroke as KurboStroke};
use peniko::{Brush, Fill, FontData};

use tiny_skia::{Paint, Transform};

use crate::paint::glyph_atlas::{GlyphMask, Looked, RunSpec, atlas_scale, place};
use crate::paint::painter::{GlyphSynthesis, PaintGlyph, PaintShape};

use super::TinySkiaPainter;
use super::convert::{
    affine_to_transform, brush_to_paint, close_explicitly, explicit_rect, shape_to_path,
    to_fill_rule, to_skia_stroke,
};
use super::device_rect::{DEVICE_PAD, DeviceRect, device_rect_within};
use super::glyph_blit::{blit_glyph, snap_pattern_phase};

impl TinySkiaPainter {
    /// `Painter::fill` once the brush is a tiny-skia paint: the shared tail
    /// of `fill` and `fill_repeating` (#468).
    pub(super) fn fill_with_paint(
        &mut self,
        fill: Fill,
        transform: Affine,
        paint: &Paint<'_>,
        shape: &PaintShape,
    ) {
        let Some(path) = shape_to_path(shape) else {
            return;
        };
        // Skip degenerate paths that tiny-skia can't fill (warns on zero-area).
        // Use || since a zero-height horizontal line or zero-width vertical line
        // has no fillable area either.
        let bounds = path.bounds();
        if bounds.width() < 0.001 || bounds.height() < 0.001 {
            return;
        }
        let ts = affine_to_transform(transform);
        let fill_rule = to_fill_rule(fill);
        self.touch_local(
            bounds.left(),
            bounds.top(),
            bounds.right(),
            bounds.bottom(),
            ts,
        );
        // tiny-skia writes no pixel outside the floor/ceil of the path's
        // device bounds, and maps an axis-aligned path's points with the same
        // `x * sx + tx` `from_local` maps its corners with, so no pad is
        // needed there; under rotation or skew the corners' box is only an
        // over-estimate up to rounding, so it is padded.
        let pad = if ts.kx == 0.0 && ts.ky == 0.0 {
            0.0
        } else {
            DEVICE_PAD
        };
        let masked = self.draw_is_masked(
            bounds.left(),
            bounds.top(),
            bounds.right(),
            bounds.bottom(),
            ts,
            pad,
        );
        let mask = self.clip_mask.as_ref().filter(|_| masked).map(|m| &m.mask);
        self.pixmap.fill_path(&path, paint, fill_rule, ts, mask);
    }
}

impl TinySkiaPainter {
    pub(super) fn fill_impl(
        &mut self,
        fill: Fill,
        transform: Affine,
        brush: &Brush,
        shape: &PaintShape,
    ) {
        // A fully transparent solid fill writes no pixel — `SourceOver` at
        // alpha 0 leaves the destination exactly as it found it — so
        // rasterising it is cost with no output, and the cost is proportional
        // to the shape. The guard belongs here rather than at any one caller:
        // `transparent` is `background-color`'s initial value, so it arrives
        // from every element on every page, and it arrives the same way from
        // border colours, text-decoration and the render-surface backdrop.
        if let Brush::Solid(color) = brush
            && color.components[3] <= 0.0
        {
            return;
        }
        let Some(paint) = brush_to_paint(brush) else {
            return;
        };
        self.fill_with_paint(fill, transform, &paint, shape);
    }

    /// In place, with no layer: an opaque anti-aliased fill blended
    /// `destination-out` straight into the target through the clip mask.
    ///
    /// **Fast path** (review of #1883): a square rect under no rotation or
    /// skew, with no clip mask in force wherever it lands, is written
    /// `Source` transparent — the same pixels (`lerp(dst, 0, coverage)` is
    /// `dst * (1 - coverage)`), at the cost of a row fill instead of a
    /// blended path: about 0.16 ms against 3.6–5.3 ms for a 1080p game
    /// frame. Counted in [`SkiaPainterStats::rect_erases`](super::SkiaPainterStats::rect_erases).
    pub(super) fn erase_impl(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        let ts = affine_to_transform(transform);
        if let PaintShape::Rect(r) = shape
            && !self.reference_mode
            && ts.kx == 0.0
            && ts.ky == 0.0
            && ts.sx > 0.0
            && ts.sy > 0.0
            && let Some(rect) =
                tiny_skia::Rect::from_ltrb(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32)
        {
            let (w, h) = (self.pixmap.width(), self.pixmap.height());
            let (x0, y0, x1, y1) = (rect.left(), rect.top(), rect.right(), rect.bottom());
            let unmasked = !self.draw_is_masked(x0, y0, x1, y1, ts, 0.0)
                || self.clip_mask.as_ref().is_some_and(|m| {
                    device_rect_within(
                        DeviceRect::from_local(x0, y0, x1, y1, ts, 1.0, w, h),
                        m.full,
                    )
                });
            if unmasked {
                self.touch_local(x0, y0, x1, y1, ts);
                let mut paint = Paint {
                    anti_alias: true,
                    blend_mode: tiny_skia::BlendMode::Source,
                    ..Paint::default()
                };
                paint.set_color_rgba8(0, 0, 0, 0);
                self.pixmap.fill_rect(rect, &paint, ts, None);
                self.stats.rect_erases += 1;
                return;
            }
        }
        let mut paint = Paint {
            anti_alias: true,
            blend_mode: tiny_skia::BlendMode::DestinationOut,
            ..Paint::default()
        };
        paint.set_color_rgba8(0, 0, 0, 255);
        self.fill_with_paint(fill, transform, &paint, shape);
    }

    pub(super) fn fill_repeating_impl(
        &mut self,
        fill: Fill,
        transform: Affine,
        tile: &crate::paint::painter::RepeatTile<'_>,
        shape: &PaintShape,
    ) {
        let premultiplied;
        let bytes = if tile.premultiplied {
            tile.pixels.data()
        } else {
            premultiplied = crate::image_cache::premultiply_rgba(tile.pixels.data());
            &premultiplied[..]
        };
        let Some(pixmap) = tiny_skia::PixmapRef::from_bytes(bytes, tile.width, tile.height) else {
            return;
        };
        let quality = if tile.smooth {
            tiny_skia::FilterQuality::Bilinear
        } else {
            tiny_skia::FilterQuality::Nearest
        };
        let mut pattern_ts = affine_to_transform(tile.transform);
        if !tile.smooth {
            // Nearest: the tile grid on whole device pixels (#2254).
            pattern_ts = snap_pattern_phase(affine_to_transform(transform), pattern_ts);
        } else {
            // tiny-skia samples a pattern whose image-to-device map is a pure
            // translation nearest, fractional or not (`Pattern::push_stages`),
            // so a tile at a fractional device position (#1151) would be
            // drawn rounded, with no blended edge. One ulp of scale keeps it
            // bilinear: under 0.002px of drift across 10,000 device px.
            let total = affine_to_transform(transform).pre_concat(pattern_ts);
            if total.is_translate() {
                pattern_ts.sx = f32::from_bits(pattern_ts.sx.to_bits() + 1);
            }
        }
        let paint = Paint {
            shader: tiny_skia::Pattern::new(
                pixmap,
                tiny_skia::SpreadMode::Repeat,
                quality,
                1.0,
                pattern_ts,
            ),
            anti_alias: true,
            ..Paint::default()
        };
        self.fill_with_paint(fill, transform, &paint, shape);
    }

    pub(super) fn stroke_impl(
        &mut self,
        stroke: &KurboStroke,
        transform: Affine,
        brush: &Brush,
        shape: &PaintShape,
    ) {
        let Some(paint) = brush_to_paint(brush) else {
            return;
        };
        let Some(path) = shape_to_path(shape) else {
            return;
        };
        // Skip empty paths — stroke_path internally converts to fill_path
        // which warns on zero-area results
        if path.bounds().width() < 0.001 && path.bounds().height() < 0.001 {
            return;
        }
        let ts = affine_to_transform(transform);
        let sk_stroke = to_skia_stroke(stroke);
        // How far a stroke can reach past its path, in path space: half the
        // width, times the miter limit where a miter join can spike (a square
        // cap reaches `sqrt 2` half-widths, which `1.5` covers).
        let reach = sk_stroke.width * 0.5 * sk_stroke.miter_limit.max(1.5);
        let b = path.bounds();
        let (x0, y0) = (b.left() - reach, b.top() - reach);
        let (x1, y1) = (b.right() + reach, b.bottom() + reach);
        if self.touched.is_some() {
            self.touch_local(x0, y0, x1, y1, ts);
        }
        let masked = self.draw_is_masked(x0, y0, x1, y1, ts, DEVICE_PAD);
        let mask = self.clip_mask.as_ref().filter(|_| masked).map(|m| &m.mask);
        // A stroke at most one device pixel wide is drawn by tiny-skia as an
        // anti-aliased hairline (`treat_as_hairline`), and its hairline scan
        // converter smears a path's *implicit* closing segment over two
        // pixels: a uniform `border: 1px` (a stroked closed rect) drew its
        // left edge half into the page (#2344). An explicit `line_to` back to
        // the contour's start draws that edge as every other one. The
        // hairline itself is kept: Chrome draws thin strokes the same way
        // (an SVG 1px circle, a 0.1px line), where a filled outline would
        // not.
        let res_scale = tiny_skia::PathStroker::compute_resolution_scale(&ts);
        if sk_stroke.width * res_scale <= 1.0 {
            // A rect (the border and outline fast paths) is built closed
            // explicitly in one go; any other shape is rebuilt only when
            // one of its contours closes away from its start.
            let closed = match shape {
                PaintShape::Rect(r) => explicit_rect(r),
                _ => close_explicitly(&path),
            };
            if let Some(closed) = closed {
                self.pixmap
                    .stroke_path(&closed, &paint, &sk_stroke, ts, mask);
                return;
            }
        }
        self.pixmap.stroke_path(&path, &paint, &sk_stroke, ts, mask);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_glyphs_impl(
        &mut self,
        font: &FontData,
        font_size: f32,
        transform: Affine,
        synthesis: GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[PaintGlyph],
    ) {
        // Resolve brush color (only solid colors for now)
        let color = match brush {
            Brush::Solid(c) => *c,
            _ => AlphaColor::new([0.0, 0.0, 0.0, 1.0]), // fallback to black
        };
        let rgba = color.to_rgba8();
        let rgba = [rgba.r, rgba.g, rgba.b, rgba.a];

        // On the atlas's grid (#2286): under no rotation, skew or uneven
        // scale, each glyph is the mask for its device size and sub-pixel
        // bucket, blitted at a whole device pixel. Otherwise the bucket-0
        // mask at the run's size, placed through the transform, as this
        // painter always drew.
        let scale = atlas_scale(transform);
        // This thread's text-rasterization policy (#2286 stage 1): hinting,
        // and the stem darkening of light text, in device pixels. On the
        // atlas's grid the mask is rasterised at the device size, so it takes
        // the device amount; off it, the bucket-0 mask is drawn through
        // `transform`, which scales it, so it takes the amount over that
        // scale.
        let policy = crate::paint::text_rasterization::thread_policy();
        let device = policy.run_darkening_px(brush, font_size, transform);
        let embolden = match scale {
            Some(_) => device,
            None => {
                let s = crate::paint::text_rasterization::device_scale(transform) as f32;
                if device > 0.0 && s > 0.0 {
                    device / s
                } else {
                    0.0
                }
            }
        };
        // The run's faux bold and italic (#2296), rasterised into its masks:
        // the emboldening is in the run's units, so the device amount on the
        // grid; the skew is a shape, the same at any size.
        let spec = RunSpec {
            font,
            size: scale.map_or(font_size, |s| (font_size as f64 * s) as f32),
            hint: hint && policy.hint(),
            embolden,
            synthetic_bold: match scale {
                Some(s) if synthesis.embolden != 0.0 => (synthesis.embolden as f64 * s) as f32,
                _ => synthesis.embolden,
            },
            skew: synthesis.skew,
            coords: normalized_coords,
            // Subpixel masks on the device grid, outside any layer, where the
            // policy asks for them (#2286 stage 3), as the GPU painter
            // decides; blitted per channel only over an opaque pixel.
            lcd: if scale.is_some() && self.subpixel_text && self.layer_marks.is_empty() {
                policy.lcd_mode()
            } else {
                None
            },
            // A COLR glyph's foreground layers (#3151); the alpha is the
            // blit's.
            foreground: [rgba[0], rgba[1], rgba[2]],
        };
        let mut keys = std::mem::take(&mut self.glyph_keys);
        keys.clear();
        let mut origins = std::mem::take(&mut self.glyph_origins);
        origins.clear();
        for g in glyphs {
            if scale.is_some() {
                let p = transform * peniko::kurbo::Point::new(g.x as f64, g.y as f64);
                let pl = place(p.x, p.y);
                keys.push((g.id, pl.bucket));
                origins.push((pl.x as f32, pl.y as f32));
            } else {
                keys.push((g.id, 0));
                origins.push((g.x, g.y));
            }
        }
        let ts = match scale {
            Some(_) => Transform::identity(),
            None => affine_to_transform(transform),
        };
        let atlas = self.atlas.clone();
        let mut atlas = atlas.borrow_mut();
        let Self {
            pixmap,
            clip_mask,
            touched,
            glyph_scratch,
            stats,
            reference_mode,
            ..
        } = self;
        let mut blit = |i: usize, mask: Option<&GlyphMask>| {
            if let Some(m) = mask {
                let (x, y) = origins[i];
                blit_glyph(
                    pixmap,
                    clip_mask.as_ref(),
                    touched,
                    glyph_scratch,
                    m,
                    x + m.left as f32,
                    y - m.top as f32,
                    ts,
                    rgba,
                );
            }
        };
        if *reference_mode {
            for (i, &(id, bucket)) in keys.iter().enumerate() {
                stats.atlas.misses += 1;
                let mask = atlas.rasterise_uncached(&spec, id, bucket);
                blit(i, mask.as_ref());
            }
        } else {
            // A font swash cannot read draws nothing here, as it always did.
            let _ = atlas.lookup(&spec, &keys, false, &mut stats.atlas, |i, looked| {
                if let Looked::Mask(m) = looked {
                    blit(i, Some(m));
                }
            });
        }
        self.glyph_keys = keys;
        self.glyph_origins = origins;
    }
}

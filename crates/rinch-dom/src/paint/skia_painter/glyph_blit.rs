//! Glyph and image placement on the device grid, and the glyph blitters
//! (coverage, subpixel, premultiplied and colour glyph images).

use tiny_skia::{Mask, Pixmap, PixmapPaint, PixmapRef, Transform};

use crate::paint::glyph_atlas::{GlyphMask, MaskKind};

#[cfg(test)]
use super::TinySkiaPainter;
use super::clip::ClipMask;
use super::convert::premultiply_channel;
use super::device_rect::{DEVICE_PAD, DeviceRect, Touched};

/// Where a cached glyph image goes: `transform` after a translation to the
/// image's top-left corner `(gx, gy)`.
///
/// The image is `width` x `height` texels, and goes where
/// [`snap_image_placement`] puts it: on an axis-aligned result its edges are
/// rounded to whole device pixels, half up, which for a plain translation
/// (every glyph not under a CSS transform) is where nearest-neighbour
/// sampling would put it anyway. Left to tiny-skia, a translation of exactly
/// `k + 0.5` covers pixels from `k + 1` but samples the image's row (or
/// column) 1 there: row 0 is never drawn and the last row is drawn twice,
/// which cut the tops (and the left edge) off text that layout centred on a
/// half pixel (#2251). Under a scale the same edge rounding keeps every
/// texel's share (#2254). `half_pixel_glyph_blit_tests` is the fixture. A
/// rotated or skewed result is drawn as it is.
pub(super) fn glyph_placement(
    transform: Transform,
    gx: f32,
    gy: f32,
    width: u32,
    height: u32,
) -> Transform {
    snap_image_placement(
        transform.pre_concat(Transform::from_translate(gx, gy)),
        width,
        height,
    )
}

/// Where a `width` x `height` image drawn under `ts` with nearest sampling
/// lands: on an axis-aligned `ts` (no rotation or skew; any scale, flips
/// included), each edge of the image's device rect is rounded to a whole
/// pixel, half up, and the image is stretched to exactly that rect (#2254).
///
/// This is #2251's glyph fix ([`glyph_placement`]) for everything else
/// `draw_pixmap` places. tiny-skia fills the rect's pixels by rounding its
/// edges and samples the texel under each pixel's centre, so at a `k + 0.5`
/// edge the first pixel's centre falls on the boundary between texels 0
/// and 1 and takes texel 1: row (or column) 0 is never drawn and the last one
/// is drawn twice. Scaled, the same skew of the sampling grid draws the first
/// texel once and the last one three times at `scale(2)`. With whole-pixel
/// edges the first pixel samples texel 0 and the last the last texel; at a
/// whole-number scale every pixel centre falls inside a texel and each texel
/// gets exactly its share (at other scales nearest sampling still puts some
/// centres on texel boundaries, as it would at a whole-pixel origin). A
/// scale-1 image is a plain translation again, which
/// [`TinySkiaPainter::copy_opaque_image`](super::TinySkiaPainter::copy_opaque_image) can copy. Chrome rounds a replaced
/// element's layout position to device pixels the same way; it does not snap
/// a CSS transform's own translation (`translate(0.5px, 0.5px)` blends the
/// edge pixels there), which this painter, sampling nearest, rounds too.
///
/// A rect that would round to nothing on an axis, and a rotated or skewed
/// `ts`, keep `ts` as it is.
pub(super) fn snap_image_placement(ts: Transform, width: u32, height: u32) -> Transform {
    if ts.kx != 0.0 || ts.ky != 0.0 {
        return ts;
    }
    let round = |v: f32| (v + 0.5).floor();
    let (x0, y0) = (round(ts.tx), round(ts.ty));
    let x1 = round(width as f32 * ts.sx + ts.tx);
    let y1 = round(height as f32 * ts.sy + ts.ty);
    if x1 == x0
        || y1 == y0
        || !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite())
    {
        return ts;
    }
    Transform::from_row(
        (x1 - x0) / width as f32,
        0.0,
        0.0,
        (y1 - y0) / height as f32,
        x0,
        y0,
    )
}

/// Draw `src` where `ts` places it, as `draw_pixmap` does.
///
/// A glyph off any CSS transform is placed by a whole-pixel translation
/// ([`glyph_placement`] rounds it there). Handed to `draw_pixmap` as a
/// transform, tiny-skia fills the image's rect as a path, and building that
/// path allocates (a `PathBuilder` and its points, then the edges): about
/// five allocations a glyph, so 4,000 a frame on a dashboard repainting a few
/// hundred glyphs (#3316). The same translation given as `draw_pixmap`'s
/// integer offset, with the identity transform, takes its rect fill, which
/// allocates nothing; the pattern's total transform, and so every pixel, is
/// the same (`a_whole_pixel_placement_draws_what_the_transform_draws` pins
/// it). Anything else, and a pixmap large enough for tiny-skia's tiler, goes
/// the general way.
pub(super) fn draw_placed(
    pixmap: &mut Pixmap,
    src: PixmapRef,
    paint: &PixmapPaint,
    ts: Transform,
    clip: Option<&Mask>,
) {
    match whole_pixel_offset(ts) {
        Some((x, y)) => pixmap.draw_pixmap(x, y, src, paint, Transform::identity(), clip),
        None => pixmap.draw_pixmap(0, 0, src, paint, ts, clip),
    }
}

/// `ts` as a whole-pixel offset, when it is only one. An offset past 8191 px
/// is left to the transform: it is never on any pixmap rinch draws, and the
/// bound keeps `as i32` far from saturating. (Whether tiny-skia tiles depends
/// on the destination's size, not on the offset; both routes handle that.)
fn whole_pixel_offset(ts: Transform) -> Option<(i32, i32)> {
    const LIMIT: f32 = 8191.0;
    let plain = ts.sx == 1.0 && ts.sy == 1.0 && ts.kx == 0.0 && ts.ky == 0.0;
    let whole = ts.tx.fract() == 0.0 && ts.ty.fract() == 0.0;
    let near = ts.tx.abs() <= LIMIT && ts.ty.abs() <= LIMIT;
    (plain && whole && near).then_some((ts.tx as i32, ts.ty as i32))
}

/// The pattern transform of a nearest-sampled repeating tile, with its phase
/// moved onto the device grid (#2254): under an axis-aligned fill transform,
/// the tile grid's device origin is rounded to a whole pixel, half up, so no
/// pixel centre falls on a texel boundary — the case where `draw_pixmap`'s
/// nearest sample takes the texel after it. `pattern_ts` maps the tile into
/// the shape's space and `transform` the shape onto the device.
pub(super) fn snap_pattern_phase(transform: Transform, pattern_ts: Transform) -> Transform {
    let total = transform.pre_concat(pattern_ts);
    if transform.kx != 0.0
        || transform.ky != 0.0
        || transform.sx == 0.0
        || transform.sy == 0.0
        || total.kx != 0.0
        || total.ky != 0.0
    {
        return pattern_ts;
    }
    let dx = (total.tx + 0.5).floor() - total.tx;
    let dy = (total.ty + 0.5).floor() - total.ty;
    let mut snapped = pattern_ts;
    snapped.tx += dx / transform.sx;
    snapped.ty += dy / transform.sy;
    snapped
}

/// Blit one atlas mask with its top-left at `(gx, gy)` under `transform`
/// (the identity on the atlas's grid): a coverage mask in `rgba`, a colour
/// glyph as it is at `rgba`'s alpha. Records the pixels written in `touched`.
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_glyph(
    pixmap: &mut Pixmap,
    clip: Option<&ClipMask>,
    touched: &mut Option<Touched>,
    scratch: &mut Vec<u8>,
    g: &GlyphMask,
    gx: f32,
    gy: f32,
    ts: Transform,
    rgba: [u8; 4],
) {
    if let Some(t) = touched.as_mut() {
        let (w, h) = (pixmap.width(), pixmap.height());
        let r = DeviceRect::from_local(
            gx,
            gy,
            gx + g.width as f32,
            gy + g.height as f32,
            ts,
            DEVICE_PAD,
            w,
            h,
        );
        let r = match clip {
            Some(m) => r.intersect(m.bounds),
            None => r,
        };
        t.add(r);
    }
    let mask = clip.map(|m| &m.mask);
    match g.kind {
        MaskKind::Color {
            premultiplied: true,
        } => blit_premultiplied_into(
            pixmap, mask, &g.data, g.width, g.height, gx, gy, ts, rgba[3],
        ),
        MaskKind::Color {
            premultiplied: false,
        } => blit_color_glyph_into(
            pixmap, mask, scratch, &g.data, g.width, g.height, gx, gy, ts,
        ),
        MaskKind::Coverage => blit_alpha_mask_into(
            pixmap, mask, scratch, &g.data, g.width, g.height, gx, gy, rgba, ts,
        ),
        // Only ever on the device grid (`ts` the identity, `gx`/`gy` whole
        // pixels): a run off it is rasterised grey.
        MaskKind::Subpixel => blit_subpixel_mask_into(
            pixmap,
            mask,
            g,
            (gx + ts.tx).round() as i32,
            (gy + ts.ty).round() as i32,
            rgba,
        ),
    }
}

/// Blit a subpixel (LCD) mask at the whole device pixel `(x0, y0)` in the
/// straight-alpha colour `rgba`, through the clip `clip` (#2286 stage 3).
///
/// Over an opaque pixel each channel takes the colour by its own coverage,
/// `d + (colour - d) * cov * alpha * clip`; over any other pixel the mask
/// paints its grey coverage (the mean of the three) source-over, as there
/// is no alpha per channel to keep. The GPU's mask mode 2 does the same
/// (`fine.wgsl`'s `lcd_composite`), in `f32`, as this does before rounding.
pub(super) fn blit_subpixel_mask_into(
    pixmap: &mut Pixmap,
    clip: Option<&Mask>,
    g: &GlyphMask,
    x0: i32,
    y0: i32,
    [cr, cg, cb, ca]: [u8; 4],
) {
    if ca == 0 {
        return;
    }
    let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
    let alpha = ca as f32 / 255.0;
    let colour = [cr as f32, cg as f32, cb as f32];
    let clip_data = clip.map(|m| (m.data(), m.width() as i32));
    let data = pixmap.data_mut();
    for my in 0..g.height as i32 {
        let y = y0 + my;
        if y < 0 || y >= ph {
            continue;
        }
        for mx in 0..g.width as i32 {
            let x = x0 + mx;
            if x < 0 || x >= pw {
                continue;
            }
            let i = (my * g.width as i32 + mx) as usize * 3;
            let cov = [g.data[i], g.data[i + 1], g.data[i + 2]];
            if cov == [0, 0, 0] {
                continue;
            }
            let k = match clip_data {
                Some((m, mw)) => m[(y * mw + x) as usize] as f32 / 255.0,
                None => 1.0,
            };
            if k == 0.0 {
                continue;
            }
            let d = (y * pw + x) as usize * 4;
            let px = &mut data[d..d + 4];
            if px[3] == 255 {
                for c in 0..3 {
                    let a = cov[c] as f32 / 255.0 * alpha * k;
                    let v = px[c] as f32 + (colour[c] - px[c] as f32) * a;
                    px[c] = v.round().clamp(0.0, 255.0) as u8;
                }
            } else {
                let a = crate::paint::glyph_atlas::grey_of(cov) as f32 / 255.0 * alpha * k;
                for c in 0..3 {
                    let v = px[c] as f32 * (1.0 - a) + colour[c] * a;
                    px[c] = v.round().clamp(0.0, 255.0) as u8;
                }
                let v = px[3] as f32 * (1.0 - a) + 255.0 * a;
                px[3] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Blit an alpha mask glyph onto `pixmap` with the given straight-alpha
/// colour.
///
/// The glyph is coloured into `scratch` (reused across glyphs, so no
/// allocation per glyph) and drawn with `draw_pixmap()`, so that the full
/// transform (including rotation/skew) is applied by tiny-skia.
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_alpha_mask_into(
    pixmap: &mut Pixmap,
    clip: Option<&Mask>,
    scratch: &mut Vec<u8>,
    mask_data: &[u8],
    glyph_w: u32,
    glyph_h: u32,
    gx: f32,
    gy: f32,
    [cr, cg, cb, ca]: [u8; 4],
    transform: Transform,
) {
    if glyph_w == 0 || glyph_h == 0 {
        return;
    }
    let n = (glyph_w * glyph_h) as usize;
    scratch.clear();
    scratch.resize(n * 4, 0);

    for (i, &alpha) in mask_data.iter().enumerate().take(n) {
        if alpha == 0 {
            continue;
        }
        // Combine glyph alpha with brush alpha → premultiplied RGBA
        let a = ((alpha as u16 * ca as u16 + 127) / 255) as u8;
        if a == 0 {
            continue;
        }
        let idx = i * 4;
        scratch[idx] = premultiply_channel(cr, a);
        scratch[idx + 1] = premultiply_channel(cg, a);
        scratch[idx + 2] = premultiply_channel(cb, a);
        scratch[idx + 3] = a;
    }

    let Some(src) = PixmapRef::from_bytes(scratch, glyph_w, glyph_h) else {
        return;
    };
    // Compose the transform: first translate to glyph position, then apply the node transform
    let ts = glyph_placement(transform, gx, gy, glyph_w, glyph_h);
    draw_placed(pixmap, src, &PixmapPaint::default(), ts, clip);
}

/// Blit an already premultiplied RGBA glyph (a scaled colour bitmap strike,
/// #804) onto `pixmap`, at the text colour's alpha `alpha`: a colour glyph
/// ignores the colour's channels but not its alpha, so `color: transparent`
/// hides it and `rgba(…, .5)` halves it, as Chrome and Vello draw it.
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_premultiplied_into(
    pixmap: &mut Pixmap,
    clip: Option<&Mask>,
    data: &[u8],
    glyph_w: u32,
    glyph_h: u32,
    gx: f32,
    gy: f32,
    transform: Transform,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    let Some(src) = PixmapRef::from_bytes(data, glyph_w, glyph_h) else {
        return;
    };
    let paint = PixmapPaint {
        opacity: alpha as f32 / 255.0,
        ..PixmapPaint::default()
    };
    let ts = glyph_placement(transform, gx, gy, glyph_w, glyph_h);
    draw_placed(pixmap, src, &paint, ts, clip);
}

/// Blit a color (RGBA) glyph onto `pixmap`, converting it to premultiplied
/// alpha in `scratch` first.
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_color_glyph_into(
    pixmap: &mut Pixmap,
    clip: Option<&Mask>,
    scratch: &mut Vec<u8>,
    rgba_data: &[u8],
    glyph_w: u32,
    glyph_h: u32,
    gx: f32,
    gy: f32,
    transform: Transform,
) {
    if glyph_w == 0 || glyph_h == 0 {
        return;
    }
    let pixel_count = (glyph_w * glyph_h) as usize;
    scratch.clear();
    scratch.resize(pixel_count * 4, 0);

    for i in 0..pixel_count.min(rgba_data.len() / 4) {
        let src_idx = i * 4;
        let sr = rgba_data[src_idx];
        let sg = rgba_data[src_idx + 1];
        let sb = rgba_data[src_idx + 2];
        let sa = rgba_data[src_idx + 3];

        if sa == 0 {
            continue;
        }

        let dst_idx = i * 4;
        if sa == 255 {
            scratch[dst_idx] = sr;
            scratch[dst_idx + 1] = sg;
            scratch[dst_idx + 2] = sb;
            scratch[dst_idx + 3] = 255;
        } else {
            // Convert straight alpha to premultiplied
            scratch[dst_idx] = premultiply_channel(sr, sa);
            scratch[dst_idx + 1] = premultiply_channel(sg, sa);
            scratch[dst_idx + 2] = premultiply_channel(sb, sa);
            scratch[dst_idx + 3] = sa;
        }
    }

    let Some(src) = PixmapRef::from_bytes(scratch, glyph_w, glyph_h) else {
        return;
    };
    let ts = glyph_placement(transform, gx, gy, glyph_w, glyph_h);
    draw_placed(pixmap, src, &PixmapPaint::default(), ts, clip);
}

#[cfg(test)]
impl TinySkiaPainter {
    /// Blit an alpha mask glyph onto the pixmap with the given color.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_alpha_mask(
        &mut self,
        mask_data: &[u8],
        glyph_w: u32,
        glyph_h: u32,
        gx: f32,
        gy: f32,
        cr: u8,
        cg: u8,
        cb: u8,
        ca: u8,
        transform: Transform,
        _glyph_transform: Option<Transform>,
    ) {
        let clip = self.clip_mask.as_ref().map(|m| &m.mask);
        blit_alpha_mask_into(
            &mut self.pixmap,
            clip,
            &mut self.glyph_scratch,
            mask_data,
            glyph_w,
            glyph_h,
            gx,
            gy,
            [cr, cg, cb, ca],
            transform,
        );
    }

    /// Blit a color (RGBA) glyph onto the pixmap.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_color_glyph(
        &mut self,
        rgba_data: &[u8],
        glyph_w: u32,
        glyph_h: u32,
        gx: f32,
        gy: f32,
        transform: Transform,
        _glyph_transform: Option<Transform>,
    ) {
        let clip = self.clip_mask.as_ref().map(|m| &m.mask);
        blit_color_glyph_into(
            &mut self.pixmap,
            clip,
            &mut self.glyph_scratch,
            rgba_data,
            glyph_w,
            glyph_h,
            gx,
            gy,
            transform,
        );
    }
}

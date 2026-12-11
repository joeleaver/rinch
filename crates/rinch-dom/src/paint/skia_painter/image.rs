//! Images and raster blits: [`TinySkiaPainter::blit_rgba`], the opaque
//! image copy, and the `draw_image`/`draw_raster`/`draw_alpha_mask` draws.

use peniko::kurbo::Affine;

use tiny_skia::{Paint, PixmapPaint, PixmapRef, Transform};

use crate::paint::painter::PaintImage;

use super::TinySkiaPainter;
use super::clip::ClipMask;
use super::convert::{affine_to_transform, to_skia_color};
use super::device_rect::{DeviceRect, inner_span};
use super::glyph_blit::snap_image_placement;
use super::mask_view::{MaskView, mask_row_mut};

impl TinySkiaPainter {
    /// Blit RGBA pixel data into a destination rectangle on the surface.
    ///
    /// The source pixels are scaled to fit the destination rect. Pixels outside
    /// the surface bounds are clipped. Used for compositing RenderSurface frames
    /// (video, custom renderers) in the software path.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_rgba(
        &mut self,
        pixels: &[u8],
        src_w: u32,
        src_h: u32,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
    ) {
        if src_w == 0 || src_h == 0 || dst_w <= 0.0 || dst_h <= 0.0 {
            return;
        }
        let expected = (src_w * src_h * 4) as usize;
        if pixels.len() < expected {
            return;
        }
        self.touch_all();

        // Create a pixmap from the source RGBA data.
        // tiny-skia expects premultiplied alpha, so premultiply in-place.
        let mut premul = pixels[..expected].to_vec();
        for chunk in premul.as_chunks_mut::<4>().0 {
            let a = chunk[3] as u16;
            if a == 0 {
                chunk[0] = 0;
                chunk[1] = 0;
                chunk[2] = 0;
            } else if a < 255 {
                chunk[0] = ((chunk[0] as u16 * a + 128) / 255) as u8;
                chunk[1] = ((chunk[1] as u16 * a + 128) / 255) as u8;
                chunk[2] = ((chunk[2] as u16 * a + 128) / 255) as u8;
            }
        }

        let Some(src_pixmap) = PixmapRef::from_bytes(&premul, src_w, src_h) else {
            return;
        };

        // Compute transform: scale source to destination size, then translate
        let sx = dst_w / src_w as f32;
        let sy = dst_h / src_h as f32;
        let transform = Transform::from_scale(sx, sy).post_translate(dst_x, dst_y);

        self.pixmap.draw_pixmap(
            0,
            0,
            src_pixmap,
            &PixmapPaint {
                opacity: 1.0,
                blend_mode: tiny_skia::BlendMode::SourceOver,
                quality: tiny_skia::FilterQuality::Bilinear,
            },
            transform,
            None,
        );
    }

    /// Copy an opaque image straight into the surface, if the draw is one a
    /// copy reproduces **byte for byte**: no rotation or skew, a positive
    /// scale, destination edges on whole pixels, and no clip that is partial
    /// anywhere the image lands. Answers `false`, having drawn nothing, for any
    /// draw it cannot reproduce, which `draw_pixmap` then takes.
    ///
    /// Why it is exact: `draw_pixmap` fills the image's transformed rect
    /// without anti-aliasing (so, with whole-pixel edges, exactly the pixels
    /// `x0..x1 × y0..y1`), samples each with `FilterQuality::Nearest` in the
    /// high-precision pipeline — the pixel centre through the inverse
    /// transform, `(x + 0.5) * isx + ((y + 0.5) * ikx + itx)`, clamped to
    /// `[0, w - 1ulp]` and truncated — and blends it source-over, which for an
    /// alpha-255 pixel is the pixel. The same arithmetic, done once per column
    /// and once per row, is below; `skia_painter_oracle_tests` checks it
    /// against `draw_pixmap` over a spread of scales and offsets. At scale 1
    /// it is one `copy_from_slice` per row — for a 1080p `GameViewport` frame
    /// about seven times cheaper than premultiply plus `draw_pixmap` (#361).
    pub(super) fn copy_opaque_image(&mut self, image: &PaintImage<'_>, ts: Transform) -> bool {
        if ts.kx != 0.0 || ts.ky != 0.0 || ts.sx <= 0.0 || ts.sy <= 0.0 {
            return false;
        }
        let (iw, ih) = (image.width, image.height);
        let row = iw as usize * 4;
        if image.data.len() < row * ih as usize {
            return false;
        }
        let (sw, sh) = (self.pixmap.width(), self.pixmap.height());
        // `draw_pixmap` tiles a surface this big, translating per tile; the
        // copy does not model that.
        if sw > 8191 || sh > 8191 {
            return false;
        }
        // The destination rect's edges, as the fill computes them.
        let whole = |v: f32| {
            let r = v.round();
            ((v - r).abs() <= 1e-3).then_some(r as i64)
        };
        let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
            whole(ts.tx),
            whole(ts.ty),
            whole(iw as f32 * ts.sx + ts.tx),
            whole(ih as f32 * ts.sy + ts.ty),
        ) else {
            return false;
        };
        // The inverse `draw_pixmap` samples through (tiny-skia inverts the
        // pattern's transform, which is `ts`). No skew, so its cross terms are
        // (signed) zeros and each output column's source column is the same
        // on every row.
        let Some(inv) = ts.invert() else {
            return false;
        };
        if inv.kx != 0.0 || inv.ky != 0.0 {
            return false;
        }
        let (cx0, cy0) = (x0.max(0), y0.max(0));
        let (cx1, cy1) = (x1.min(sw as i64), y1.min(sh as i64));
        if cx0 >= cx1 || cy0 >= cy1 {
            return true; // wholly off the surface: nothing to draw
        }
        let mut dst = DeviceRect {
            x0: cx0 as u32,
            y0: cy0 as u32,
            x1: cx1 as u32,
            y1: cy1 as u32,
        };
        // Under a clip, a pixel is written exactly when its mask byte says so,
        // and that is reproducible only where the byte is 0 or 255. Inside the
        // mask's fully covered rect every byte is 255; the band between it and
        // the mask's bounds (a damage rect's one-pixel margin, say) is read,
        // and a single partial byte there declines the copy.
        let mut inner = dst;
        if let Some(m) = &self.clip_mask {
            dst = dst.intersect(m.bounds);
            if dst.is_empty() {
                return true; // wholly clipped away
            }
            inner = dst.intersect(m.full);
            let md = MaskView::new(&m.mask);
            for y in dst.y0..dst.y1 {
                let (a, b) = inner_span(inner, y, dst);
                let partial = |c: u8| c != 0 && c != 255;
                if md.row(y, dst.x0, a).any(partial) || md.row(y, b, dst.x1).any(partial) {
                    return false; // a partial clip: masked coverage is draw_pixmap's
                }
            }
        }
        self.stats.opaque_image_copies += 1;
        self.touch(dst);

        // Each destination column's source byte offset. At scale 1 that is
        // `x - x0`; otherwise `draw_pixmap`'s nearest sample, below.
        //
        // `ulp_sub` in tiny-skia's `gather_ix`: the last representable value
        // below the exclusive limit.
        let below = |v: f32| f32::from_bits(v.to_bits() - 1);
        let (wmax, hmax) = (below(iw as f32), below(ih as f32));
        let unscaled = ts.sx == 1.0 && ts.sy == 1.0;
        let columns: Vec<usize> = (dst.x0..dst.x1)
            .map(|x| {
                if unscaled {
                    return (x as i64 - x0) as usize * 4;
                }
                // `mad(r, sx, mad(g, kx, tx))` with `g * kx` a zero.
                let u = (x as f32 + 0.5) * inv.sx + inv.tx;
                u.max(0.0).min(wmax) as usize * 4
            })
            .collect();
        let stride = sw as usize * 4;
        let mask = self.clip_mask.as_ref().map(|m| MaskView::new(&m.mask));
        let data = self.pixmap.data_mut();
        for y in dst.y0..dst.y1 {
            let src_y = if unscaled {
                (y as i64 - y0) as usize
            } else {
                // `mad(r, ky, mad(g, sy, ty))` with `r * ky` a zero.
                let v = (y as f32 + 0.5) * inv.sy + inv.ty;
                v.max(0.0).min(hmax) as usize
            };
            let src_row = &image.data[src_y * row..][..row];
            let out_row = &mut data[y as usize * stride..][..stride];
            let (a, b) = if mask.is_some() {
                inner_span(inner, y, dst)
            } else {
                (dst.x0, dst.x1)
            };
            // The fully covered span: one copy at scale 1.
            if a < b {
                let (ca, cb) = ((a - dst.x0) as usize, (b - dst.x0) as usize);
                let out = &mut out_row[a as usize * 4..b as usize * 4];
                if unscaled {
                    out.copy_from_slice(&src_row[columns[ca]..columns[ca] + out.len()]);
                } else {
                    for (px, &c) in out.as_chunks_mut::<4>().0.iter_mut().zip(&columns[ca..cb]) {
                        px.copy_from_slice(&src_row[c..c + 4]);
                    }
                }
            }
            // The band outside it, where the mask is 0 or 255 (checked above).
            if let Some(md) = mask {
                for x in (dst.x0..a).chain(b.max(dst.x0)..dst.x1) {
                    if md.at(x as i64, y as i64) == 255 {
                        let c = columns[(x - dst.x0) as usize];
                        out_row[x as usize * 4..][..4].copy_from_slice(&src_row[c..c + 4]);
                    }
                }
            }
        }
        true
    }

    pub(super) fn draw_image_impl(&mut self, image: &PaintImage<'_>, transform: Affine) {
        if image.width == 0 || image.height == 0 {
            return;
        }

        // On whole device pixels, or a half-pixel edge loses the first row
        // or column (#2254).
        let ts = snap_image_placement(affine_to_transform(transform), image.width, image.height);
        // The copy samples nearest, so a bilinear draw (`Smooth`) never takes it.
        if image.opaque
            && image.sampling != crate::paint::painter::ImageSampling::Smooth
            && !self.reference_mode
            && self.copy_opaque_image(image, ts)
        {
            return;
        }

        // The premultiplied pixels: the image cache's copy when the image came
        // from one (computed on its first software paint and kept), the pixels
        // themselves when every one is opaque, otherwise made here, per draw —
        // a live frame source has no cache to keep it in.
        let cached = if self.reference_mode {
            None
        } else if image.opaque {
            Some(image.data)
        } else {
            image.decoded.map(|d| d.premultiplied())
        };
        let owned;
        let premul: &[u8] = match cached {
            Some(p) => p,
            None => {
                self.stats.image_premultiplies += 1;
                owned = if self.reference_mode {
                    reference_premultiply(image.data)
                } else {
                    crate::image_cache::premultiply_rgba(image.data)
                };
                &owned
            }
        };

        let Some(src) = PixmapRef::from_bytes(premul, image.width, image.height) else {
            return;
        };

        self.touch_local(0.0, 0.0, image.width as f32, image.height as f32, ts);
        // `PixmapPaint::default()` samples `FilterQuality::Nearest`: what
        // `image-rendering: pixelated`/`crisp-edges` asks for (#2098), and
        // also what `ImageSampling::Auto` has always drawn here (Chrome's
        // `auto` is smooth; this painter's is not), so the opaque copy above
        // stays exact for both. A minified draw (#2456, #2534) is bilinear
        // (`Smooth`): a mipmap level drawn the rest of the way down, or the
        // image itself below 1x; it never takes the opaque copy above.
        let paint = PixmapPaint {
            quality: if image.sampling == crate::paint::painter::ImageSampling::Smooth {
                tiny_skia::FilterQuality::Bilinear
            } else {
                tiny_skia::FilterQuality::Nearest
            },
            ..PixmapPaint::default()
        };
        let mask = self.clip_mask.as_ref().map(|m| &m.mask);
        self.pixmap.draw_pixmap(0, 0, src, &paint, ts, mask);
    }

    pub(super) fn draw_raster_impl(
        &mut self,
        image: &crate::paint::painter::RasterImage,
        x: i32,
        y: i32,
        opacity: f32,
    ) {
        let (width, height) = (image.width, image.height);
        let Some(src) = PixmapRef::from_bytes(image.pixels.data(), width, height) else {
            return;
        };
        let ts = Transform::from_translate(x as f32, y as f32);
        self.touch_local(0.0, 0.0, width as f32, height as f32, ts);
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            quality: tiny_skia::FilterQuality::Nearest,
            ..PixmapPaint::default()
        };
        let mask = self.clip_mask.as_ref().map(|m| &m.mask);
        self.pixmap
            .draw_pixmap(x, y, src, &paint, Transform::identity(), mask);
    }

    pub(super) fn draw_alpha_mask_impl(
        &mut self,
        mask: &[u8],
        width: u32,
        height: u32,
        color: peniko::color::AlphaColor<peniko::color::Srgb>,
        transform: Affine,
    ) {
        if width == 0 || height == 0 || mask.len() != (width * height) as usize {
            return;
        }
        // On whole device pixels, as an image is (#2254): a blurred shadow's
        // mask at a half pixel lost its first row and column.
        let ts = snap_image_placement(affine_to_transform(transform), width, height);
        // Not a cache, so taken in reference mode too (whose masks are
        // fresh allocations rather than pooled ones).
        if ts.sx == 1.0
            && ts.ky == 0.0
            && ts.kx == 0.0
            && ts.sy == 1.0
            && ts.tx.fract() == 0.0
            && ts.ty.fract() == 0.0
        {
            // On whole pixels: the coverage goes into a pooled mask over the
            // part of the image the clip in force can let through (#3314),
            // intersected with that clip, and the colour is filled through
            // it — tiny-skia's solid-colour mask fill, with no RGBA
            // intermediate at all.
            let (sw, sh) = (self.pixmap.width() as i64, self.pixmap.height() as i64);
            let (ox, oy, w, h) = (ts.tx as i64, ts.ty as i64, width as i64, height as i64);
            let (x0, y0) = (ox.max(0), oy.max(0));
            let (x1, y1) = ((ox + w).min(sw), (oy + h).min(sh));
            if x0 >= x1 || y0 >= y1 {
                return;
            }
            let mut bounds = DeviceRect {
                x0: x0 as u32,
                y0: y0 as u32,
                x1: x1 as u32,
                y1: y1 as u32,
            };
            if let Some(c) = self.clip_mask.as_ref().filter(|_| !self.reference_mode) {
                // Outside the clip's bounds its coverage is zero, so the
                // product is: nothing there to hold or fill. Reference mode
                // fills the whole image rect, as before #3314.
                bounds = bounds.intersect(c.bounds);
                if bounds.is_empty() {
                    return;
                }
            }
            let mut m = self.acquire_mask(bounds);
            {
                let clip = self.clip_mask.as_ref().map(|c| MaskView::new(&c.mask));
                for y in bounds.y0..bounds.y1 {
                    let src_at = ((y as i64 - oy) * w + (bounds.x0 as i64 - ox)) as usize;
                    let src = &mask[src_at..src_at + (bounds.x1 - bounds.x0) as usize];
                    let dst = mask_row_mut(&mut m, y, bounds.x0, bounds.x1);
                    match clip {
                        None => dst.copy_from_slice(src),
                        Some(clip) => {
                            let k = clip.row(y, bounds.x0, bounds.x1);
                            for ((d, &s), k) in dst.iter_mut().zip(src).zip(k) {
                                *d = ((s as u32 * k as u32 + 127) / 255) as u8;
                            }
                        }
                    }
                }
            }
            self.touch(bounds);
            if let Some(rect) = tiny_skia::Rect::from_ltrb(
                bounds.x0 as f32,
                bounds.y0 as f32,
                bounds.x1 as f32,
                bounds.y1 as f32,
            ) {
                let paint = Paint {
                    shader: tiny_skia::Shader::SolidColor(to_skia_color(color)),
                    anti_alias: false,
                    ..Paint::default()
                };
                self.pixmap
                    .fill_rect(rect, &paint, Transform::identity(), Some(&m));
            }
            self.release_mask(ClipMask {
                mask: m,
                bounds,
                full: DeviceRect::EMPTY,
                damage_only: false,
            });
            return;
        }
        // Premultiplied straight from the coverage: one pass, no straight-
        // alpha intermediate to premultiply again.
        let [r, g, b, a] = color.to_rgba8().to_u8_array();
        let a = a as u32;
        let premul = |c: u8, m: u32| ((c as u32 * m + 127) / 255) as u8;
        let mut data = vec![0_u8; mask.len() * 4];
        for (px, &m) in data.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
            if m != 0 {
                let alpha = (m as u32 * a + 127) / 255;
                *px = [
                    premul(r, alpha),
                    premul(g, alpha),
                    premul(b, alpha),
                    alpha as u8,
                ];
            }
        }
        let Some(src) = PixmapRef::from_bytes(&data, width, height) else {
            return;
        };
        self.touch_local(0.0, 0.0, width as f32, height as f32, ts);
        let paint = PixmapPaint::default();
        let clip = self.clip_mask.as_ref().map(|m| &m.mask);
        self.pixmap.draw_pixmap(0, 0, src, &paint, ts, clip);
    }
}

/// `draw_image`'s premultiply as it was written before the image cache kept a
/// premultiplied copy, for reference mode only.
///
/// A deliberate second copy of [`crate::image_cache::premultiply_rgba`]: if
/// reference mode called that function, a change to its arithmetic would move
/// both sides of `skia_painter_oracle_tests` together and the oracle would
/// pass against it (measured — a `+128` rounding mutant survived until this
/// copy existed).
pub(super) fn reference_premultiply(data: &[u8]) -> Vec<u8> {
    let mut premul = Vec::with_capacity(data.len());
    for chunk in data.chunks(4) {
        let (r, g, b, a) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        if a == 255 {
            premul.extend_from_slice(&[r, g, b, a]);
        } else if a == 0 {
            premul.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = a as f32 / 255.0;
            premul.push((r as f32 * af + 0.5) as u8);
            premul.push((g as f32 * af + 0.5) as u8);
            premul.push((b as f32 * af + 0.5) as u8);
            premul.push(a);
        }
    }
    premul
}

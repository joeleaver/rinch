//! The blurred mask: a shadow rasterised once by the software painter, blurred,
//! and drawn as one image.

use peniko::Brush;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Rect};

use super::call_hasher::CallHasher;
use super::extent::text_extent;
use super::{MASK_CACHE, MAX_MASK_PX, MAX_MASK_SIDE, RASTERISED, SCRATCH, SCRATCH_USE};
use crate::paint::blur::Blur1d;
use crate::paint::painter::Painter;
use crate::paint::text::{PaintText, TextMask, draw_shadow_copy};

// ── The blurred mask (software rasteriser compiled in) ─────────────────────

/// Rasterise the shadow once into a coverage mask over what can be seen of it,
/// blur the mask, and draw it as one image. `false` when the mask would be too
/// big, and the caller falls back to [`draw_tapped`](super::tapped::draw_tapped).
///
/// Under a translate-only transform the mask is in device pixels, lined up with
/// the surface so the image lands on whole pixels, and cropped to what can be
/// seen (the surface, the open clips and the damage) grown by the blur's
/// reach — pixels outside it still bleed in. Under any other transform it is
/// built in the text's own (scaled) space and drawn through the transform.
#[cfg(feature = "software-renderer")]
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_masked(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    color: AlphaColor<Srgb>,
    sigma: f64,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    wavy: Option<&crate::node::InlineLayout>,
) -> bool {
    let blur = Blur1d::new(sigma, DIRECT_KERNEL_MAX_SIGMA);
    let pad = blur.reach() as f64;
    let c = css_transform.as_coeffs();
    let translate_only = c[0] == 1.0 && c[1] == 0.0 && c[2] == 0.0 && c[3] == 1.0;
    let (ox, oy, image_transform) = if translate_only {
        (x + c[4], y + c[5], Affine::IDENTITY)
    } else {
        (x, y, css_transform)
    };
    let ext = text_extent(text, scale, mask, wavy);
    // The mask's frame is anchored to the pixel the text's origin rounds to,
    // not to its exact position, so a sub-pixel move changes the mask's size
    // and origin only when it moves that pixel: the key (which includes the
    // size) then changes only where the glyphs' pixels do. Every glyph pixel
    // is within a pixel of its exact extent from that anchor.
    let (ax, ay) = ((ox - 0.5).ceil(), (oy - 0.5).ceil());
    let mut area = Rect::new(
        ax + ext.x0.floor() - pad - 1.0,
        ay + ext.y0.floor() - pad - 1.0,
        ax + ext.x1.ceil() + pad + 1.0,
        ay + ext.y1.ceil() + pad + 1.0,
    );
    if translate_only && let Some(visible) = crate::paint::visible_device_rect() {
        area = area.intersect(visible.inflate(pad, pad));
    }
    let area = Rect::new(
        area.x0.floor(),
        area.y0.floor(),
        area.x1.ceil(),
        area.y1.ceil(),
    );
    if !(area.width() >= 1.0 && area.height() >= 1.0) {
        return true; // nothing of it can be seen
    }
    let (w, h) = (area.width() as usize, area.height() as usize);
    if w.saturating_mul(h) > MAX_MASK_PX || w > MAX_MASK_SIDE || h > MAX_MASK_SIDE {
        return false;
    }

    // Every call the copy would make, hashed in the mask's own space and in
    // the terms that decide its pixels: the same key rasterises to the same
    // coverage, wherever on the surface the mask lands (a scroll by whole
    // pixels, a repaint of an unchanged page). The copy itself is drawn at
    // its true offset; only the key is quantised ([`CallHasher`]), so a
    // scroll by a fraction of a pixel that moves no glyph to another pixel
    // hits (review of #1020, rounds 2 and 3).
    // The copy is drawn in the shadow's own colour, opaque: coverage is its
    // alpha whatever the colour, and the colour is what the stem darkening of
    // light text judges (#2286), so a black shadow is not thickened as a white
    // copy would be. The key holds the darkening, not the colour.
    let opaque = Brush::Solid(color.with_alpha(1.0));
    // The copy is drawn in the mask's own pixels, so a line of it is culled
    // against the mask, not the surface (#2314): the hash and the raster
    // skip the same lines.
    let space = Rect::new(0.0, 0.0, w as f64, h as f64);
    let key = {
        let mut hasher = CallHasher::default();
        crate::paint::with_text_cull_space(space, || {
            draw_shadow_copy(
                &mut hasher,
                text,
                ox - area.x0,
                oy - area.y0,
                &opaque,
                Affine::IDENTITY,
                scale,
                mask,
                wavy,
            )
        });
        use std::hash::Hasher;
        hasher.0.write_u64(sigma.to_bits());
        hasher.0.write_usize(w);
        hasher.0.write_usize(h);
        hasher.0.finish()
    };
    let draw_at = image_transform * Affine::translate((area.x0, area.y0));
    let hit = MASK_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let Some(entry) = c.get(key, (w, h, sigma.to_bits())) else {
            return false;
        };
        if let Some(m) = entry {
            painter.draw_alpha_mask(m, w as u32, h as u32, color, draw_at);
        }
        true
    });
    if hit {
        return true;
    }

    // Rasterise: coverage is the alpha of an opaque copy.
    RASTERISED.with(|r| r.set(r.get() + 1));
    SCRATCH_USE.with(|u| {
        let mut u = u.borrow_mut();
        u.1 = (u.1.0.max(w as u32), u.1.1.max(h as u32));
    });
    let mut coverage = vec![0.0_f32; w * h];
    let mut any = false;
    SCRATCH.with(|s| {
        let mut s = s.borrow_mut();
        // Grey text: the scratch is blurred into a coverage map, so a subpixel
        // mask would only be rasterised to be averaged (#2286 stage 3).
        let sp = s.get_or_insert_with(|| {
            let mut p = crate::paint::skia_painter::TinySkiaPainter::new(w as u32, h as u32);
            p.set_subpixel_text(false);
            p
        });
        if (sp.width() as usize) < w || (sp.height() as usize) < h {
            sp.resize(
                (sp.width() as usize).max(w) as u32,
                (sp.height() as usize).max(h) as u32,
            );
        }
        sp.clear_rect_transparent(0, 0, w as u32, h as u32);
        crate::paint::with_text_cull_space(space, || {
            draw_shadow_copy(
                sp,
                text,
                ox - area.x0,
                oy - area.y0,
                &opaque,
                Affine::IDENTITY,
                scale,
                mask,
                wavy,
            )
        });
        let stride = sp.width() as usize;
        let px = sp.pixels();
        for (row, out) in coverage.chunks_exact_mut(w).enumerate() {
            let src = &px[row * stride * 4..(row * stride + w) * 4];
            for (o, p) in out.iter_mut().zip(src.as_chunks::<4>().0) {
                if p[3] != 0 {
                    *o = p[3] as f32 * (1.0 / 255.0);
                    any = true;
                }
            }
        }
    });
    if !any {
        MASK_CACHE.with(|c| c.borrow_mut().insert(key, (w, h, sigma.to_bits()), None));
        return true;
    }
    blur_2d(&blur, &mut coverage, w, h);

    let mask8: Vec<u8> = coverage
        .iter()
        .map(|&c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
        .collect();
    painter.draw_alpha_mask(&mask8, w as u32, h as u32, color, draw_at);
    MASK_CACHE.with(|c| {
        c.borrow_mut()
            .insert(key, (w, h, sigma.to_bits()), Some(mask8))
    });
    true
}

/// Past this `sigma` a text shadow's blur is three box blurs rather than a
/// sampled Gaussian kernel: the kernel costs `6 sigma` per sample, the boxes
/// a constant. The inset `box-shadow` switches at 2.5; a text shadow is
/// blurred over far more pixels, so it switches sooner.
#[cfg(feature = "software-renderer")]
const DIRECT_KERNEL_MAX_SIGMA: f64 = 1.25;

/// Blur a `w` x `h` coverage mask in place, rows then columns. A row with no
/// coverage stays empty through the row pass, so it is skipped; the column
/// pass sweeps whole rows at a time, so it reads the mask in order.
#[cfg(feature = "software-renderer")]
fn blur_2d(blur: &Blur1d, mask: &mut [f32], w: usize, h: usize) {
    let mut tmp = Vec::new();
    for row in mask.chunks_exact_mut(w) {
        if row.iter().any(|&v| v != 0.0) {
            blur.apply(row, &mut tmp);
        }
    }
    blur.apply_columns(mask, w, h, &mut tmp);
}

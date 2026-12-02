//! Colour bitmap strikes (CBDT/CBLC, sbix) for the glyph atlas (#804): the
//! strike chosen for a size, decoded at its own ppem, premultiplied, then
//! scaled by area averaging. Moved out of `glyph_atlas.rs` with #3151.

use super::{GlyphMask, MaskKind};

/// A colour bitmap glyph (CBDT/CBLC, sbix) at `font_size` (#804), or `None`
/// when the face has no strike holding `glyph`.
///
/// The strike is the smallest whose ppem is at least the font size (shrinking
/// keeps detail), else the largest. It is decoded at its own size — a scaler
/// at exactly the strike's ppem, so swash does not resample it — then
/// premultiplied and only then scaled, by area averaging: swash's own resize
/// filters straight alpha, which drags the colour of the transparent pixels
/// (black, in Noto Color Emoji) into every edge.
///
/// A mask-format strike gives `None` here, and the caller draws the outline.
pub(crate) fn color_bitmap_glyph(
    cx: &mut swash::scale::ScaleContext,
    font: swash::FontRef<'_>,
    font_size: f32,
    glyph: u16,
) -> Option<GlyphMask> {
    let best = pick_strike(
        font.color_strikes()
            .filter(|strike| strike.contains(glyph))
            .map(|strike| strike.ppem()),
        font_size,
    );
    let ppem = best.filter(|&p| p > 0)?;
    let mut scaler = cx.builder(font).size(ppem as f32).build();
    let image = scaler.scale_color_bitmap(glyph, swash::scale::StrikeWith::ExactSize)?;
    let (sw, sh) = (image.placement.width, image.placement.height);
    if sw == 0 || sh == 0 || image.content != swash::scale::image::Content::Color {
        return None;
    }
    let scale = font_size / ppem as f32;
    let dw = ((sw as f32 * scale).round() as u32).max(1);
    let dh = ((sh as f32 * scale).round() as u32).max(1);
    let mut data = image.data;
    data.truncate((sw * sh * 4) as usize);
    let data = scale_strike(data, sw, sh, dw, dh);
    Some(GlyphMask {
        left: (image.placement.left as f32 * scale).round() as i32,
        top: (image.placement.top as f32 * scale).round() as i32,
        width: dw,
        height: dh,
        kind: MaskKind::Color {
            premultiplied: true,
        },
        data,
        gpu: None,
    })
}

#[inline]
fn premultiply_channel(c: u8, alpha: u8) -> u8 {
    ((c as u16 * alpha as u16 + 127) / 255) as u8
}

/// A strike's straight-alpha RGBA, premultiplied and then scaled from
/// `sw`x`sh` to `dw`x`dh` (#804). Premultiplying FIRST is the point: the colour
/// under a transparent pixel is arbitrary, and averaging straight alpha would
/// blend it into the edge.
pub(crate) fn scale_strike(mut rgba: Vec<u8>, sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a < 255 {
            px[0] = premultiply_channel(px[0], a);
            px[1] = premultiply_channel(px[1], a);
            px[2] = premultiply_channel(px[2], a);
        }
    }
    if (dw, dh) == (sw, sh) {
        rgba
    } else {
        resample_area(&rgba, sw, sh, dw, dh)
    }
}

/// The strike a colour bitmap glyph is read from, among the `ppems` of the
/// strikes holding it, for a physical `font_size`: the smallest at least the
/// font size (shrinking keeps detail), else the largest.
pub(crate) fn pick_strike(ppems: impl Iterator<Item = u16>, font_size: f32) -> Option<u16> {
    let mut best: Option<u16> = None;
    for ppem in ppems {
        best = Some(match best {
            None => ppem,
            Some(b) if (b as f32) < font_size => b.max(ppem),
            Some(b) if (ppem as f32) >= font_size => b.min(ppem),
            Some(b) => b,
        });
    }
    best
}

/// Resize premultiplied RGBA from `sw`x`sh` to `dw`x`dh` by area averaging:
/// each output pixel is the mean of the source area it covers (fractional
/// pixels weighted by how much of them it covers). Separable: rows, then
/// columns.
pub(crate) fn resample_area(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    // The source spans `[lo, hi)` of one axis that output pixel `i` covers,
    // as (index, weight) pairs summing to 1.
    fn taps(n_src: u32, n_dst: u32) -> Vec<Vec<(usize, f32)>> {
        let step = n_src as f32 / n_dst as f32;
        (0..n_dst)
            .map(|i| {
                let (lo, hi) = (i as f32 * step, (i as f32 + 1.0) * step);
                let mut out = Vec::new();
                let mut j = lo.floor() as u32;
                while (j as f32) < hi && j < n_src {
                    let w = (hi.min(j as f32 + 1.0) - lo.max(j as f32)).max(0.0);
                    if w > 0.0 {
                        out.push((j as usize, w / step));
                    }
                    j += 1;
                }
                out
            })
            .collect()
    }
    let (sw_u, dw_u) = (sw as usize, dw as usize);
    let xt = taps(sw, dw);
    let yt = taps(sh, dh);
    // Rows: sh x dw, as f32.
    let mut mid = vec![0f32; sh as usize * dw_u * 4];
    for y in 0..sh as usize {
        for (x, t) in xt.iter().enumerate() {
            for &(j, w) in t {
                let s = (y * sw_u + j) * 4;
                let d = (y * dw_u + x) * 4;
                for c in 0..4 {
                    mid[d + c] += src[s + c] as f32 * w;
                }
            }
        }
    }
    let mut out = vec![0u8; dh as usize * dw_u * 4];
    for (y, t) in yt.iter().enumerate() {
        for x in 0..dw_u {
            let mut acc = [0f32; 4];
            for &(j, w) in t {
                let s = (j * dw_u + x) * 4;
                for c in 0..4 {
                    acc[c] += mid[s + c] * w;
                }
            }
            let d = (y * dw_u + x) * 4;
            let a = acc[3].round().clamp(0.0, 255.0);
            out[d + 3] = a as u8;
            for c in 0..3 {
                // A premultiplied channel never exceeds its alpha.
                out[d + c] = acc[c].round().clamp(0.0, a) as u8;
            }
        }
    }
    out
}

/// #804: a colour bitmap strike is premultiplied before it is scaled, so the
/// colour under a transparent pixel never reaches the scaled edge, and the
/// area filter weighs each source pixel by how much of it an output covers.
#[cfg(test)]
mod strike_scale_tests {
    use super::{pick_strike, resample_area, scale_strike};

    /// The smallest strike at least the physical size, else the largest —
    /// in any table order (the bundled face has one strike, so only this
    /// pins the choice).
    #[test]
    fn the_strike_is_the_smallest_at_least_the_size_else_the_largest() {
        let strikes = [64u16, 160, 20, 109, 32];
        let pick = |size: f32| pick_strike(strikes.iter().copied(), size);
        assert_eq!(pick(16.0), Some(20));
        assert_eq!(pick(32.0), Some(32));
        assert_eq!(pick(40.0), Some(64));
        assert_eq!(pick(100.0), Some(109));
        assert_eq!(pick(120.0), Some(160));
        assert_eq!(pick(400.0), Some(160));
        assert_eq!(pick_strike(std::iter::empty(), 16.0), None);
    }

    /// Opaque green beside a transparent pixel whose (arbitrary) straight
    /// colour is red, halved: the result is green at half alpha. Scaled
    /// straight, half the red would bleed in.
    #[test]
    fn transparent_colour_does_not_bleed_into_the_edge() {
        let src = vec![0, 255, 0, 255, 255, 0, 0, 0];
        assert_eq!(scale_strike(src, 2, 1, 1, 1), vec![0, 128, 0, 128]);
    }

    /// A 3-to-2 shrink: the middle source pixel is split half and half
    /// between the two outputs (off the 2:1 fixed point where every source
    /// pixel goes whole to one output).
    #[test]
    fn a_fractional_shrink_splits_the_shared_pixel() {
        let px = |v: u8| [v, v, v, 255];
        let src: Vec<u8> = [px(0), px(150), px(255)].concat();
        // out0 = (0 + 150/2) / 1.5 = 50; out1 = (150/2 + 255) / 1.5 = 220.
        assert_eq!(resample_area(&src, 3, 1, 2, 1), [px(50), px(220)].concat());
    }
}

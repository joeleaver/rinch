//! The filter itself: Skia's mipmap halvings, then bilinear to the level's
//! size (see the module docs of [`super`]).

/// How many times [`mip_downscale`] halves a `sw` x `sh` picture on the way
/// to `dw` x `dh`: Skia's `SkMipmap` level `floor(log2(1 / s))`, `s` the
/// larger of the two scales.
pub(super) fn halvings(sw: u32, sh: u32, dw: u32, dh: u32) -> u32 {
    let s = (f64::from(dw) / f64::from(sw)).max(f64::from(dh) / f64::from(sh));
    if s < 1.0 {
        (-s.log2() + 1e-9).floor() as u32
    } else {
        0
    }
}

/// Straight-alpha RGBA8 premultiplied as Skia does (`SkMulDiv255Round`).
pub(super) fn premultiply_rgba(src: &[u8]) -> Vec<u8> {
    src.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = u32::from(p[3]);
            let mul = |c: u8| -> u8 {
                let prod = u32::from(c) * a + 128;
                ((prod + (prod >> 8)) >> 8) as u8
            };
            [mul(p[0]), mul(p[1]), mul(p[2]), p[3]]
        })
        .collect()
}

/// The last steps of [`mip_downscale`]: the deepest level (`w` x `h`,
/// premultiplied unless `opaque`) resampled to `dw` x `dh` when it is not that
/// size already, and unpremultiplied.
pub(super) fn finish(
    level: std::borrow::Cow<'_, [u8]>,
    w: usize,
    h: usize,
    dw: u32,
    dh: u32,
    opaque: bool,
) -> Vec<u8> {
    let mut out = if (w, h) == (dw as usize, dh as usize) {
        level.into_owned()
    } else {
        bilinear(&level, w, h, dw as usize, dh as usize)
    };
    if !opaque {
        for p in out.as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            if a == 0 {
                *p = [0; 4];
                continue;
            }
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

/// Straight-alpha RGBA8 `src` (`sw` x `sh`) scaled down to `dw` x `dh` (a
/// [`level_size`](super::level_size)), straight alpha, as Chrome fills a mipmap level: Skia
/// scales the picture to that size from its own `SkMipmap` level
/// `floor(log2(1 / s))` (`s` the larger of the two scales), bilinearly.
/// That `SkMipmap` level is built premultiplied, halving level by level
/// (each side rounded down), each output pixel the sum of its 2x2 source
/// pixels shifted right by 2 (truncated); a side of odd length is filtered
/// 1-2-1 over the three source pixels centred on the pair, shifted by one
/// more; a side of length 1 stays 1. When the level has the size asked for
/// (every side halved exactly) the bilinear step is the identity and is
/// skipped; otherwise (an odd side, #2629 review) the level is resampled
/// with pixel-centre bilinear taps, edges clamped.
pub fn mip_downscale(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    debug_assert_eq!(src.len(), sw as usize * sh as usize * 4);
    debug_assert!(dw > 0 && dh > 0 && dw <= sw && dh <= sh);
    // An opaque image's premultiplied form is itself, and every level of it
    // stays opaque: no premultiply, no unpremultiply.
    let opaque = src.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let mut level: std::borrow::Cow<'_, [u8]> = if opaque {
        std::borrow::Cow::Borrowed(src)
    } else {
        std::borrow::Cow::Owned(premultiply_rgba(src))
    };
    let (mut w, mut h) = (sw as usize, sh as usize);
    for _ in 0..halvings(sw, sh, dw, dh) {
        if w == 1 && h == 1 {
            break;
        }
        level = std::borrow::Cow::Owned(halve(&level, w, h));
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    finish(level, w, h, dw, dh, opaque)
}

/// RGBA8 `src` (`w` x `h`) resampled to `dw` x `dh` bilinearly: output
/// pixel `i`'s centre maps to source `(i + 0.5) * w / dw - 0.5`, clamped to
/// the image, between the two nearest source pixels, with weights in
/// 1/256ths; rounded.
pub(super) fn bilinear(src: &[u8], w: usize, h: usize, dw: usize, dh: usize) -> Vec<u8> {
    let taps = |n: usize, d: usize| -> Vec<(usize, usize, u32)> {
        let ratio = n as f64 / d as f64;
        (0..d)
            .map(|i| {
                let x = ((i as f64 + 0.5) * ratio - 0.5).clamp(0.0, (n - 1) as f64);
                let x0 = x.floor() as usize;
                let f = ((x - x0 as f64) * 256.0).round() as u32;
                (x0, (x0 + 1).min(n - 1), f)
            })
            .collect()
    };
    let cols = taps(w, dw);
    let rows = taps(h, dh);
    let px = src.as_chunks::<4>().0;
    let mut out = vec![0u8; dw * dh * 4];
    let mut top = vec![[0u32; 4]; dw];
    let mut bottom = vec![[0u32; 4]; dw];
    // Each source row's horizontal pass, kept while consecutive output rows
    // share it.
    let horizontal = |row: usize, into: &mut [[u32; 4]]| {
        let line = &px[row * w..][..w];
        for (o, &(x0, x1, f)) in into.iter_mut().zip(&cols) {
            let (a, b) = (line[x0], line[x1]);
            for c in 0..4 {
                o[c] = u32::from(a[c]) * (256 - f) + u32::from(b[c]) * f;
            }
        }
    };
    let (mut have_top, mut have_bottom) = (usize::MAX, usize::MAX);
    for (orow, &(y0, y1, f)) in out.as_chunks_mut::<4>().0.chunks_mut(dw).zip(&rows) {
        if have_top != y0 {
            if have_bottom == y0 {
                std::mem::swap(&mut top, &mut bottom);
                have_bottom = usize::MAX;
            } else {
                horizontal(y0, &mut top);
            }
            have_top = y0;
        }
        if have_bottom != y1 {
            horizontal(y1, &mut bottom);
            have_bottom = y1;
        }
        for ((o, t), b) in orow.iter_mut().zip(&top).zip(&bottom) {
            for c in 0..4 {
                o[c] = ((t[c] * (256 - f) + b[c] * f + 32768) >> 16) as u8;
            }
        }
    }
    out
}

/// One mipmap level of premultiplied RGBA8 `src` (`w` x `h`, not both 1):
/// each side halved rounding down (at least 1), each output pixel the sum of
/// its sources shifted right (truncated), as `SkMipmap`'s downsamplers: 2x2
/// for even sides, 1-2-1 across an odd one, 1 along a side of length 1.
pub(super) fn halve(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; nw * nh * 4];
    if w.is_multiple_of(2) && h.is_multiple_of(2) {
        // The common case, written so it vectorises: 2x2 sums of bytes.
        for (oy, row) in out.chunks_exact_mut(nw * 4).enumerate() {
            let r0 = &src[2 * oy * w * 4..][..w * 4];
            let r1 = &src[(2 * oy + 1) * w * 4..][..w * 4];
            for ((o, a), b) in row
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(r0.as_chunks::<8>().0)
                .zip(r1.as_chunks::<8>().0)
            {
                for c in 0..4 {
                    let sum = u16::from(a[c])
                        + u16::from(a[4 + c])
                        + u16::from(b[c])
                        + u16::from(b[4 + c]);
                    o[c] = (sum >> 2) as u8;
                }
            }
        }
        return out;
    }
    // Taps along a side of length `n`: the weights from the pair's first
    // source pixel, and their shift.
    let taps = |n: usize| -> (&'static [u32], u32) {
        match n {
            1 => (&[1], 0),
            n if n.is_multiple_of(2) => (&[1, 1], 1),
            _ => (&[1, 2, 1], 2),
        }
    };
    let (tx, shift_x) = taps(w);
    let (ty, shift_y) = taps(h);
    let shift = shift_x + shift_y;
    for oy in 0..nh {
        let y0 = if h == 1 { 0 } else { oy * 2 };
        for ox in 0..nw {
            let x0 = if w == 1 { 0 } else { ox * 2 };
            let mut sum = [0u32; 4];
            for (j, &wy) in ty.iter().enumerate() {
                let row = &src[(y0 + j) * w * 4..];
                for (i, &wx) in tx.iter().enumerate() {
                    let p = &row[(x0 + i) * 4..][..4];
                    for c in 0..4 {
                        sum[c] += u32::from(p[c]) * wx * wy;
                    }
                }
            }
            out[(oy * nw + ox) * 4..][..4].copy_from_slice(&sum.map(|v| (v >> shift) as u8));
        }
    }
    out
}

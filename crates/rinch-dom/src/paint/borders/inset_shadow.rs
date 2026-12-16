//! `inset` box shadows and their blurred images.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, BezPath, Rect, Shape, Vec2};

use super::box_shadow::spread_radii;
use super::punched;
use crate::computed_style::BorderStyleValue;
use crate::node::Node;
use crate::paint::blur::Blur1d;
use crate::paint::painter::{PaintShape, Painter};
use crate::paint::radii::BorderRadii;

/// Paint the `inset` shadows of `shadows` (#974). Called after the element's
/// background and before its border, which is where css-backgrounds-3 §7.1
/// puts an inner shadow; the outer ones are `paint_box_shadow`'s.
///
/// An inner shadow is drawn inside the **padding** box, as if everything
/// outside the padding edge were opaque: the shadow is the padding box minus
/// a hole, the hole being the padding box moved by the offset and shrunk by
/// the spread, its radii the padding box's shrunk by the spread (the inset
/// half of §7.1.1 — a negative spread grows them by the ratio rule outer
/// shadows use). First shadow on top.
///
/// Each shadow reaches each pixel **once**, through **one** clip — the padding box's
/// rounded shape. (A `GameViewport` inside the box clears the shadow under it
/// when paint reaches it, #1866.) Once matters on the software painter:
/// tiny-skia applies the clip mask per draw, so a stack of translucent fills through one rounded clip
/// multiplies the clip's edge coverage into itself and leaves a dark rim
/// along the curve (review of #1014, F1), where Vello composites the clip
/// once.
///
/// - **Unblurred**: the ring is a vector fill (the hole cut out by `punched`).
/// - **Blurred**: the shadow is drawn as images whose alpha is the colour's
///   alpha times one minus the hole's coverage blurred by a Gaussian of
///   `sigma = blur / 2` — the definition in §7.1 — so corners and rounded
///   holes come out as in Chrome 153 (`tests/it/paint_and_effects/box_shadow_inset_tests.rs`).
///   See [`blurred_inset_images`] for how, and for what it costs. A blur as
///   wide as the box or wider comes out darker than Chrome's (the centre of
///   `inset 0 0 200px` on a 100px box: alpha 0.87 here, 0.74 in Chrome 153).
///
/// Nothing is drawn outside the border box, so no ink reach, layer bound or
/// damage rect needs to know about an inset shadow (`own_ink_outsets` and
/// `layer_bounds` skip them).
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn paint_inset_box_shadow(
    painter: &mut dyn Painter,
    shadows: &[crate::computed_style::BoxShadowValue],
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
    radii: BorderRadii,
    node: &Node,
    transform: Affine,
    perf: &crate::perf::PerfCounters,
) {
    if !shadows.iter().any(|s| s.inset) {
        return;
    }
    let cs = &node.computed_style;
    let width = |w: f32, style: BorderStyleValue| {
        if matches!(style, BorderStyleValue::None | BorderStyleValue::Hidden) {
            0.0
        } else {
            w.max(0.0) as f64 * scale
        }
    };
    let bt = width(cs.border_top_width.to_px(), cs.border_top_style);
    let br = width(cs.border_right_width.to_px(), cs.border_right_style);
    let bb = width(cs.border_bottom_width.to_px(), cs.border_bottom_style);
    let bl = width(cs.border_left_width.to_px(), cs.border_left_style);
    let pad = Rect::new(x + bl, y + bt, x + w - br, y + h - bb);
    if pad.width() <= 0.0 || pad.height() <= 0.0 {
        return;
    }
    // The padding box's radii: the border radius less the adjacent borders,
    // each axis by its own (§5.5; a corner whose two borders differ is
    // elliptical, #977).
    let pad_radii = radii.inner(bt, br, bb, bl);
    let (clip, clip_fill): (PaintShape, Fill) = (pad_radii.shape(pad), Fill::NonZero);

    // The first shadow is on top, so paint back to front.
    for shadow in shadows.iter().rev().filter(|s| s.inset) {
        let offset_x = shadow.offset_x as f64 * scale;
        let offset_y = shadow.offset_y as f64 * scale;
        let blur = shadow.blur_radius.max(0.0) as f64 * scale;
        let spread = shadow.spread_radius as f64 * scale;
        let color: AlphaColor<Srgb> = shadow
            .color
            .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 40));
        if color.components[3] <= 0.0 {
            continue;
        }
        let hole = (pad + Vec2::new(offset_x, offset_y)).inset(-spread);
        let hole_radii = spread_radii(pad_radii, -spread).fitted(hole.width(), hole.height());
        let hole_empty = hole.width() <= 0.0 || hole.height() <= 0.0;

        if blur > 0.0 && !hole_empty {
            let images =
                blurred_inset_images(pad, hole, hole_radii, blur * 0.5, color, transform, perf);
            if !images.is_empty() {
                painter.push_clip(clip_fill, transform, &clip);
                for (origin, image) in &images {
                    painter.draw_image(
                        &crate::paint::painter::PaintImage {
                            data: &image.data,
                            width: image.width,
                            height: image.height,
                            decoded: None,
                            frame: None,
                            opaque: false,
                            sampling: Default::default(),
                        },
                        transform * Affine::translate(*origin),
                    );
                }
                painter.pop_layer();
            }
            continue;
        }

        painter.push_clip(clip_fill, transform, &clip);
        if hole_empty {
            // No hole left: the whole padding box is shadow.
            painter.fill_color(
                Fill::NonZero,
                transform,
                color,
                &pad.inflate(1.0, 1.0).into(),
            );
        } else {
            let hole_path: BezPath = hole_radii.path(hole);
            // The padding box (and the hole, wherever the offset took it)
            // with the hole cut out (`punched`); the clip trims it to the
            // padding shape. The outer rect contains the hole, so the
            // hole wound against it only ever subtracts.
            let path = punched(pad.union(hole).inflate(1.0, 1.0).into_path(0.1), &hole_path);
            painter.fill_color(Fill::NonZero, transform, color, &path.into());
        }
        painter.pop_layer();
    }
}

/// The signed distance from `(u, v)` — relative to an ellipse's centre — to
/// the ellipse of radii `r`, positive outside: the first-order estimate
/// `(e - 1) / |∇e|` with `e = |(u / rx, v / ry)|`. Exactly `|(u, v)| - r` for
/// a circle, which is what the blurred inset shadow's corners used before
/// they could be elliptical (#977).
fn ellipse_distance(u: f64, v: f64, r: Vec2) -> f64 {
    let (nu, nv) = (u / r.x, v / r.y);
    let e = nu.hypot(nv);
    if e <= 1e-12 {
        return -r.x.min(r.y);
    }
    let grad = (nu / r.x).hypot(nv / r.y) / e;
    (e - 1.0) / grad
}

/// A straight-alpha RGBA8 image to draw.
struct ShadowImage {
    data: Vec<u8>,
    width: u32,
    height: u32,
}

/// The largest blurred inset shadow built, in image pixels. Past it the
/// shadow is not drawn. The image is cropped to what can be seen first, so
/// only a box this large painted with no known visible rect (`paint_subtree`
/// into a pixmap of its own) or under a singular transform reaches it.
const MAX_INSET_IMAGE_PIXELS: usize = 16 * 1024 * 1024;

/// Past this `sigma` a 1-D blur is three box blurs rather than a sampled
/// Gaussian kernel: the kernel costs `6 sigma` per sample, the boxes a
/// constant, and above it the boxes are within a level of the Gaussian.
const DIRECT_KERNEL_MAX_SIGMA: f64 = 2.5;

/// The blurred inset shadow over the padding box `pad` (device pixels), as
/// images and the device-space origins to draw them at; empty when nothing of
/// it can be seen.
///
/// The shadow's alpha is the colour's alpha times one minus the hole's
/// coverage blurred by a Gaussian of `sigma`. The hole is a rounded rect, and
/// the blur is computed as the rect's (which is separable: the product of two
/// 1-D blurs, so O(width + height)) less, at each rounded corner, the blur of
/// the sliver the rounding takes off the rect (a 2-D blur, but only over the
/// corner's own square grown by the blur's reach). So the cost is the image
/// itself plus four small corner patches, whatever the blur.
fn blurred_inset_images(
    pad: Rect,
    hole: Rect,
    hole_radii: BorderRadii,
    sigma: f64,
    color: AlphaColor<Srgb>,
    transform: Affine,
    perf: &crate::perf::PerfCounters,
) -> Vec<(Vec2, ShadowImage)> {
    // The image covers `pad` on whole device pixels, cropped to what can be
    // seen: the render target, every clip the painter has open, and the
    // damage of a partial repaint, pulled back through the box's transform
    // (its bounding box, so a rotated crop keeps every pixel the rotated image
    // can land on). A pixel's value does not depend on the crop — each is
    // computed from lines grown by the blur's reach — so the crop changes no
    // pixel, only how many are computed. Without the damage, a caret blink in
    // a large panel rebuilt the panel's whole mask every frame (review of
    // #1014, round 2).
    let mut area = Rect::new(pad.x0.floor(), pad.y0.floor(), pad.x1.ceil(), pad.y1.ceil());
    if transform.determinant().abs() > 1e-9 {
        if let Some(visible) = crate::paint::visible_paint_rect() {
            let visible = transform.inverse().transform_rect_bbox(visible);
            area = area.intersect(Rect::new(
                visible.x0.floor(),
                visible.y0.floor(),
                visible.x1.ceil(),
                visible.y1.ceil(),
            ));
        }
    }
    if area.width() <= 0.0 || area.height() <= 0.0 {
        return Vec::new();
    }
    let (iw, ih) = (area.width() as usize, area.height() as usize);
    if iw.saturating_mul(ih) > MAX_INSET_IMAGE_PIXELS {
        return Vec::new();
    }
    perf.add(crate::perf::Counter::InsetShadowMaskPx, (iw * ih) as u64);
    let blur = Blur1d::new(sigma, DIRECT_KERNEL_MAX_SIGMA);
    let reach = blur.reach();
    let mut tmp = Vec::new();

    // The rect's blurred coverage, one axis at a time, over the image grown
    // by the reach (what lies further out cannot reach the image).
    let axis = |lo: f64, h0: f64, h1: f64, n: usize| -> Vec<f32> {
        let mut line: Vec<f32> = (0..n + 2 * reach)
            .map(|i| {
                let p = lo - reach as f64 + i as f64;
                ((p + 1.0).min(h1) - p.max(h0)).max(0.0) as f32
            })
            .collect();
        blur.apply(&mut line, &mut Vec::new());
        line.drain(..reach);
        line.truncate(n);
        line
    };
    let bx = axis(area.x0, hole.x0, hole.x1, iw);
    let by = axis(area.y0, hole.y0, hole.y1, ih);
    let mut covered = vec![0.0f32; iw * ih];
    for (j, row) in covered.chunks_exact_mut(iw).enumerate() {
        for (v, &x) in row.iter_mut().zip(&bx) {
            *v = x * by[j];
        }
    }

    // Less each rounded corner's sliver, blurred. The radii are already
    // fitted to the hole (§5.5), and each corner is a quarter ellipse (#977).
    let corners = [
        (hole_radii.top_left, hole.x0, hole.y0, 1.0, 1.0),
        (hole_radii.top_right, hole.x1, hole.y0, -1.0, 1.0),
        (hole_radii.bottom_right, hole.x1, hole.y1, -1.0, -1.0),
        (hole_radii.bottom_left, hole.x0, hole.y1, 1.0, -1.0),
    ];
    for (r, hx, hy, sx, sy) in corners {
        if r.x <= 0.0 || r.y <= 0.0 {
            continue;
        }
        // The corner's box, and the arc's centre.
        let sq = Rect::new(hx, hy, hx + sx * r.x, hy + sy * r.y).abs();
        let (ccx, ccy) = (hx + sx * r.x, hy + sy * r.y);
        // The patch: the square on whole pixels, grown by the reach, kept to
        // the image grown by the reach.
        let px0 = (sq.x0.floor() as i64 - reach as i64).max(area.x0 as i64 - reach as i64);
        let py0 = (sq.y0.floor() as i64 - reach as i64).max(area.y0 as i64 - reach as i64);
        let px1 = (sq.x1.ceil() as i64 + reach as i64).min(area.x1 as i64 + reach as i64);
        let py1 = (sq.y1.ceil() as i64 + reach as i64).min(area.y1 as i64 + reach as i64);
        if px1 <= px0 || py1 <= py0 {
            continue;
        }
        let (pw, ph) = ((px1 - px0) as usize, (py1 - py0) as usize);
        // The sliver: the part of the pixel inside the rect's corner square
        // and outside the arc, approximated at the pixel centre with one
        // pixel of anti-aliasing across the arc.
        let mut patch = vec![0.0f32; pw * ph];
        for j in 0..ph {
            let y = (py0 + j as i64) as f64;
            let oy = ((y + 1.0).min(sq.y1) - y.max(sq.y0)).max(0.0);
            if oy <= 0.0 {
                continue;
            }
            for i in 0..pw {
                let x = (px0 + i as i64) as f64;
                let ox = ((x + 1.0).min(sq.x1) - x.max(sq.x0)).max(0.0);
                if ox <= 0.0 {
                    continue;
                }
                let d = ellipse_distance(x + 0.5 - ccx, y + 0.5 - ccy, r);
                let outside_arc = (0.5 + d).clamp(0.0, 1.0);
                patch[j * pw + i] = (ox * oy * outside_arc) as f32;
            }
        }
        // Only the rows the sliver is on have anything to blur across.
        for row in patch.chunks_exact_mut(pw) {
            if row.iter().any(|&v| v != 0.0) {
                blur.apply(row, &mut tmp);
            }
        }
        let mut col = vec![0.0f32; ph];
        for i in 0..pw {
            for j in 0..ph {
                col[j] = patch[j * pw + i];
            }
            blur.apply(&mut col, &mut tmp);
            for j in 0..ph {
                patch[j * pw + i] = col[j];
            }
        }
        // Subtract where the patch meets the image.
        let ax0 = area.x0 as i64;
        let ay0 = area.y0 as i64;
        for j in 0..ph {
            let iy = py0 + j as i64 - ay0;
            if iy < 0 || iy >= ih as i64 {
                continue;
            }
            for i in 0..pw {
                let ix = px0 + i as i64 - ax0;
                if ix < 0 || ix >= iw as i64 {
                    continue;
                }
                covered[iy as usize * iw + ix as usize] -= patch[j * pw + i];
            }
        }
    }

    let alpha = color.components[3];
    let alpha_at = |m: f32| (alpha * (1.0 - m.clamp(0.0, 1.0)) * 255.0).round() as u8;
    // Only the pixels with some shadow are drawn: a blurred inset shadow is a
    // ring, often only a band along one edge, and on the software painter a
    // drawn pixel costs a pipeline stage whether it is transparent or not. So
    // the ring is cut into up to four images — the rows above and below the
    // clear middle, and the columns either side of it — which never overlap,
    // so each pixel is still drawn through the clip once.
    let clear_row = |j: usize, cols: std::ops::Range<usize>| {
        cols.into_iter().all(|i| alpha_at(covered[j * iw + i]) == 0)
    };
    // The clear middle: the columns and rows where the rect's blur leaves no
    // shadow, shrunk until every pixel in it is clear (the corners' slivers
    // can reach into it).
    let first = |v: &[f32]| v.iter().position(|&m| alpha_at(m) == 0);
    let last = |v: &[f32]| v.iter().rposition(|&m| alpha_at(m) == 0).map(|i| i + 1);
    let mut regions: Vec<(usize, usize, usize, usize)> = Vec::new();
    match (first(&bx), last(&bx), first(&by), last(&by)) {
        (Some(xl), Some(xr), Some(mut yt), Some(mut yb)) if xl < xr && yt < yb => {
            while yt < yb && !clear_row(yt, xl..xr) {
                yt += 1;
            }
            while yb > yt && !clear_row(yb - 1, xl..xr) {
                yb -= 1;
            }
            if yt < yb {
                regions.push((0, 0, iw, yt));
                regions.push((0, yb, iw, ih));
                regions.push((0, yt, xl, yb));
                regions.push((xr, yt, iw, yb));
            } else {
                regions.push((0, 0, iw, ih));
            }
        }
        _ => regions.push((0, 0, iw, ih)),
    }

    let rgba = color.to_rgba8();
    let mut out = Vec::new();
    for (x0, y0, x1, y1) in regions {
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut data = vec![0u8; w * h * 4];
        for (j, row) in data.chunks_exact_mut(w * 4).enumerate() {
            let src = &covered[(y0 + j) * iw + x0..(y0 + j) * iw + x1];
            for (px, &m) in row.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                px[0] = rgba.r;
                px[1] = rgba.g;
                px[2] = rgba.b;
                px[3] = alpha_at(m);
            }
        }
        out.push((
            Vec2::new(area.x0 + x0 as f64, area.y0 + y0 as f64),
            ShadowImage {
                data,
                width: w as u32,
                height: h as u32,
            },
        ));
    }
    out
}

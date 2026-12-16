//! What Vello 0.11's fine shader samples for the images this painter
//! encodes (#1027, #1955). There is no GPU in CI, so the shader's image arm
//! (`fine.wgsl`, `CMD_IMAGE`) is modelled here on the CPU, in `f32`, from
//! the transform the scene actually encodes for the brush. The model is
//! checked against a real GPU by the `#[ignore]`d
//! `gpu_alpha_tests::vello_draw_image_*` fixtures in
//! `crates/rinch/src/shell/compositor/gpu_alpha_tests.rs`.
use super::*;
use crate::paint::painter::{PaintImage, Painter, RepeatTile};
use peniko::Fill;
use peniko::kurbo::Rect;

/// A 4x2 image of distinct opaque greys, so any two neighbours differ.
const W: u32 = 4;
const H: u32 = 2;
const TEXELS: [u8; 8] = [10, 200, 40, 250, 120, 0, 230, 70];

fn rgba() -> Vec<u8> {
    TEXELS.iter().flat_map(|&g| [g, g, g, 255]).collect()
}

/// The last transform the scene encoded: the brush's (the image's
/// image-to-device map) when the draw carries a brush transform, and the
/// shape's otherwise, which is then the brush's too.
fn brush_transform(p: &VelloPainter) -> ([f32; 4], [f32; 2]) {
    let t = p.scene().encoding().transforms.last().expect("a transform");
    (t.matrix, t.translation)
}

/// `fine.wgsl`'s `CMD_IMAGE` arm for an image at atlas offset 0 with
/// `Extend::Pad` (or `Extend::Repeat`), for the device pixel whose top-left corner is
/// `(x, y)`. Since Vello 0.9 the shader's `my_xy` is the pixel's centre,
/// `(x + 0.5, y + 0.5)` (Vello 0.7 used the corner). Returns the grey
/// channel.
fn shader_sample((m, t): ([f32; 4], [f32; 2]), x: f32, y: f32, medium: bool, repeat: bool) -> f32 {
    // transform_inverse
    let inv_det = 1.0 / (m[0] * m[3] - m[1] * m[2]);
    let im = [
        inv_det * m[3],
        -inv_det * m[1],
        -inv_det * m[2],
        inv_det * m[0],
    ];
    let it = [
        -(im[0] * t[0] + im[2] * t[1]),
        -(im[1] * t[0] + im[3] * t[1]),
    ];
    let (ew, eh) = (W as f32, H as f32);
    let (x, y) = (x + 0.5, y + 0.5);
    let texel = |ix: f32, iy: f32| TEXELS[(iy as usize) * W as usize + ix as usize] as f32;
    if !medium {
        let extend = |t: f32, max: f32| {
            if repeat {
                (t / max).fract().rem_euclid(1.0) * max
            } else {
                t.clamp(0.0, max)
            }
        };
        let u = extend(im[0] * x + im[2] * y + it[0], ew);
        let v = extend(im[1] * x + im[3] * y + it[1], eh);
        let (cu, cv) = (u.clamp(0.0, ew - 1.0), v.clamp(0.0, eh - 1.0));
        return texel(cu.floor(), cv.floor());
    }
    // The fork's Medium arm (#1661, #1755): the extend mode applies to
    // each tap's texel index (`extend_texel`), from the unextended point.
    let u = im[0] * x + im[2] * y + it[0] - 0.5;
    let v = im[1] * x + im[3] * y + it[1] - 0.5;
    let tap = |i: f32, n: f32| {
        if repeat {
            i.rem_euclid(n).clamp(0.0, n - 1.0)
        } else {
            i.clamp(0.0, n - 1.0)
        }
    };
    let (u0, v0) = (u.floor(), v.floor());
    let (fu, fv) = (u - u0, v - v0);
    let a = texel(tap(u0, ew), tap(v0, eh));
    let b = texel(tap(u0, ew), tap(v0 + 1.0, eh));
    let c = texel(tap(u0 + 1.0, ew), tap(v0, eh));
    let d = texel(tap(u0 + 1.0, ew), tap(v0 + 1.0, eh));
    let lerp = |p: f32, q: f32, s: f32| p + (q - p) * s;
    lerp(lerp(a, b, fv), lerp(c, d, fv), fu)
}

/// Bilinear sampling at the pixel's CENTRE, CSS's and tiny-skia's rule,
/// computed in `f64` straight from the image-to-device map: the image
/// point under the centre, less half a texel, interpolated between the
/// four texels around it (edges clamped).
fn centre_bilinear(image_to_device: Affine, x: f64, y: f64) -> f64 {
    centre_bilinear_in(image_to_device, x, y, false)
}

/// [`centre_bilinear`] with the texels wrapped instead of clamped when
/// `wrap`: a repeating pattern's sample, tiny-skia's and Chrome's.
fn centre_bilinear_in(image_to_device: Affine, x: f64, y: f64, wrap: bool) -> f64 {
    let p = image_to_device.inverse() * peniko::kurbo::Point::new(x + 0.5, y + 0.5);
    let (u, v) = (p.x - 0.5, p.y - 0.5);
    let texel = |ix: f64, iy: f64| {
        let (w, h) = (W as f64, H as f64);
        let (ix, iy) = if wrap {
            (ix.rem_euclid(w), iy.rem_euclid(h))
        } else {
            (ix.clamp(0.0, w - 1.0), iy.clamp(0.0, h - 1.0))
        };
        TEXELS[iy as usize * W as usize + ix as usize] as f64
    };
    let (u0, v0) = (u.floor(), v.floor());
    let (fu, fv) = (u - u0, v - v0);
    let top = texel(u0, v0) * (1.0 - fu) + texel(u0 + 1.0, v0) * fu;
    let bottom = texel(u0, v0 + 1.0) * (1.0 - fu) + texel(u0 + 1.0, v0 + 1.0) * fu;
    top * (1.0 - fv) + bottom * fv
}

fn draw(transform: Affine) -> VelloPainter {
    let data = rgba();
    let mut p = VelloPainter::new();
    p.draw_image(
        &PaintImage {
            data: &data,
            width: W,
            height: H,
            decoded: None,
            frame: None,
            opaque: true,
            sampling: Default::default(),
        },
        transform,
    );
    p
}

/// The issue's case: scale 1 at a whole-pixel origin reproduces every
/// texel, as tiny-skia does. Before #1027 Vello read each pixel between
/// it and its left/top neighbour (the 175 between 153 and 198 of the
/// issue's table).
#[test]
fn an_image_at_a_whole_pixel_origin_samples_its_texels_exactly() {
    let p = draw(Affine::translate((150.0, 37.0)));
    let bt = brush_transform(&p);
    for iy in 0..H {
        for ix in 0..W {
            let got = shader_sample(bt, 150.0 + ix as f32, 37.0 + iy as f32, true, false);
            let want = TEXELS[(iy * W + ix) as usize] as f32;
            assert!(
                (got - want).abs() < 0.01,
                "texel ({ix}, {iy}): sampled {got}, the texel is {want}"
            );
        }
    }
}

/// Off the fixed point: scaled, rotated and at a fractional origin the
/// shader samples at each pixel's centre. (A half-pixel shift applied in
/// IMAGE space rather than device space is right at scale 1 only; this
/// is the fixture that tells the two apart.)
#[test]
fn a_scaled_or_rotated_image_is_sampled_at_pixel_centres() {
    let cases = [
        Affine::translate((10.0, 4.0)) * Affine::scale(2.0),
        Affine::translate((10.3, 4.6)) * Affine::scale_non_uniform(1.5, 2.5),
        Affine::translate((20.0, 3.0)) * Affine::rotate(std::f64::consts::FRAC_PI_2),
    ];
    for m in cases {
        let p = draw(m);
        let bt = brush_transform(&p);
        let bounds = m.transform_rect_bbox(Rect::new(0.0, 0.0, W as f64, H as f64));
        let mut checked = 0;
        for y in bounds.y0.ceil() as i32..bounds.y1.floor() as i32 {
            for x in bounds.x0.ceil() as i32..bounds.x1.floor() as i32 {
                let got = shader_sample(bt, x as f32, y as f32, true, false) as f64;
                let want = centre_bilinear(m, x as f64, y as f64);
                assert!(
                    (got - want).abs() < 0.05,
                    "{m:?} pixel ({x}, {y}): sampled {got}, centre sample {want}"
                );
                checked += 1;
            }
        }
        assert!(checked >= 8, "{m:?}: only {checked} pixels checked");
    }
}

/// `fill_repeating`'s smooth tile goes through the same shader arm.
#[test]
fn a_smooth_repeating_tile_is_sampled_at_pixel_centres() {
    let pixels = peniko::Blob::from(rgba());
    let tile_transform = Affine::scale(1.5);
    // Off the fixed point: a device scale on the fill transform (DPR
    // 1.25), where a shift in the shape's space is not a device half-pixel.
    let fill_transform = Affine::translate((7.0, 3.0)) * Affine::scale(1.25);
    let mut p = VelloPainter::new();
    p.fill_repeating(
        Fill::NonZero,
        fill_transform,
        &RepeatTile {
            pixels: &pixels,
            width: W,
            height: H,
            transform: tile_transform,
            smooth: true,
            premultiplied: true,
        },
        &PaintShape::Rect(Rect::new(0.0, 0.0, 6.0, 3.0)),
    );
    let bt = brush_transform(&p);
    let m = fill_transform * tile_transform;
    // Every pixel of the shape, the seams between tiles included: the
    // fork's Vello wraps each bilinear tap (#1661), so the pixel on a
    // boundary blends texel 3 with texel 0 as a wrapping sample does.
    // Vello's own clamped them, 101-192 of ~250 pixels off on RADV.
    let mut seams = 0;
    for y in 3..6 {
        for x in 7..14 {
            let got = shader_sample(bt, x as f32, y as f32, true, true) as f64;
            let want = centre_bilinear_in(m, x as f64, y as f64, true);
            assert!(
                (got - want).abs() < 0.05,
                "pixel ({x}, {y}): sampled {got}, wrapping centre sample {want}"
            );
            if (want - centre_bilinear(m, x as f64, y as f64)).abs() > 1.0 {
                seams += 1;
            }
        }
    }
    assert!(seams >= 4, "only {seams} pixels sit on a seam");
}

/// #1151 and #1755, GPU half: a repeating background at a fractional
/// position keeps it on the Vello brush and is sampled bilinearly, as the
/// software pattern is. It used to be placed on a whole device pixel and
/// sampled nearest, because Vello clamped its bilinear taps at the tile
/// boundary and a sub-pixel animation pulsed the stripe width; the fork
/// now wraps them. A red/blue 10px tile at `0.5px`, DPR 1: pixel 5's
/// centre is texel 5.0, the inner edge (stepped to pixel 1, it read 4.5).
#[cfg(feature = "software-renderer")]
#[test]
fn a_background_at_a_fractional_position_keeps_it_on_the_gpu() {
    use rinch_core::dom::{DomContent, DomTree};
    let mut doc = crate::RinchDocument::new();
    doc.load_css("html, body { margin: 0; }");
    let body = doc.body();
    let node = doc.create_element("div");
    doc.set_attribute(
        node,
        "style",
        "position: absolute; left: 0; top: 0; width: 60px; height: 20px; \
         background: linear-gradient(to right, red 0 50%, blue 50% 100%) 0.5px 0 / 10px 10px",
    );
    doc.append_child(body, node);
    doc.resolve_layout(100.0, 40.0);
    let mut p = VelloPainter::new();
    let mut layout_cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    crate::paint::paint_document(
        &doc.tree,
        &mut p,
        1.0,
        (100.0, 40.0),
        &mut doc.font_cx,
        &mut layout_cx,
    );
    let (m, t) = brush_transform(&p);
    let inv_det = 1.0 / (m[0] * m[3] - m[1] * m[2]);
    let (a, c) = (inv_det * m[3], -inv_det * m[2]);
    let u = |x: f32, y: f32| a * x + c * y - (a * t[0] + c * t[1]);
    // The centre of device pixel 5 (row 7), where Vello samples, maps to
    // texel 5.0: the tile starts at 0.5.
    let at = u(5.5, 7.5);
    assert!(
        (at - 5.0).abs() < 1e-3,
        "pixel 5's centre is texel {at}; 5.0 is the tile kept at 0.5"
    );
    assert!((m[0] - 1.0).abs() < 1e-6 && m[1] == 0.0 && m[2] == 0.0);
}

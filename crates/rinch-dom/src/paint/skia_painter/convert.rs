//! Conversions from the painter's peniko/kurbo vocabulary to tiny-skia's:
//! transforms, colours, brushes and gradients, paths and strokes.

use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, PathEl, Shape, Stroke as KurboStroke};
use peniko::{Brush, Fill, Gradient, GradientKind};

use tiny_skia::{
    Color as SkColor, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path,
    PathBuilder, SpreadMode, Stroke as SkStroke, Transform,
};

use crate::paint::painter::PaintShape;

/// Convert a kurbo `Affine` to a tiny-skia `Transform`.
///
/// kurbo Affine stores `[sx, ky, kx, sy, tx, ty]` which maps directly
/// to tiny-skia's `Transform::from_row(sx, ky, kx, sy, tx, ty)`.
pub(super) fn affine_to_transform(a: Affine) -> Transform {
    let c = a.as_coeffs();
    Transform::from_row(
        c[0] as f32,
        c[1] as f32,
        c[2] as f32,
        c[3] as f32,
        c[4] as f32,
        c[5] as f32,
    )
}

/// Premultiply one straight-alpha colour channel by `alpha`, **rounding to
/// nearest** rather than truncating (#461, #473).
///
/// The exact value is `c * alpha / 255`. `(c * alpha + 127) / 255` in integer
/// arithmetic is that value rounded to nearest, exactly and with no float:
/// `floor((x + 127) / 255)` and `floor((x + 127.5) / 255)` cannot differ for an
/// integer `x`, and a tie would need `2 * c * alpha` to be an odd multiple of
/// `255`, which an even number is not. It agrees with `draw_image`'s
/// `(c as f32 * af + 0.5) as u8` over the whole domain.
///
/// It is **not** the `+128` that `blit_rgba` uses. `+128` is *not* a
/// tie-breaking rule — since no tie exists in this domain, round-half-up and
/// round-to-nearest are the same function, so "round-half-up" would mean `+127`.
/// What `+128` does is round up at a fraction of `127/255 ≈ 0.498`, i.e. it
/// applies round-to-nearest against a threshold biased low by `1/510`, and so
/// disagrees at `c * alpha ≡ 127 (mod 255)` — 128 of the 65 536 pairs. Both
/// facts are pinned by
/// `the_helper_agrees_with_the_float_spelling_and_not_with_plus_128`.
///
/// **The premultiplied invariant survives the rounding**, which is what tiny-skia
/// validates: `c <= 255` gives `c * alpha / 255 <= alpha`, and rounding a value
/// that is at most `alpha` cannot exceed `alpha` because the tie case does not
/// arise. Proved over the whole 256x256 domain, against tiny-skia's own
/// `PremultipliedColorU8::from_rgba`, by `rounding_never_breaks_the_premultiplied_invariant`.
#[inline]
pub(super) fn premultiply_channel(c: u8, alpha: u8) -> u8 {
    ((c as u16 * alpha as u16 + 127) / 255) as u8
}

/// Convert a peniko `AlphaColor<Srgb>` to a tiny-skia `Color`.
pub(super) fn to_skia_color(c: AlphaColor<Srgb>) -> SkColor {
    let rgba = c.to_rgba8();
    SkColor::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// Convert a peniko `Fill` rule to tiny-skia `FillRule`.
pub(super) fn to_fill_rule(fill: Fill) -> FillRule {
    match fill {
        Fill::NonZero => FillRule::Winding,
        Fill::EvenOdd => FillRule::EvenOdd,
    }
}

/// Convert a peniko `Brush` to a tiny-skia `Paint`.
///
/// Returns `None` for image brushes (not supported).
pub(super) fn brush_to_paint(brush: &Brush) -> Option<Paint<'static>> {
    match brush {
        Brush::Solid(color) => Some(Paint {
            shader: tiny_skia::Shader::SolidColor(to_skia_color(*color)),
            anti_alias: true,
            ..Paint::default()
        }),
        Brush::Gradient(gradient) => gradient_to_paint(gradient),
        Brush::Image(_) => {
            // Image brushes not supported in software renderer
            None
        }
    }
}

/// Convert a peniko `Gradient` to a tiny-skia `Paint`.
pub(super) fn gradient_to_paint(gradient: &Gradient) -> Option<Paint<'static>> {
    let stops: Vec<GradientStop> = gradient
        .stops
        .iter()
        .map(|s| {
            let color = s.color.to_alpha_color::<Srgb>();
            GradientStop::new(s.offset, to_skia_color(color))
        })
        .collect();

    if stops.is_empty() {
        return None;
    }

    let spread = match gradient.extend {
        peniko::Extend::Pad => SpreadMode::Pad,
        peniko::Extend::Repeat => SpreadMode::Repeat,
        peniko::Extend::Reflect => SpreadMode::Reflect,
    };

    let shader = match &gradient.kind {
        GradientKind::Linear(linear) => {
            let start = tiny_skia::Point {
                x: linear.start.x as f32,
                y: linear.start.y as f32,
            };
            let end = tiny_skia::Point {
                x: linear.end.x as f32,
                y: linear.end.y as f32,
            };
            LinearGradient::new(start, end, stops, spread, Transform::identity())?
        }
        GradientKind::Radial(radial) => {
            // tiny-skia RadialGradient: center of end circle, radius of end circle,
            // center of start circle, radius of start circle
            let start = tiny_skia::Point {
                x: radial.start_center.x as f32,
                y: radial.start_center.y as f32,
            };
            let end = tiny_skia::Point {
                x: radial.end_center.x as f32,
                y: radial.end_center.y as f32,
            };
            tiny_skia::RadialGradient::new(
                start,
                0.0,
                end,
                radial.end_radius,
                stops,
                spread,
                Transform::identity(),
            )?
        }
        GradientKind::Sweep(sweep) => {
            let (start, end) = sweep_span_degrees(sweep.start_angle, sweep.end_angle);
            let center = tiny_skia::Point {
                x: sweep.center.x as f32,
                y: sweep.center.y as f32,
            };
            tiny_skia::SweepGradient::new(center, start, end, stops, spread, Transform::identity())?
        }
    };

    Some(Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    })
}

/// How far [`sweep_span_degrees`] moves an end of a sweep, in degrees (1.7e-5
/// radians: under a pixel at any radius below 50 000 px).
pub(super) const SWEEP_NUDGE_DEGREES: f32 = 1e-3;

/// A peniko sweep's start and end angles (radians) as the degrees tiny-skia's
/// `SweepGradient` takes, moved where tiny-skia 0.12 would draw them wrongly
/// (#2719). Its sweep maps the angle `a` (in turns) to `a * scale + bias`,
/// `scale = 1 / (t1 - t0)`, `bias = -scale * t0`, but adds that step only
/// when `scale != 1 && bias != 0` (Skia's is `||`): a sweep that starts at
/// 0° and ends short of 360° (a repeating conic gradient whose first stop is
/// at 0°) is drawn over the whole turn, and one a full turn long that starts
/// elsewhere is not shifted.
///
/// - **Starts at 0°:** both ends move back by [`SWEEP_NUDGE_DEGREES`], so the
///   bias is no longer 0 and the span, which is a repeating gradient's
///   period, stays exactly what it was. The whole sweep turns by 0.001°.
///   Moving only the start (review of #2719) made every period 0.001° too long,
///   and over the turn that added up: a 1° period was 0.35° late by the seam.
/// - **A full turn from elsewhere:** the end moves on by the nudge, so the
///   scale is no longer 1. The period is then 0.001° too long, but a period a
///   full turn long is seen at most once, so nothing builds up.
///
/// The arithmetic is tiny-skia's own, in `f32`. A span of exactly `0..360`
/// needs no step and is left alone.
pub(super) fn sweep_span_degrees(start_radians: f32, end_radians: f32) -> (f32, f32) {
    let (mut start, mut end) = (start_radians.to_degrees(), end_radians.to_degrees());
    for _ in 0..2 {
        let (t0, t1) = (start / 360.0, end / 360.0);
        let scale = 1.0 / (t1 - t0);
        let bias = -scale * t0;
        let needed = scale != 1.0 || bias != 0.0;
        let added = scale != 1.0 && bias != 0.0;
        if needed == added {
            break;
        }
        if bias == 0.0 {
            start -= SWEEP_NUDGE_DEGREES;
            end -= SWEEP_NUDGE_DEGREES;
        } else {
            end += SWEEP_NUDGE_DEGREES;
        }
    }
    (start, end)
}

/// Convert a `PaintShape` to a tiny-skia `Path`.
pub(super) fn shape_to_path(shape: &PaintShape) -> Option<Path> {
    match shape {
        PaintShape::Rect(r) => {
            let rect =
                tiny_skia::Rect::from_ltrb(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32)?;
            Some(PathBuilder::from_rect(rect))
        }
        PaintShape::RoundedRect(rr) => {
            // Use kurbo's path_elements to convert rounded rect to path commands
            let mut pb = PathBuilder::new();
            for el in rr.path_elements(0.1) {
                match el {
                    PathEl::MoveTo(p) => pb.move_to(p.x as f32, p.y as f32),
                    PathEl::LineTo(p) => pb.line_to(p.x as f32, p.y as f32),
                    PathEl::QuadTo(p1, p2) => {
                        pb.quad_to(p1.x as f32, p1.y as f32, p2.x as f32, p2.y as f32)
                    }
                    PathEl::CurveTo(p1, p2, p3) => pb.cubic_to(
                        p1.x as f32,
                        p1.y as f32,
                        p2.x as f32,
                        p2.y as f32,
                        p3.x as f32,
                        p3.y as f32,
                    ),
                    PathEl::ClosePath => pb.close(),
                }
            }
            pb.finish()
        }
        PaintShape::BezPath(bp) => {
            let mut pb = PathBuilder::new();
            for el in bp.elements() {
                match *el {
                    PathEl::MoveTo(p) => pb.move_to(p.x as f32, p.y as f32),
                    PathEl::LineTo(p) => pb.line_to(p.x as f32, p.y as f32),
                    PathEl::QuadTo(p1, p2) => {
                        pb.quad_to(p1.x as f32, p1.y as f32, p2.x as f32, p2.y as f32)
                    }
                    PathEl::CurveTo(p1, p2, p3) => pb.cubic_to(
                        p1.x as f32,
                        p1.y as f32,
                        p2.x as f32,
                        p2.y as f32,
                        p3.x as f32,
                        p3.y as f32,
                    ),
                    PathEl::ClosePath => pb.close(),
                }
            }
            pb.finish()
        }
        PaintShape::Circle(c) => {
            PathBuilder::from_circle(c.center.x as f32, c.center.y as f32, c.radius as f32)
        }
        PaintShape::Line(l) => {
            let mut pb = PathBuilder::new();
            pb.move_to(l.p0.x as f32, l.p0.y as f32);
            pb.line_to(l.p1.x as f32, l.p1.y as f32);
            pb.finish()
        }
    }
}

/// The rect `r` as a closed path whose last edge is an explicit `line_to` its
/// start (see [`close_explicitly`]).
pub(super) fn explicit_rect(r: &peniko::kurbo::Rect) -> Option<Path> {
    let (x0, y0, x1, y1) = (r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32);
    let mut pb = PathBuilder::with_capacity(6, 6);
    pb.move_to(x0, y0);
    pb.line_to(x1, y0);
    pb.line_to(x1, y1);
    pb.line_to(x0, y1);
    pb.line_to(x0, y0);
    pb.close();
    pb.finish()
}

/// `path` with every implicit closing segment made explicit (a `line_to` the
/// contour's start before its `close`), or `None` when no contour has one
/// (no `Close`, or each closes where it started) and `path` is drawn as is.
/// See `TinySkiaPainter::stroke` (#2344).
pub(super) fn close_explicitly(path: &Path) -> Option<Path> {
    use tiny_skia::PathSegment as S;
    let mut start = None;
    let mut last = None;
    let mut needed = false;
    for seg in path.segments() {
        match seg {
            S::MoveTo(p) => {
                start = Some(p);
                last = Some(p);
            }
            S::LineTo(p) | S::QuadTo(_, p) | S::CubicTo(_, _, p) => last = Some(p),
            S::Close => {
                needed |= start != last;
                last = start;
            }
        }
    }
    if !needed {
        return None;
    }
    let mut pb = PathBuilder::new();
    let mut start = None;
    let mut last = None;
    for seg in path.segments() {
        match seg {
            S::MoveTo(p) => {
                pb.move_to(p.x, p.y);
                start = Some(p);
                last = Some(p);
            }
            S::LineTo(p) => {
                pb.line_to(p.x, p.y);
                last = Some(p);
            }
            S::QuadTo(a, p) => {
                pb.quad_to(a.x, a.y, p.x, p.y);
                last = Some(p);
            }
            S::CubicTo(a, b, p) => {
                pb.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y);
                last = Some(p);
            }
            S::Close => {
                if let Some(s) = start
                    && start != last
                {
                    pb.line_to(s.x, s.y);
                }
                pb.close();
                last = start;
            }
        }
    }
    pb.finish()
}

/// Convert a kurbo `Stroke` to a tiny-skia `Stroke`.
pub(super) fn to_skia_stroke(stroke: &KurboStroke) -> SkStroke {
    let line_cap = match stroke.start_cap {
        peniko::kurbo::Cap::Butt => LineCap::Butt,
        peniko::kurbo::Cap::Round => LineCap::Round,
        peniko::kurbo::Cap::Square => LineCap::Square,
    };
    let line_join = match stroke.join {
        peniko::kurbo::Join::Bevel => LineJoin::Bevel,
        peniko::kurbo::Join::Miter => LineJoin::Miter,
        peniko::kurbo::Join::Round => LineJoin::Round,
    };
    let dash = if !stroke.dash_pattern.is_empty() {
        let pattern: Vec<f32> = stroke.dash_pattern.iter().map(|d| *d as f32).collect();
        tiny_skia::StrokeDash::new(pattern, stroke.dash_offset as f32)
    } else {
        None
    };
    SkStroke {
        width: stroke.width as f32,
        miter_limit: stroke.miter_limit as f32,
        line_cap,
        line_join,
        dash,
    }
}

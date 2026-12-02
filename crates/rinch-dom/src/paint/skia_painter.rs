//! Software rendering backend using tiny-skia.
//!
//! Implements the [`Painter`] trait for CPU-based rasterization.

use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, PathEl, Shape, Stroke as KurboStroke};
use peniko::{Brush, Fill, FontData, Gradient, GradientKind};

use tiny_skia::{
    Color as SkColor, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, PixmapRef, SpreadMode, Stroke as SkStroke, Transform,
};

use super::glyph_atlas::{
    AtlasStats, GlyphMask, Looked, MaskKind, RunSpec, SharedAtlas, atlas_scale, place, thread_atlas,
};
use super::painter::{BlendMode, GlyphSynthesis, PaintGlyph, PaintImage, PaintShape, Painter};

mod try_new;

// ── Conversion helpers ────────────────────────────────────────────────────

/// Convert a kurbo `Affine` to a tiny-skia `Transform`.
///
/// kurbo Affine stores `[sx, ky, kx, sy, tx, ty]` which maps directly
/// to tiny-skia's `Transform::from_row(sx, ky, kx, sy, tx, ty)`.
fn affine_to_transform(a: Affine) -> Transform {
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
fn premultiply_channel(c: u8, alpha: u8) -> u8 {
    ((c as u16 * alpha as u16 + 127) / 255) as u8
}

/// Convert a peniko `AlphaColor<Srgb>` to a tiny-skia `Color`.
fn to_skia_color(c: AlphaColor<Srgb>) -> SkColor {
    let rgba = c.to_rgba8();
    SkColor::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// Convert a peniko `Fill` rule to tiny-skia `FillRule`.
fn to_fill_rule(fill: Fill) -> FillRule {
    match fill {
        Fill::NonZero => FillRule::Winding,
        Fill::EvenOdd => FillRule::EvenOdd,
    }
}

/// Convert a peniko `Brush` to a tiny-skia `Paint`.
///
/// Returns `None` for image brushes (not supported).
fn brush_to_paint(brush: &Brush) -> Option<Paint<'static>> {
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
fn gradient_to_paint(gradient: &Gradient) -> Option<Paint<'static>> {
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
const SWEEP_NUDGE_DEGREES: f32 = 1e-3;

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
fn sweep_span_degrees(start_radians: f32, end_radians: f32) -> (f32, f32) {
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
fn shape_to_path(shape: &PaintShape) -> Option<Path> {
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
fn explicit_rect(r: &peniko::kurbo::Rect) -> Option<Path> {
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
fn close_explicitly(path: &Path) -> Option<Path> {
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
fn to_skia_stroke(stroke: &KurboStroke) -> SkStroke {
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

// ── Device-space rectangles ───────────────────────────────────────────────

/// A half-open rectangle of whole device pixels, `[x0, x1) x [y0, y1)`.
///
/// The painter's bookkeeping unit for *where pixels may have been written*:
/// a clip mask's non-zero area, the part of a layer anything was drawn into.
/// It is always a conservative over-estimate — every rule that uses one is
/// "outside this rect nothing changed", never the converse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DeviceRect {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl DeviceRect {
    const EMPTY: DeviceRect = DeviceRect {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    fn full(w: u32, h: u32) -> Self {
        DeviceRect {
            x0: 0,
            y0: 0,
            x1: w,
            y1: h,
        }
    }

    fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    fn area(self) -> u64 {
        if self.is_empty() {
            0
        } else {
            (self.x1 - self.x0) as u64 * (self.y1 - self.y0) as u64
        }
    }

    fn intersect(self, o: DeviceRect) -> DeviceRect {
        let r = DeviceRect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        };
        if r.is_empty() { Self::EMPTY } else { r }
    }

    fn union(self, o: DeviceRect) -> DeviceRect {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return self;
        }
        DeviceRect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    /// The device pixels a local-space rect can touch under `ts`, padded by
    /// `pad` device pixels and clamped to a `w x h` surface. The padding is
    /// what covers anti-aliasing and nearest-neighbour rounding at the edges;
    /// it is applied in floating point before the cast, because `as` on a
    /// float saturates and adding to the result of one can overflow.
    ///
    /// A transform that produces a non-finite corner answers the whole
    /// surface: a guess narrower than the truth is the one wrong answer.
    #[allow(clippy::too_many_arguments)]
    fn from_local(
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        ts: Transform,
        pad: f32,
        w: u32,
        h: u32,
    ) -> DeviceRect {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (px, py) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let dx = ts.sx * px + ts.kx * py + ts.tx;
            let dy = ts.ky * px + ts.sy * py + ts.ty;
            min_x = min_x.min(dx);
            min_y = min_y.min(dy);
            max_x = max_x.max(dx);
            max_y = max_y.max(dy);
        }
        if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
            return DeviceRect::full(w, h);
        }
        let c = |v: f32, limit: u32| -> u32 { (v as f64).clamp(0.0, limit as f64) as u32 };
        let r = DeviceRect {
            x0: c((min_x - pad).floor(), w),
            y0: c((min_y - pad).floor(), h),
            x1: c((max_x + pad).ceil(), w),
            y1: c((max_y + pad).ceil(), h),
        };
        if r.is_empty() { DeviceRect::EMPTY } else { r }
    }
}

/// The pixels `shape`, drawn through `ts` onto a `w` x `h` surface, covers
/// completely: anti-aliased coverage exactly 255 on each. `EMPTY` when there
/// is no such rect or the question cannot be answered cheaply.
///
/// Answers only for a `Rect` or `RoundedRect` under a transform that keeps it
/// axis-aligned (no rotation or skew); anything else is `EMPTY`, which only
/// costs the work it would have saved. A pixel `i` spans `[i, i + 1)`, so the
/// fully covered columns of an edge pair `a..b` are `ceil(a)..floor(b)`; one
/// more pixel is given up on each side as margin against the rasteriser's
/// fixed-point edges — except at an edge lying on or past the surface's own,
/// where there is no pixel beyond to be partly covered. A rounded rect
/// answers for its rect inset by its largest radius on every side, which lies
/// inside the rounded shape. Debug builds check every answer this is trusted
/// with against the rasteriser ([`debug_assert_full`]).
fn full_coverage_rect(shape: &PaintShape, ts: Transform, w: u32, h: u32) -> DeviceRect {
    if ts.kx != 0.0 || ts.ky != 0.0 {
        return DeviceRect::EMPTY;
    }
    let (rect, inset) = match shape {
        PaintShape::Rect(rect) => (*rect, 0.0),
        PaintShape::RoundedRect(rr) => {
            let rad = rr.radii();
            let inset = rad
                .top_left
                .max(rad.top_right)
                .max(rad.bottom_right)
                .max(rad.bottom_left);
            (rr.rect(), inset)
        }
        _ => return DeviceRect::EMPTY,
    };
    let (x0, x1) = (rect.x0.min(rect.x1) + inset, rect.x0.max(rect.x1) - inset);
    let (y0, y1) = (rect.y0.min(rect.y1) + inset, rect.y0.max(rect.y1) - inset);
    let (sx, sy) = (ts.sx as f64, ts.sy as f64);
    let (tx, ty) = (ts.tx as f64, ts.ty as f64);
    let (dx0, dx1) = (sx * x0 + tx, sx * x1 + tx);
    let (dy0, dy1) = (sy * y0 + ty, sy * y1 + ty);
    let (dx0, dx1) = (dx0.min(dx1), dx0.max(dx1));
    let (dy0, dy1) = (dy0.min(dy1), dy0.max(dy1));
    if !(dx0.is_finite() && dx1.is_finite() && dy0.is_finite() && dy1.is_finite()) {
        return DeviceRect::EMPTY;
    }
    let lo = |v: f64| if v <= 0.0 { 0.0 } else { v.ceil() + 1.0 };
    let hi = |v: f64, limit: u32| {
        if v >= limit as f64 {
            limit as f64
        } else {
            v.floor() - 1.0
        }
    };
    let (ix0, ix1) = (lo(dx0), hi(dx1, w));
    let (iy0, iy1) = (lo(dy0), hi(dy1, h));
    if !(ix0 < ix1 && iy0 < iy1) {
        return DeviceRect::EMPTY;
    }
    DeviceRect {
        x0: ix0 as u32,
        y0: iy0 as u32,
        x1: ix1 as u32,
        y1: iy1 as u32,
    }
}

/// Debug builds check a [`full_coverage_rect`] answer the painter is about to
/// rely on against the mask itself: every byte of `r` must be 255. Called with
/// a scratch fill of the path for a clip that is skipped, and with the
/// enclosing mask for an intersection that is skipped — so every debug test
/// in the workspace is an oracle for the claim. Nothing pooled or counted is
/// touched.
#[cfg(debug_assertions)]
fn debug_assert_full(mask: &Mask, r: DeviceRect, what: &str) {
    let stride = mask.width() as usize;
    let data = mask.data();
    for y in r.y0 as usize..r.y1 as usize {
        let row = &data[y * stride + r.x0 as usize..y * stride + r.x1 as usize];
        if let Some(i) = row.iter().position(|&c| c != 255) {
            panic!(
                "push_clip: {what} is not fully covered over {r:?}: coverage {} at ({}, {y})",
                row[i],
                r.x0 as usize + i
            );
        }
    }
}

/// Whether `inner` lies inside `outer` (an empty `inner` lies inside anything).
fn device_rect_within(inner: DeviceRect, outer: DeviceRect) -> bool {
    inner.is_empty()
        || (outer.x0 <= inner.x0
            && inner.x1 <= outer.x1
            && outer.y0 <= inner.y0
            && inner.y1 <= outer.y1)
}

/// Anti-aliased coverage can reach the pixel past a geometric edge, and a
/// nearest-sampled pixmap can round one pixel either way; two pixels covers
/// both with a pixel to spare. Bookkeeping only — no pixel depends on it.
const DEVICE_PAD: f32 = 2.0;

/// How many separate rects [`Touched`] keeps.
const TOUCHED_RECTS: usize = 4;

/// The device pixels drawn into an open layer so far: up to
/// [`TOUCHED_RECTS`] disjoint rects, each a conservative over-estimate, as
/// [`DeviceRect`] is.
///
/// One bounding rect is what the layer's pop composites and clears, and the
/// cost of both is its area. A layer whose content is in two places far apart
/// — a stacking context's group holding a `position: fixed` box drawn at the
/// other end of the window (#549) — had its whole bounding rect composited,
/// nearly all of it transparent. So a rect is kept apart from the others
/// while joining it to any of them would cover more new pixels than the
/// smaller of the two has; and joined to the one it grows least once all of
/// them are taken. Rects that overlap are always joined: each is composited
/// on its own, and an overlap composited twice would draw twice.
#[derive(Clone, Copy, Debug)]
struct Touched {
    rects: [DeviceRect; TOUCHED_RECTS],
    len: usize,
}

impl Touched {
    const EMPTY: Touched = Touched {
        rects: [DeviceRect::EMPTY; TOUCHED_RECTS],
        len: 0,
    };

    fn one(r: DeviceRect) -> Self {
        let mut t = Self::EMPTY;
        if !r.is_empty() {
            t.rects[0] = r;
            t.len = 1;
        }
        t
    }

    fn rects(&self) -> &[DeviceRect] {
        &self.rects[..self.len]
    }

    fn bounds(&self) -> DeviceRect {
        self.rects()
            .iter()
            .fold(DeviceRect::EMPTY, |b, r| b.union(*r))
    }

    /// The pixels covered: the rects are disjoint.
    fn area(&self) -> u64 {
        self.rects().iter().map(|r| r.area()).sum()
    }

    fn remove(&mut self, i: usize) {
        self.len -= 1;
        self.rects[i] = self.rects[self.len];
    }

    /// Record that `r` may have been written.
    #[inline]
    fn add(&mut self, r: DeviceRect) {
        self.add_at(r, 0);
    }

    fn add_at(&mut self, r: DeviceRect, depth: u32) {
        if r.is_empty() || self.rects().iter().any(|e| device_rect_within(r, *e)) {
            return;
        }
        // A rect that overlaps one already kept, where joining the two would
        // cover more new pixels than the smaller has: only its parts outside
        // that one are added, while there is room for them. A fixed box drawn
        // just past its card's edge is the shape (#549), and the padding that
        // makes every rect conservative makes such neighbours overlap. Twice
        // at most, so a rect is cut a bounded number of times.
        if depth < 2
            && let Some(e) = self
                .rects()
                .iter()
                .copied()
                .find(|e| !e.intersect(r).is_empty())
        {
            let grown = e.union(r).area() - e.area();
            let own = r.area() - e.intersect(r).area();
            let pieces = outside(r, e);
            if grown - own > e.area().min(r.area())
                && self.len + pieces.iter().filter(|p| !p.is_empty()).count() <= TOUCHED_RECTS
            {
                for p in pieces {
                    self.add_at(p, depth + 1);
                }
                return;
            }
        }
        let mut r = r;
        loop {
            let mut joined = false;
            let mut i = 0;
            while i < self.len {
                let e = self.rects[i];
                let u = e.union(r);
                let waste = u.area().saturating_sub(e.area() + r.area());
                if !e.intersect(r).is_empty() || waste <= e.area().min(r.area()) {
                    r = u;
                    self.remove(i);
                    joined = true;
                } else {
                    i += 1;
                }
            }
            if joined {
                // `r` grew, and may now reach a rect it did not.
                continue;
            }
            if self.len < TOUCHED_RECTS {
                self.rects[self.len] = r;
                self.len += 1;
                return;
            }
            let cheapest = (0..self.len)
                .min_by_key(|&i| self.rects[i].union(r).area() - self.rects[i].area())
                .unwrap_or(0);
            r = r.union(self.rects[cheapest]);
            self.remove(cheapest);
        }
    }
}

/// The parts of `r` outside `e`, which it overlaps: the bands above and below
/// `e` across `r`'s width, and those left and right of it across their
/// shared rows. Disjoint, and each may be empty.
fn outside(r: DeviceRect, e: DeviceRect) -> [DeviceRect; 4] {
    let (y0, y1) = (r.y0.max(e.y0), r.y1.min(e.y1));
    [
        DeviceRect { y1: e.y0, ..r },
        DeviceRect { y0: e.y1, ..r },
        DeviceRect {
            y0,
            y1,
            x1: e.x0,
            ..r
        },
        DeviceRect {
            y0,
            y1,
            x0: e.x1,
            ..r
        },
    ]
}

// ── Clip masks ────────────────────────────────────────────────────────────

/// A clip mask plus the part of it that can be non-zero.
///
/// tiny-skia takes a mask only at the size of the pixmap it masks, so a mask
/// is always surface-sized; what `bounds` buys is that nothing ever *touches*
/// more of it than the clip covers. Creating one costs nothing (it comes
/// zeroed out of the pool), filling it costs its path, intersecting it with
/// its parent costs its bounds, and returning it to the pool costs zeroing its
/// bounds again. Before, every one of those was a whole-surface pass — the
/// allocation's zeroing included — per clip push (card K24, #F3 of the paint
/// audit).
struct ClipMask {
    mask: Mask,
    /// Outside this rect every byte of `mask` is zero.
    bounds: DeviceRect,
    /// Inside this rect every byte of `mask` is 255 — a conservative
    /// under-estimate, `EMPTY` whenever unknown (#907). A clip whose own
    /// non-zero area lies inside it needs no intersection: `m * 255` rounds
    /// back to `m`.
    full: DeviceRect,
    /// This mask is a partial repaint's damage clip and nothing else: no clip
    /// is open above it, not even one [`TinySkiaPainter::push_clip`] skipped
    /// (#1007). Only [`TinySkiaPainter::push_damage_clip`] sets it; see
    /// [`TinySkiaPainter::draw_is_masked`] for what it buys.
    damage_only: bool,
}

// ── Layer state ───────────────────────────────────────────────────────────

/// Saved state for clip/layer operations.
enum LayerState {
    /// A push that changed nothing, so its pop restores nothing.
    ///
    /// The stack has to stay balanced whatever a push decided to do, so a
    /// fast path that skips its work still pushes — and this is the only
    /// spelling of "skipped" that is true. `Clip { previous_mask: None }` is
    /// *not* a way to say it: that is the claim that nothing was clipping,
    /// and popping it installs that claim over whatever really was. See
    /// [`TinySkiaPainter::push_layer`]'s near-opaque branch (#560) and the
    /// rule stated in [`TinySkiaPainter::push_clip`].
    Noop,
    /// A clip [`TinySkiaPainter::push_clip`] skipped (#907) directly over the
    /// damage clip: it changed no mask byte, but it is a clip, so the damage
    /// mask stops being `damage_only` until the pop gives that back (#1007).
    DamageShadowed,
    /// A clip layer — just a saved mask to restore on pop.
    Clip { previous_mask: Option<ClipMask> },
    /// An opacity/blend layer — content drawn to a temporary pixmap.
    ///
    /// The clip mask in force at the push is left in place for the layer's
    /// content (balanced pushes and pops inside the layer restore it before
    /// the matching pop), so nothing about it is saved here.
    Opacity {
        parent_pixmap: Pixmap,
        /// The parent's written-area bookkeeping, restored on pop.
        parent_touched: Option<Touched>,
        opacity: f32,
        /// How the layer is composited back: source-over, or `Plus` for a
        /// [`BlendMode::Plus`] layer (a blurred `text-shadow`'s kernel taps,
        /// #980). `Saturation` is composited source-over, as it always was.
        blend: tiny_skia::BlendMode,
    },
}

/// One open [`Painter::lift_clips`] (#549): what to put back when it ends.
///
/// The clip mask in force while it is open is the one in force below the
/// lowest clip it lifted, which that clip's own [`LayerState::Clip`] owns (as
/// the mask to restore when it is popped). It is moved out of there into
/// `clip_mask` for the length of the lift, and moved back at the end, so
/// nothing is copied, filled or pooled; the layers above it, opacity groups
/// included, stay open and are drawn into as before.
struct LiftedMask {
    /// The mask in force when the lift began (the lifted clips' own).
    saved: Option<ClipMask>,
    /// The `layer_stack` index of the lowest lifted clip whose mask was moved,
    /// or `None` when no clip among the lifted layers changed the mask (each
    /// was skipped, #907) and the mask in force stayed where it was.
    slot: Option<usize>,
    /// The lift set `damage_only` on the mask it draws with: a skipped clip
    /// over the damage clip (`LayerState::DamageShadowed`) was among the
    /// lifted layers, so below them the damage clip is alone (#1007).
    shadow_lifted: bool,
}

// ── Painter statistics ────────────────────────────────────────────────────

/// What the software painter did, for the perf counters.
///
/// The painter has no document to count into, so it counts here and the
/// shell folds a frame's worth into the document's
/// [`PerfCounters`](crate::perf::PerfCounters) with
/// [`TinySkiaPainter::take_stats`]. See `docs/src/guide/performance.md`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkiaPainterStats {
    /// The glyph-mask atlas's hits, misses and evictions for this painter's
    /// draws (#2286; it uploads nothing here).
    pub atlas: AtlasStats,
    /// Clip masks pushed (`push_clip` calls).
    pub clip_masks: u64,
    /// Mask pixels those pushes worked over: the clip's bounds, filled and
    /// intersected. A surface-sized clip costs the surface; a small one its
    /// own area; one that fully covers the clip enclosing it, nothing; one lying
    /// wholly inside the enclosing clip's fully covered area, its fill alone
    /// (#907).
    pub clip_mask_px: u64,
    /// Opacity layers opened (`push_layer` calls that allocated a layer).
    pub layers: u64,
    /// Layer pixels composited back onto their parent.
    pub layer_px: u64,
    /// Surface-sized buffers (masks and layer pixmaps) newly allocated, as
    /// opposed to reused from the pool. Zero in a steady state.
    pub surface_allocs: u64,
    /// Images premultiplied at draw time. Zero for a cached `<img>` or
    /// `background-image` after its first software paint; a live frame
    /// source (`RenderSurface`, video, `GameViewport`) is premultiplied on
    /// every draw — unless it was submitted opaque, and then never.
    pub image_premultiplies: u64,
    /// Opaque images copied straight into the surface row by row, with no
    /// premultiply and no `draw_pixmap` (#361 — a software `GameViewport` or
    /// video frame): a draw with no rotation or skew, a positive scale, destination edges on whole pixels, and a clip that is fully on or fully off wherever the frame lands. Scaled
    /// draws count too; only scale 1 is a plain `memcpy` per row.
    pub opaque_image_copies: u64,
    /// Erases (`Painter::erase`, a `GameViewport` clearing its box, #1866)
    /// done as a plain `Source`-transparent rect fill: a square rect under no
    /// rotation or skew and no clip mask where it lands. The others blend a
    /// path `destination-out`.
    pub rect_erases: u64,
    /// Pooled surface-sized buffers released by
    /// [`TinySkiaPainter::end_frame`] because no recent frame needed that
    /// many at once.
    pub surface_trims: u64,
}

impl SkiaPainterStats {
    /// Add these counts to the current frame of `perf`.
    pub fn add_to(&self, perf: &crate::perf::PerfCounters) {
        use crate::perf::Counter;
        self.atlas.add_to(perf);
        perf.add(Counter::ClipMasks, self.clip_masks);
        perf.add(Counter::ClipMaskPx, self.clip_mask_px);
        perf.add(Counter::PaintLayers, self.layers);
        perf.add(Counter::LayerPx, self.layer_px);
        perf.add(Counter::PaintSurfaceAllocs, self.surface_allocs);
        perf.add(Counter::ImagePremultiplies, self.image_premultiplies);
        perf.add(Counter::OpaqueImageCopies, self.opaque_image_copies);
        perf.add(Counter::RectErases, self.rect_erases);
        perf.add(Counter::PaintSurfaceTrims, self.surface_trims);
    }
}

/// The `[a, b)` columns of row `y` of `dst` that lie inside `inner` (a
/// clip's fully covered rect, already intersected with `dst`); `(dst.x0,
/// dst.x0)` when the row misses it.
fn inner_span(inner: DeviceRect, y: u32, dst: DeviceRect) -> (u32, u32) {
    if inner.is_empty() || y < inner.y0 || y >= inner.y1 {
        (dst.x0, dst.x0)
    } else {
        (inner.x0, inner.x1)
    }
}

// ── TinySkiaPainter ───────────────────────────────────────────────────────

/// Pooled surface-sized buffers kept per painter. A frame reaches this depth
/// only with that many clips or layers open at once.
const POOL_MAX: usize = 8;

/// How many recent frames' peak buffer use the pool is sized to. A buffer
/// beyond the largest peak in this window is released at the end of a frame,
/// so an app that once nested deeply does not keep the extra surfaces for
/// the rest of the session, while one that alternates between two depths
/// does not reallocate every other frame.
const POOL_TRIM_WINDOW: usize = 8;

/// Live and peak counts of one kind of pooled buffer, and the recent peaks
/// the pool is trimmed to.
#[derive(Default)]
struct PoolUse {
    /// Buffers of this kind currently out of the pool (in the clip stack or
    /// the layer stack).
    live: usize,
    /// The most `live` has been since the last `end_frame`.
    peak: usize,
    /// The peaks of the last [`POOL_TRIM_WINDOW`] frames, newest last.
    recent: std::collections::VecDeque<usize>,
}

impl PoolUse {
    fn acquired(&mut self) {
        self.live += 1;
        self.peak = self.peak.max(self.live);
    }

    fn released(&mut self) {
        self.live = self.live.saturating_sub(1);
    }

    /// Close a frame and answer how many buffers the pool should keep.
    fn end_frame(&mut self) -> usize {
        if self.recent.len() == POOL_TRIM_WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(self.peak);
        self.peak = self.live;
        self.recent.iter().copied().max().unwrap_or(0)
    }
}

/// Software rendering backend using tiny-skia.
///
/// Rasterizes directly to an RGBA pixel buffer. All drawing operations are
/// immediate — there is no command recording step.
pub struct TinySkiaPainter {
    pixmap: Pixmap,
    /// Current clip mask (intersection of all active clip layers).
    clip_mask: Option<ClipMask>,
    /// Stack of saved layer states.
    layer_stack: Vec<LayerState>,
    /// The open [`Painter::lift_clips`], innermost last (#549).
    lifted: Vec<LiftedMask>,
    /// The depth of `layer_stack` at each open `push_layer` /
    /// `push_isolated_layer` (not clips): subpixel (LCD) text is grey while
    /// any is open, as on the GPU, whatever the push saved (#2286 stage 3).
    layer_marks: Vec<usize>,
    /// See [`Self::set_subpixel_text`].
    subpixel_text: bool,
    /// The glyph masks text is drawn from: the thread's atlas, shared with
    /// every other painter on it (#2286), unless [`Self::set_glyph_atlas`]
    /// gave this painter its own.
    atlas: SharedAtlas,
    /// This painter's id in `atlas` (its frames protect what they drew).
    atlas_painter: u32,
    /// Scratch RGBA buffer a glyph is coloured into before it is drawn.
    glyph_scratch: Vec<u8>,
    /// Scratch for a run's atlas keys and glyph origins, reused across runs.
    glyph_keys: Vec<(u32, u8)>,
    glyph_origins: Vec<(f32, f32)>,
    /// All-zero surface-sized masks ready for reuse.
    mask_pool: Vec<Mask>,
    /// Fully transparent surface-sized pixmaps ready for reuse as layers.
    layer_pool: Vec<Pixmap>,
    /// While a layer is open: the device pixels drawn into it so far. `None`
    /// outside any layer, where nobody needs to know.
    touched: Option<Touched>,
    mask_use: PoolUse,
    layer_use: PoolUse,
    stats: SkiaPainterStats,
    /// Paint the way this painter did before its caches and pools existed.
    /// For the pixel-diff oracle only.
    reference_mode: bool,
    /// The whole-pixel rects of the last [`Self::push_damage_clip`]: inside
    /// each, the damage mask is 255. Read only while the mask in force is
    /// that clip's (`ClipMask::damage_only`).
    damage_rects: Vec<DeviceRect>,
}

impl Drop for TinySkiaPainter {
    fn drop(&mut self) {
        if let Ok(mut a) = self.atlas.try_borrow_mut() {
            a.forget_painter(self.atlas_painter);
        }
    }
}

impl TinySkiaPainter {
    /// Create a new painter with the given dimensions.
    ///
    /// Panics if width or height is 0.
    pub fn new(width: u32, height: u32) -> Self {
        let atlas = thread_atlas();
        let atlas_painter = atlas.borrow_mut().register_painter();
        Self {
            pixmap: Pixmap::new(width.max(1), height.max(1)).expect("invalid pixmap dimensions"),
            clip_mask: None,
            layer_stack: Vec::new(),
            lifted: Vec::new(),
            layer_marks: Vec::new(),
            subpixel_text: true,
            atlas_painter,
            atlas,
            glyph_scratch: Vec::new(),
            glyph_keys: Vec::new(),
            glyph_origins: Vec::new(),
            mask_pool: Vec::new(),
            layer_pool: Vec::new(),
            touched: None,
            mask_use: PoolUse::default(),
            layer_use: PoolUse::default(),
            stats: SkiaPainterStats::default(),
            reference_mode: false,
            damage_rects: Vec::new(),
        }
    }

    /// Turn every cache and pool off and paint exactly as the painter did
    /// before they existed: every glyph rasterised on every draw, every clip
    /// and layer a fresh surface-sized buffer composited whole, every image
    /// premultiplied per draw.
    ///
    /// Exists so a test can paint the same document both ways in one process
    /// and demand identical pixels (`skia_painter_oracle_tests`). Not for
    /// application use; it only makes things slower.
    #[doc(hidden)]
    pub fn set_reference_mode(&mut self, on: bool) {
        self.reference_mode = on;
    }

    /// The counts since the last [`take_stats`](Self::take_stats).
    pub fn stats(&self) -> SkiaPainterStats {
        self.stats
    }

    /// The counts since the last call, zeroing them.
    pub fn take_stats(&mut self) -> SkiaPainterStats {
        std::mem::take(&mut self.stats)
    }

    /// How many bytes of glyph masks the atlas this painter draws from holds
    /// (accounted: shared with the thread's other painters by default).
    pub fn glyph_cache_bytes(&self) -> usize {
        self.atlas.borrow().bytes()
    }

    /// Drop every glyph mask of the atlas this painter draws from.
    pub fn clear_glyph_cache(&mut self) {
        self.atlas.borrow_mut().clear();
    }

    /// Whether this painter may draw subpixel (LCD) text where the thread's
    /// policy asks for it (the default), or, with `false`, draws grey text
    /// whatever the policy (#2286 stage 3): a scratch surface composited
    /// somewhere else (a blurred `text-shadow`).
    pub fn set_subpixel_text(&mut self, on: bool) {
        self.subpixel_text = on;
    }

    /// Draw text from `atlas` instead of the thread's (a test's own, or one
    /// with a smaller budget).
    pub fn set_glyph_atlas(&mut self, atlas: SharedAtlas) {
        self.atlas.borrow_mut().forget_painter(self.atlas_painter);
        self.atlas_painter = atlas.borrow_mut().register_painter();
        self.atlas = atlas;
    }

    /// The atlas this painter draws text from.
    pub fn glyph_atlas(&self) -> &SharedAtlas {
        &self.atlas
    }

    /// Close a frame: release pooled masks and layer pixmaps beyond the
    /// largest number any of the last `POOL_TRIM_WINDOW` frames had open at
    /// once. The shell calls this after each software paint; a painter nobody
    /// calls it on keeps what it pooled (bounded by `POOL_MAX` of each)
    /// until it is resized or dropped.
    pub fn end_frame(&mut self) {
        let keep_masks = self.mask_use.end_frame();
        let keep_layers = self.layer_use.end_frame();
        let trimmed = self.mask_pool.len().saturating_sub(keep_masks)
            + self.layer_pool.len().saturating_sub(keep_layers);
        self.mask_pool.truncate(keep_masks);
        self.layer_pool.truncate(keep_layers);
        self.stats.surface_trims += trimmed as u64;
    }

    /// How many (masks, layer pixmaps) the pool holds right now.
    pub fn pooled_buffers(&self) -> (usize, usize) {
        (self.mask_pool.len(), self.layer_pool.len())
    }

    /// Resize the painting surface, clearing all content.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if width != self.pixmap.width() || height != self.pixmap.height() {
            self.pixmap = Pixmap::new(width, height).expect("invalid pixmap dimensions");
            self.clip_mask = None;
            self.layer_stack.clear();
            self.lifted.clear();
            self.layer_marks.clear();
            self.touched = None;
            self.mask_pool.clear();
            self.layer_pool.clear();
            self.mask_use.live = 0;
            self.layer_use.live = 0;
        }
    }

    /// Get the raw RGBA pixel data (straight alpha, 4 bytes per pixel).
    ///
    /// Note: tiny-skia stores premultiplied alpha internally. This method
    /// returns the raw premultiplied data. For presentation to softbuffer,
    /// the caller may need to convert to the expected format.
    /// The surface's premultiplied RGBA8 pixels, taken: the painter is left
    /// with a 1x1 surface. A filter's raster (#2719) hands them on this way
    /// rather than copying them.
    pub fn take_pixels(mut self) -> Vec<u8> {
        std::mem::replace(&mut self.pixmap, Pixmap::new(1, 1).expect("a 1x1 pixmap")).take()
    }

    pub fn pixels(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// Get mutable access to the raw premultiplied pixel data.
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        self.touch_all();
        self.pixmap.data_mut()
    }

    /// Width of the surface in pixels.
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    /// Height of the surface in pixels.
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Clear a rectangular region to white.
    ///
    /// Used for dirty region caching: only the changed area is cleared
    /// before repainting, preserving unchanged pixels from the previous frame.
    pub fn clear_rect_white(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clear_rect_rgba(x, y, w, h, 255, 255, 255, 255);
    }

    /// Clear a rectangular region to black.
    pub fn clear_rect_black(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clear_rect_rgba(x, y, w, h, 0, 0, 0, 255);
    }

    /// Clear a rectangular region to a specific premultiplied RGBA color.
    ///
    /// Inlined into each caller, whose constant colour turns the loop into a
    /// `memset` (a partial repaint's white clear cost twice as much out of line).
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn clear_rect_rgba(&mut self, x: u32, y: u32, w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) {
        self.touch_all();
        let pw = self.pixmap.width();
        let ph = self.pixmap.height();
        let x1 = (x + w).min(pw);
        let y1 = (y + h).min(ph);
        let x0 = x.min(x1);
        let y0 = y.min(y1);

        let data = self.pixmap.data_mut();
        for row in y0..y1 {
            let row_start = (row * pw + x0) as usize * 4;
            let row_end = (row * pw + x1) as usize * 4;
            let row_data = &mut data[row_start..row_end];
            for pixel in row_data.as_chunks_mut::<4>().0 {
                pixel[0] = r;
                pixel[1] = g;
                pixel[2] = b;
                pixel[3] = a;
            }
        }
    }

    /// Fill the entire surface with an opaque white background.
    pub fn fill_white(&mut self) {
        self.touch_all();
        self.pixmap.fill(tiny_skia::Color::WHITE);
    }

    /// Fill the entire surface with a fully transparent background.
    pub fn fill_transparent(&mut self) {
        self.touch_all();
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
    }

    /// Clear a rectangular region to fully transparent.
    pub fn clear_rect_transparent(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.clear_rect_rgba(x, y, w, h, 0, 0, 0, 0);
    }

    /// Fill the entire surface with an opaque black background.
    ///
    /// Used as the base layer when composite surfaces are present,
    /// matching the GPU compositor's black clear color.
    pub fn fill_black(&mut self) {
        self.touch_all();
        self.pixmap.fill(tiny_skia::Color::BLACK);
    }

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
    fn copy_opaque_image(&mut self, image: &PaintImage<'_>, ts: Transform) -> bool {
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
            let md = m.mask.data();
            for y in dst.y0..dst.y1 {
                let row_bytes = &md[(y * sw) as usize..][..sw as usize];
                let (a, b) = inner_span(inner, y, dst);
                let partial = |c: &u8| *c != 0 && *c != 255;
                if row_bytes[dst.x0 as usize..a as usize].iter().any(partial)
                    || row_bytes[b as usize..dst.x1 as usize].iter().any(partial)
                {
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
        let mask = self.clip_mask.as_ref().map(|m| m.mask.data());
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
                let mrow = &md[(y * sw) as usize..][..sw as usize];
                for x in (dst.x0..a).chain(b.max(dst.x0)..dst.x1) {
                    if mrow[x as usize] == 255 {
                        let c = columns[(x - dst.x0) as usize];
                        out_row[x as usize * 4..][..4].copy_from_slice(&src_row[c..c + 4]);
                    }
                }
            }
        }
        true
    }

    // ── Bookkeeping ────────────────────────────────────────────────────

    fn surface_rect(&self) -> DeviceRect {
        DeviceRect::full(self.pixmap.width(), self.pixmap.height())
    }

    /// Record that `r` may have been written, if a layer is open. Narrowed to
    /// the clip in force, since a masked draw writes nothing outside it.
    #[inline]
    fn touch(&mut self, r: DeviceRect) {
        if let Some(t) = self.touched.as_mut() {
            let r = match &self.clip_mask {
                Some(m) => r.intersect(m.bounds),
                None => r,
            };
            t.add(r);
        }
    }

    fn touch_all(&mut self) {
        let full = self.surface_rect();
        if let Some(t) = self.touched.as_mut() {
            *t = Touched::one(full);
        }
    }

    fn touch_local(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, ts: Transform) {
        if self.touched.is_none() {
            return;
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        let r = DeviceRect::from_local(x0, y0, x1, y1, ts, DEVICE_PAD, w, h);
        self.touch(r);
    }

    /// An all-zero surface-sized mask: from the pool when one is there.
    fn acquire_mask(&mut self) -> Mask {
        self.mask_use.acquired();
        if !self.reference_mode
            && let Some(m) = self.mask_pool.pop()
        {
            return m;
        }
        self.stats.surface_allocs += 1;
        Mask::new(self.pixmap.width(), self.pixmap.height()).expect("failed to create clip mask")
    }

    /// Hand a mask back: zero what it may hold, then pool it.
    fn release_mask(&mut self, mut m: ClipMask) {
        self.mask_use.released();
        if self.reference_mode
            || self.mask_pool.len() >= POOL_MAX
            || m.mask.width() != self.pixmap.width()
            || m.mask.height() != self.pixmap.height()
        {
            return;
        }
        let b = m.bounds;
        if !b.is_empty() {
            let stride = m.mask.width() as usize;
            let data = m.mask.data_mut();
            for y in b.y0 as usize..b.y1 as usize {
                data[y * stride + b.x0 as usize..y * stride + b.x1 as usize].fill(0);
            }
        }
        self.mask_pool.push(m.mask);
    }

    /// Open a partial repaint's damage clip: [`Painter::push_clip`] of the
    /// region's rects, closed by [`Painter::pop_layer`] like any clip, and
    /// pushed with no clip already open (a damage clip pushed inside another
    /// clip is an ordinary clip).
    ///
    /// What it adds is that the frame it clips paints the same bytes as the
    /// full repaint of that frame (#1007). tiny-skia draws an opaque solid or
    /// gradient `SourceOver` fill through two different pipelines depending
    /// on whether a mask is passed: with none it reduces `SourceOver` to
    /// `Source` and lerps each anti-aliased edge pixel toward the colour,
    /// with one it scales the colour by the coverage and blends it over, and
    /// the two round differently — one LSB on about half of a rounded box's
    /// edge pixels over a non-transparent backdrop. A full repaint draws a
    /// box outside every clip unmasked, and the partial repaint used to draw
    /// it through the damage mask, so a rounded card inside the damage kept
    /// corners that no full repaint of the same scene would draw.
    ///
    /// So while the damage clip is the only clip open, a fill or stroke whose
    /// device bounds lie inside one damage rect — where the mask is 255 — is
    /// drawn with no mask (`Self::draw_is_masked`). Any clip pushed
    /// above it, including one [`Painter::push_clip`] skips as covering the
    /// damage (#907), ends that: the full repaint masks those draws by that
    /// clip, and a mask whose bytes are 255 goes through the masked pipeline
    /// either way. An opacity layer does not end it — the full repaint draws
    /// the layer's content unmasked too.
    ///
    /// Not covered: a draw that straddles a damage rect's edge still needs
    /// the mask, so an opaque anti-aliased edge of it inside the damage can
    /// still land one LSB away from the full repaint's.
    pub fn push_damage_clip(&mut self, damage: &super::DamageRegion) {
        let rects = damage.rects();
        let shape = match rects {
            [one] => PaintShape::Rect(*one),
            _ => PaintShape::BezPath(damage.clip_path()),
        };
        let fresh = self.clip_mask.is_none();
        Painter::push_clip(self, Fill::NonZero, Affine::IDENTITY, &shape);
        if !fresh {
            // Inside another clip this is an ordinary clip, and the rects the
            // open damage clip (if any) is tested against stay its own.
            return;
        }
        let (w, h) = (self.pixmap.width(), self.pixmap.height());
        self.damage_rects.clear();
        self.damage_rects.extend(rects.iter().filter_map(|r| {
            // The pixels a rect covers whole: its rects are whole-pixel, so
            // this is the rect itself, clamped to the surface.
            let c = |v: f64, limit: u32| v.clamp(0.0, limit as f64);
            let d = DeviceRect {
                x0: c(r.x0.ceil(), w) as u32,
                y0: c(r.y0.ceil(), h) as u32,
                x1: c(r.x1.floor(), w) as u32,
                y1: c(r.y1.floor(), h) as u32,
            };
            (!d.is_empty()).then_some(d)
        }));
        if let Some(m) = self.clip_mask.as_mut() {
            m.damage_only = true;
        }
    }

    /// Whether a fill or stroke whose local bounds are `x0..x1` x `y0..y1`
    /// under `ts`, padded by `pad` device pixels, is drawn through the clip in
    /// force. Not where that clip is the damage clip alone and the draw lies
    /// inside one of its rects: there it takes the full repaint's unmasked
    /// pipeline (#1007, see [`Self::push_damage_clip`]). `pad` has to cover
    /// every pixel the draw can write, since an unmasked draw is clipped by
    /// nothing but the surface.
    #[allow(clippy::too_many_arguments)]
    fn draw_is_masked(&self, x0: f32, y0: f32, x1: f32, y1: f32, ts: Transform, pad: f32) -> bool {
        let Some(m) = self.clip_mask.as_ref() else {
            return false;
        };
        if m.damage_only {
            let (w, h) = (self.pixmap.width(), self.pixmap.height());
            let r = DeviceRect::from_local(x0, y0, x1, y1, ts, pad, w, h);
            if !r.is_empty() && self.damage_rects.iter().any(|d| device_rect_within(r, *d)) {
                return false;
            }
        }
        true
    }

    /// A copy of `m`: its bounds copied into a pooled mask.
    fn clone_mask(&mut self, m: &ClipMask) -> ClipMask {
        if self.reference_mode {
            self.stats.surface_allocs += 1;
            return ClipMask {
                mask: m.mask.clone(),
                bounds: m.bounds,
                full: m.full,
                damage_only: false,
            };
        }
        let mut mask = self.acquire_mask();
        let b = m.bounds;
        if !b.is_empty() {
            let stride = mask.width() as usize;
            let src = m.mask.data();
            let dst = mask.data_mut();
            for y in b.y0 as usize..b.y1 as usize {
                let row = y * stride;
                dst[row + b.x0 as usize..row + b.x1 as usize]
                    .copy_from_slice(&src[row + b.x0 as usize..row + b.x1 as usize]);
            }
        }
        ClipMask {
            mask,
            bounds: b,
            full: m.full,
            damage_only: false,
        }
    }

    /// A transparent surface-sized pixmap for a layer: from the pool when one
    /// is there.
    fn acquire_layer(&mut self) -> Pixmap {
        self.layer_use.acquired();
        if !self.reference_mode
            && let Some(p) = self.layer_pool.pop()
        {
            return p;
        }
        self.stats.surface_allocs += 1;
        Pixmap::new(self.pixmap.width(), self.pixmap.height())
            .expect("failed to create layer pixmap")
    }

    /// Hand a layer pixmap back: clear what was drawn into it, then pool it.
    fn release_layer(&mut self, mut p: Pixmap, drawn: &Touched) {
        self.layer_use.released();
        if self.reference_mode
            || self.layer_pool.len() >= POOL_MAX
            || p.width() != self.pixmap.width()
            || p.height() != self.pixmap.height()
        {
            return;
        }
        let stride = p.width() as usize * 4;
        let data = p.data_mut();
        for drawn in drawn.rects() {
            for y in drawn.y0 as usize..drawn.y1 as usize {
                data[y * stride + drawn.x0 as usize * 4..y * stride + drawn.x1 as usize * 4]
                    .fill(0);
            }
        }
        self.layer_pool.push(p);
    }
}

/// tiny-skia's blend mode for a compositing-1 one (#2221). Its separable and
/// non-separable modes are Skia's, the formulas compositing-1 gives.
fn skia_mix(mode: super::painter::MixMode) -> tiny_skia::BlendMode {
    use super::painter::MixMode as M;
    match mode {
        M::Multiply => tiny_skia::BlendMode::Multiply,
        M::Screen => tiny_skia::BlendMode::Screen,
        M::Overlay => tiny_skia::BlendMode::Overlay,
        M::Darken => tiny_skia::BlendMode::Darken,
        M::Lighten => tiny_skia::BlendMode::Lighten,
        M::ColorDodge => tiny_skia::BlendMode::ColorDodge,
        M::ColorBurn => tiny_skia::BlendMode::ColorBurn,
        M::HardLight => tiny_skia::BlendMode::HardLight,
        M::SoftLight => tiny_skia::BlendMode::SoftLight,
        M::Difference => tiny_skia::BlendMode::Difference,
        M::Exclusion => tiny_skia::BlendMode::Exclusion,
        M::Hue => tiny_skia::BlendMode::Hue,
        M::Saturation => tiny_skia::BlendMode::Saturation,
        M::Color => tiny_skia::BlendMode::Color,
        M::Luminosity => tiny_skia::BlendMode::Luminosity,
    }
}

impl TinySkiaPainter {
    /// Draw what follows into a fresh (or pooled, already transparent) layer
    /// until the matching pop composites it back at `opacity` with `blend`.
    /// The clip mask in force stays in force: the layer's content is clipped
    /// exactly as it would be drawn directly.
    fn open_layer(&mut self, opacity: f32, blend: tiny_skia::BlendMode) {
        self.stats.layers += 1;
        let layer = self.acquire_layer();
        let parent_pixmap = std::mem::replace(&mut self.pixmap, layer);
        let parent_touched = self.touched.replace(Touched::EMPTY);

        self.layer_stack.push(LayerState::Opacity {
            parent_pixmap,
            parent_touched,
            opacity,
            blend,
        });
    }
}

impl TinySkiaPainter {
    /// `Painter::fill` once the brush is a tiny-skia paint: the shared tail
    /// of `fill` and `fill_repeating` (#468).
    fn fill_with_paint(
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

impl Painter for TinySkiaPainter {
    fn reset(&mut self) {
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
        // Anything still open is dropped, not pooled: no longer live.
        self.clip_mask = None;
        self.layer_stack.clear();
        self.lifted.clear();
        self.layer_marks.clear();
        self.touched = None;
        self.mask_use.live = 0;
        self.layer_use.live = 0;
        self.stats.atlas.evictions += self
            .atlas
            .borrow_mut()
            .begin_painter_frame(self.atlas_painter);
    }

    fn fill(&mut self, fill: Fill, transform: Affine, brush: &Brush, shape: &PaintShape) {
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
    /// frame. Counted in [`SkiaPainterStats::rect_erases`].
    fn erase(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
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

    fn fill_repeating(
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

    fn stroke(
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

    fn draw_glyphs(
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
        let policy = super::text_rasterization::thread_policy();
        let device = policy.run_darkening_px(brush, font_size, transform);
        let embolden = match scale {
            Some(_) => device,
            None => {
                let s = super::text_rasterization::device_scale(transform) as f32;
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

    fn draw_image(&mut self, image: &PaintImage<'_>, transform: Affine) {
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

    fn draw_raster(&mut self, image: &super::painter::RasterImage, x: i32, y: i32, opacity: f32) {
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

    fn draw_alpha_mask(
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
            // On whole pixels: the coverage goes into a pooled surface mask,
            // intersected with the clip in force, and the colour is filled
            // through it — tiny-skia's solid-colour mask fill, with no RGBA
            // intermediate at all.
            let (sw, sh) = (self.pixmap.width() as i64, self.pixmap.height() as i64);
            let (ox, oy, w, h) = (ts.tx as i64, ts.ty as i64, width as i64, height as i64);
            let (x0, y0) = (ox.max(0), oy.max(0));
            let (x1, y1) = ((ox + w).min(sw), (oy + h).min(sh));
            if x0 >= x1 || y0 >= y1 {
                return;
            }
            let mut m = self.acquire_mask();
            {
                let stride = sw as usize;
                let clip = self.clip_mask.as_ref().map(|c| c.mask.data());
                let data = m.data_mut();
                let span = (x1 - x0) as usize;
                for y in y0..y1 {
                    let src_at = ((y - oy) * w + (x0 - ox)) as usize;
                    let src = &mask[src_at..src_at + span];
                    let at = y as usize * stride + x0 as usize;
                    let dst = &mut data[at..at + span];
                    match clip {
                        None => dst.copy_from_slice(src),
                        Some(clip) => {
                            for ((d, &s), &k) in dst.iter_mut().zip(src).zip(&clip[at..at + span]) {
                                *d = ((s as u32 * k as u32 + 127) / 255) as u8;
                            }
                        }
                    }
                }
            }
            let bounds = DeviceRect {
                x0: x0 as u32,
                y0: y0 as u32,
                x1: x1 as u32,
                y1: y1 as u32,
            };
            self.touch(bounds);
            if let Some(rect) =
                tiny_skia::Rect::from_ltrb(x0 as f32, y0 as f32, x1 as f32, y1 as f32)
            {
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

    fn push_clip(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.stats.clip_masks += 1;
        let previous_mask = self.clip_mask.take();

        // Both give-up branches below share one rule, and it is a rule about
        // this painter rather than about these two branches:
        //
        // > **A fast path that skips clipping work must still preserve the clip
        // > it inherited.**
        //
        // That is the painter-level cousin of #547's "giving up is not a licence
        // to narrow", and it is stated as the rule rather than as a count of
        // instances because the count kept being wrong. `.take()` above left
        // `self.clip_mask` at `None`, which is not "no new clip" but "no clip at
        // all", so a give-up did not merely fail to add a clip — it dropped the
        // *enclosing* one for the whole subtree, and content painted straight
        // through an ancestor's `overflow: hidden`. Measured, in review of #540,
        // and worth stating because it is strictly worse than the symptom the
        // bug was reported for: in a real software frame the outermost clip is
        // the dirty-region clip (`RinchApp::build_pixels`), so `previous_mask`
        // is `Some(..)` for every DOM clip in a partial repaint.
        //
        // [`Self::push_layer`]'s near-opaque fast path was the **third**
        // instance of the same rule broken the same way — `previous_mask: None`
        // pushed without taking the mask — and is fixed under #560. It is fixed
        // the other way round from these two, and the difference is worth
        // knowing before adding a fourth fast path: a give-up *here* has already
        // taken the mask, so the cheap repair is to put it back, while a
        // near-opaque layer never took it, so the cheap repair is to save
        // nothing at all ([`LayerState::Noop`]). Both satisfy the rule; only one
        // of them is free at each site.
        let Some(path) = shape_to_path(shape) else {
            // Hardening, not a fix for anything reachable — say so rather than
            // let it read as a closed defect. No `push_clip` call site in the
            // workspace can produce a shape `shape_to_path` refuses: every one
            // passes a `Rect` or a `RoundedRect` — except `build_pixels`' damage
            // clip, a `BezPath` of non-empty whole-pixel rects inside the
            // surface (`DamageRegion::clip_path`) — `clip_shape` builds its rect
            // from non-negative layout dimensions so it is never inverted, and
            // `select.rs` clamps its own with `.max(text_x)`. Reaching here needs
            // a geometrically inverted or non-finite rect. Degenerate rects,
            // zero-radius circles and single-segment paths all *build* fine and
            // land in the branch below instead — checked, not assumed.
            //
            // Keeping the enclosing mask is the answer that is right whatever
            // the unbuildable shape meant. Blanking would be a guess about a
            // shape we could not read, and this is the file where a guess about
            // an unmappable region is already called out as the one way to get
            // clipping wrong (see the intersect note below).
            self.clip_mask = previous_mask.as_ref().map(|m| self.clone_mask(m));
            self.layer_stack.push(LayerState::Clip { previous_mask });
            return;
        };

        let bounds = path.bounds();
        if bounds.width() < 0.001 || bounds.height() < 0.001 {
            // Card K51: a degenerate clip path is not the same thing as no clip
            // at all, and treating them alike is what let a `height: 0`
            // `overflow: hidden` box (card J1's collapsed group) go on painting
            // its rows at full size, in their old position, forever. A path
            // whose bounds round to nothing is the *strictest* clip there is,
            // not the absence of one: nothing behind it should show, and an
            // all-zero mask is exactly that.
            //
            // This is also the branch that used to leak the enclosing clip, per
            // the rule above; the all-zero mask is stricter than `previous_mask`
            // by construction, so it settles both halves at once.
            let mask = self.acquire_mask();
            self.clip_mask = Some(ClipMask {
                mask,
                bounds: DeviceRect::EMPTY,
                full: DeviceRect::EMPTY,
                damage_only: false,
            });
            self.layer_stack.push(LayerState::Clip { previous_mask });
            return;
        }

        let w = self.pixmap.width();
        let h = self.pixmap.height();
        let ts = affine_to_transform(transform);
        let fill_rule = to_fill_rule(fill);

        // Where this shape's own coverage is exactly 255 (#907); `EMPTY` in
        // reference mode, which therefore never takes either shortcut below.
        let own_full = if self.reference_mode {
            DeviceRect::EMPTY
        } else {
            full_coverage_rect(shape, ts, w, h)
        };

        // A clip that covers everything the enclosing clip lets through
        // changes nothing (#907). Where the enclosing mask can be non-zero
        // (`prev.bounds`), this shape's coverage is exactly 255, and
        // `(255 * p + 127) / 255 == p` for every byte `p`: the intersection
        // *is* the enclosing mask, byte for byte. So nothing is filled,
        // multiplied, copied or pooled, and the pop restores nothing —
        // [`LayerState::Noop`], with the inherited mask put back where
        // `.take()` found it (the rule at the top of this function).
        //
        // This is the partial repaint's common case: the damage clip that
        // `RinchApp::build_pixels` pushes first is a caret or a row, and every
        // scroller or `overflow: hidden` box it sits inside used to fill and
        // intersect its whole box to clip a region it contains — a 320 px
        // caret blink filled 607 320 mask pixels in an editor.
        if let Some(prev) = &previous_mask
            && !own_full.is_empty()
            && device_rect_within(prev.bounds, own_full)
        {
            #[cfg(debug_assertions)]
            {
                let mut scratch = Mask::new(w, h).expect("scratch mask");
                scratch.fill_path(&path, fill_rule, true, ts);
                debug_assert_full(&scratch, prev.bounds, "a skipped clip's own shape");
            }
            let mut prev = previous_mask;
            // A clip the full repaint opens here is a real mask there, so a
            // draw under it must stay masked here too (#1007).
            let shadowed = prev
                .as_mut()
                .is_some_and(|m| std::mem::replace(&mut m.damage_only, false));
            self.clip_mask = prev;
            self.layer_stack.push(if shadowed {
                LayerState::DamageShadowed
            } else {
                LayerState::Noop
            });
            return;
        }

        let mut mask = self.acquire_mask();
        mask.fill_path(&path, fill_rule, true, ts);

        // Where the new mask can be non-zero: the path's device-space bounds.
        //
        // `acquire_mask` hands back a mask of zeroes and `fill_path` writes only
        // inside the path, so every byte outside those bounds is still zero,
        // and zero times whatever the parent mask holds is zero. Multiplying
        // those bytes is arithmetic whose answer is already in the buffer.
        // Running the loop over the whole mask regardless is what made a clip
        // cost the surface rather than the box: at 1080×2460 that is 2.66
        // million multiply-and-divides per nested clip, and the library screen
        // pushes seventeen clips a frame — every `overflow: hidden` box, every
        // scroller, every rounded thumbnail — for about 35ms of a 90ms frame on
        // the moto g stylus 5G. See card K24.
        //
        // The bounds are padded because `fill_path` is called with
        // anti-aliasing on and its coverage can spill into the pixel outside
        // the geometric edge.
        //
        // If the bounds cannot be mapped into device space the whole surface
        // is used. Narrowing on a guess would be the one way to get this
        // wrong — outside the region it walks, the parent mask is never
        // applied, and content paints straight through the enclosing clip. The
        // same bounds decide what `release_mask` zeroes before pooling the
        // mask, so a narrow guess there would also leave coverage behind for
        // the next clip to inherit.
        let path_rect = if self.reference_mode {
            DeviceRect::full(w, h)
        } else {
            DeviceRect::from_local(
                bounds.left(),
                bounds.top(),
                bounds.right(),
                bounds.bottom(),
                ts,
                DEVICE_PAD,
                w,
                h,
            )
        };
        let mut new_bounds = path_rect;
        let mut new_full = own_full;
        let mut worked = path_rect.area();
        if let Some(ref prev) = previous_mask
            && !prev.full.is_empty()
            && device_rect_within(path_rect, prev.full)
        {
            // The converse of the skip above (#907): everywhere this fill can
            // be non-zero the enclosing mask is 255, so the product is the
            // fill itself and the multiply is skipped. A damage rect around a
            // whole scroller is this shape.
            #[cfg(debug_assertions)]
            debug_assert_full(
                &prev.mask,
                path_rect,
                "a skipped intersection's enclosing mask",
            );
            // `own_full` lies inside `path_rect`, so inside `prev.full`:
            // it needs no narrowing.
        } else if let Some(ref prev) = previous_mask {
            // In reference mode, the whole-surface walk the painter used to
            // make before card K24 narrowed it; otherwise the path's bounds.
            let walk = path_rect;
            let stride = w as usize;
            let mask_data = mask.data_mut();
            let prev_data = prev.mask.data();
            for y in walk.y0 as usize..walk.y1 as usize {
                let row = y * stride;
                let m = &mut mask_data[row + walk.x0 as usize..row + walk.x1 as usize];
                let p = &prev_data[row + walk.x0 as usize..row + walk.x1 as usize];
                for (m, p) in m.iter_mut().zip(p.iter()) {
                    *m = ((*m as u16 * *p as u16 + 127) / 255) as u8;
                }
            }
            worked += walk.area();
            // Outside the parent's bounds the parent is zero, so the product is.
            new_bounds = new_bounds.intersect(prev.bounds);
            // 255 only where both are.
            new_full = new_full.intersect(prev.full);
        }
        self.stats.clip_mask_px += worked;

        self.clip_mask = Some(ClipMask {
            mask,
            bounds: new_bounds,
            full: new_full,
            damage_only: false,
        });
        self.layer_stack.push(LayerState::Clip { previous_mask });
    }

    fn push_layer(
        &mut self,
        blend: BlendMode,
        opacity: f32,
        _transform: Affine,
        _bounds: &PaintShape,
    ) {
        self.layer_marks.push(self.layer_stack.len());
        // A `Plus` layer at opacity 1 still adds rather than covers, so it
        // never takes the fast path below.
        if !matches!(
            blend,
            BlendMode::Plus
                | BlendMode::DestinationIn
                | BlendMode::DestinationOut
                | BlendMode::Mix(_)
        ) && (opacity - 1.0).abs() < f32::EPSILON
        {
            // Near-opaque: compositing a layer back at this alpha changes no
            // pixel, so no layer is allocated. The push still has to happen —
            // `pop_layer` is called unconditionally by the caller — and what it
            // pushes has to say *truthfully* that nothing was changed.
            //
            // > **A fast path that skips clipping work must still preserve the
            // > clip it inherited.** Pushing `previous_mask: None` is a claim
            // > that nothing was clipping — not a way of saying "I did not need
            // > to change anything". The two are indistinguishable at the push
            // > and catastrophic at the pop.
            //
            // `Clip { previous_mask: None }` stood here and was the second
            // claim while meaning the first: this branch never `.take()`s the
            // mask, so the clip it inherited is still in force for everything
            // drawn inside the layer, and then `pop_layer` installs the `None`
            // over it. Everything painted after the pop, until something else
            // pushes or pops a clip, is unclipped — and in a partial repaint
            // that includes the dirty-region clip, which `RinchApp::build_pixels`
            // pushes around the whole of `paint_document`.
            //
            // Measured from CSS, not inferred: `opacity: 0.99999994` (the one
            // f32 below `1.0` inside `f32::EPSILON` of it) on the first of two
            // stacking-context children of a `50x50` `overflow: hidden` box lets
            // the *second* one paint at full size outside it, while `opacity: 1`
            // and `opacity: 0.5` both clip.
            //
            // **`opacity` is the exotic way in and not the one to fix this for.**
            // `paint_node`'s `filter: grayscale(...)` arm opens a
            // `BlendMode::Saturation` layer at the filter's own amount, so
            // `filter: grayscale(1)` arrives here at exactly `1.0`. That needs
            // no unusual float and no stacking context: two plain in-flow
            // siblings of one `overflow: hidden` box, the first greyed, and the
            // second painted a hundred pixels outside it. Both are in
            // `opacity_layer_clip_tests`.
            //
            // Saving nothing is both cheaper and the more honest statement —
            // see [`LayerState::Noop`].
            self.layer_stack.push(LayerState::Noop);
            return;
        }

        let blend = match blend {
            BlendMode::Plus => tiny_skia::BlendMode::Plus,
            BlendMode::DestinationIn => tiny_skia::BlendMode::DestinationIn,
            BlendMode::DestinationOut => tiny_skia::BlendMode::DestinationOut,
            BlendMode::Normal | BlendMode::Saturation => tiny_skia::BlendMode::SourceOver,
            BlendMode::Mix(mode) => skia_mix(mode),
        };
        self.open_layer(opacity, blend);
    }

    fn push_isolated_layer(&mut self, opacity: f32, _transform: Affine, _bounds: &PaintShape) {
        self.layer_marks.push(self.layer_stack.len());
        // No near-opaque fast path: what is drawn inside may add (`Plus`)
        // rather than cover, which only an empty layer of its own makes right.
        self.open_layer(opacity, tiny_skia::BlendMode::SourceOver);
    }

    fn lifts_clips(&self) -> bool {
        true
    }

    fn lift_clips(&mut self, n: usize) -> bool {
        let len = self.layer_stack.len();
        let Some(start) = len.checked_sub(n) else {
            return false;
        };
        // The lowest lifted clip that holds the mask below it. Below that,
        // within the range, only skipped clips (which changed no byte) and
        // opacity layers (which change no mask) can sit.
        let slot = (start..len).find(|&i| matches!(self.layer_stack[i], LayerState::Clip { .. }));
        let shadow_below = (start..slot.unwrap_or(len))
            .any(|i| matches!(self.layer_stack[i], LayerState::DamageShadowed));
        let saved = match slot {
            Some(i) => {
                let LayerState::Clip { previous_mask } = &mut self.layer_stack[i] else {
                    unreachable!("`slot` names a clip");
                };
                let below = previous_mask.take();
                std::mem::replace(&mut self.clip_mask, below)
            }
            None => None,
        };
        // A skipped clip directly over the damage clip took `damage_only`
        // off it; with that clip lifted, the damage clip is alone again.
        let shadow_lifted = shadow_below
            && self
                .clip_mask
                .as_mut()
                .is_some_and(|m| !std::mem::replace(&mut m.damage_only, true));
        self.lifted.push(LiftedMask {
            saved,
            slot,
            shadow_lifted,
        });
        true
    }

    fn restore_lifted_clips(&mut self) {
        let Some(lift) = self.lifted.pop() else {
            return;
        };
        if lift.shadow_lifted
            && let Some(m) = self.clip_mask.as_mut()
        {
            m.damage_only = false;
        }
        if let Some(i) = lift.slot {
            let below = std::mem::replace(&mut self.clip_mask, lift.saved);
            match self.layer_stack.get_mut(i) {
                Some(LayerState::Clip { previous_mask }) => *previous_mask = below,
                _ => debug_assert!(false, "a lifted clip was popped while it was lifted"),
            }
        }
    }

    fn pop_layer(&mut self) {
        let Some(state) = self.layer_stack.pop() else {
            return;
        };
        if self.layer_marks.last() == Some(&self.layer_stack.len()) {
            self.layer_marks.pop();
        }

        match state {
            // Nothing was saved because nothing was changed (`push_layer`'s
            // near-opaque branch). Writing anything to `clip_mask` here — a
            // `None` above all — would be inventing state this push never took.
            LayerState::Noop => {}
            LayerState::DamageShadowed => {
                if let Some(m) = self.clip_mask.as_mut() {
                    m.damage_only = true;
                }
            }
            LayerState::Clip { previous_mask } => {
                if let Some(m) = std::mem::replace(&mut self.clip_mask, previous_mask) {
                    self.release_mask(m);
                }
            }
            LayerState::Opacity {
                mut parent_pixmap,
                parent_touched,
                opacity,
                blend,
            } => {
                // Composite the layer back onto the parent — only the parts
                // of it anything was drawn into ([`Touched`]). Everywhere else
                // the layer is transparent, and `SourceOver` of transparent is
                // the identity.
                let drawn = if self.reference_mode {
                    Touched::one(self.surface_rect())
                } else if blend == tiny_skia::BlendMode::DestinationIn {
                    // `destination-in` of a transparent pixel clears what is
                    // under it, so the layer acts wherever the parent holds
                    // anything, drawn into or not: a mask that draws nothing
                    // hides the content, as on Vello and in CSS (#1798).
                    let mine = self.touched.map_or(DeviceRect::EMPTY, |t| t.bounds());
                    Touched::one(match parent_touched {
                        Some(p) => mine.union(p.bounds()),
                        None => self.surface_rect(),
                    })
                } else {
                    self.touched.unwrap_or(Touched::EMPTY)
                };
                let paint = PixmapPaint {
                    opacity,
                    blend_mode: blend,
                    quality: tiny_skia::FilterQuality::Nearest,
                };
                if drawn.rects() == [self.surface_rect()] {
                    parent_pixmap.draw_pixmap(
                        0,
                        0,
                        self.pixmap.as_ref(),
                        &paint,
                        Transform::identity(),
                        None,
                    );
                } else {
                    for drawn in drawn.rects() {
                        if let Some(rect) = tiny_skia::IntRect::from_xywh(
                            drawn.x0 as i32,
                            drawn.y0 as i32,
                            drawn.x1 - drawn.x0,
                            drawn.y1 - drawn.y0,
                        ) && let Some(part) = self.pixmap.clone_rect(rect)
                        {
                            parent_pixmap.draw_pixmap(
                                drawn.x0 as i32,
                                drawn.y0 as i32,
                                part.as_ref(),
                                &paint,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                }
                self.stats.layer_px += drawn.area();

                let layer = std::mem::replace(&mut self.pixmap, parent_pixmap);
                self.release_layer(layer, &drawn);
                self.touched = parent_touched;
                // What the layer drew is now drawn into the parent.
                if let Some(t) = self.touched.as_mut() {
                    for r in drawn.rects() {
                        t.add(*r);
                    }
                }
            }
        }
    }

    fn append(&mut self, other: &Self) {
        self.touch_all();
        let src = other.pixmap.as_ref();
        let paint = PixmapPaint::default();
        self.pixmap
            .draw_pixmap(0, 0, src, &paint, Transform::identity(), None);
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
fn reference_premultiply(data: &[u8]) -> Vec<u8> {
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

// ── Glyph blitting helpers ────────────────────────────────────────────────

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
fn glyph_placement(transform: Transform, gx: f32, gy: f32, width: u32, height: u32) -> Transform {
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
/// [`TinySkiaPainter::copy_opaque_image`] can copy. Chrome rounds a replaced
/// element's layout position to device pixels the same way; it does not snap
/// a CSS transform's own translation (`translate(0.5px, 0.5px)` blends the
/// edge pixels there), which this painter, sampling nearest, rounds too.
///
/// A rect that would round to nothing on an axis, and a rotated or skewed
/// `ts`, keep `ts` as it is.
fn snap_image_placement(ts: Transform, width: u32, height: u32) -> Transform {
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

/// The pattern transform of a nearest-sampled repeating tile, with its phase
/// moved onto the device grid (#2254): under an axis-aligned fill transform,
/// the tile grid's device origin is rounded to a whole pixel, half up, so no
/// pixel centre falls on a texel boundary — the case where `draw_pixmap`'s
/// nearest sample takes the texel after it. `pattern_ts` maps the tile into
/// the shape's space and `transform` the shape onto the device.
fn snap_pattern_phase(transform: Transform, pattern_ts: Transform) -> Transform {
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
fn blit_glyph(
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
fn blit_subpixel_mask_into(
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
                let a = super::glyph_atlas::grey_of(cov) as f32 / 255.0 * alpha * k;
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
fn blit_alpha_mask_into(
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
    pixmap.draw_pixmap(0, 0, src, &PixmapPaint::default(), ts, clip);
}

/// Blit an already premultiplied RGBA glyph (a scaled colour bitmap strike,
/// #804) onto `pixmap`, at the text colour's alpha `alpha`: a colour glyph
/// ignores the colour's channels but not its alpha, so `color: transparent`
/// hides it and `rgba(…, .5)` halves it, as Chrome and Vello draw it.
#[allow(clippy::too_many_arguments)]
fn blit_premultiplied_into(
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
    pixmap.draw_pixmap(0, 0, src, &paint, ts, clip);
}

/// Blit a color (RGBA) glyph onto `pixmap`, converting it to premultiplied
/// alpha in `scratch` first.
#[allow(clippy::too_many_arguments)]
fn blit_color_glyph_into(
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
    pixmap.draw_pixmap(0, 0, src, &PixmapPaint::default(), ts, clip);
}

#[cfg(test)]
impl TinySkiaPainter {
    /// Blit an alpha mask glyph onto the pixmap with the given color.
    #[allow(clippy::too_many_arguments)]
    fn blit_alpha_mask(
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
    fn blit_color_glyph(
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

// ── Premultiply rounding (#461, #473) ─────────────────────────────────────

/// Both glyph blitters premultiply a straight-alpha colour channel by the
/// pixel's alpha, and both used to do it with a bare `as u8`, which truncates.
/// That is a one-sided error — it can only ever move a channel down — so every
/// antialiased glyph edge pixel came out up to one level short.
///
/// **Which means one level DARKER, not thinner.** Only the colour channels
/// moved; `alpha` is written straight through by both blitters and was never
/// touched. A premultiplied pixel whose channels drop while its alpha holds is
/// not closer to transparent, it is closer to black:
/// `out = src_premul + dst * (255 - a) / 255`, so a lower `src_premul` darkens
/// the result over any background. Measured on opaque backgrounds, same
/// document, only the premultiply swapped: `#111` on white 230.4746 → 230.4434,
/// `#eee` on black 24.5254 → 24.4937 — darker both times. Dark text on a light
/// page therefore looked *heavier*, not thinner; "thinner" holds only for
/// light-on-dark.
///
/// **And it is not observable.** The shift is at most one level of 255 on
/// antialiased channels alone — about 0.2% of full scale, on a few percent of
/// the frame. What the fix buys is the removal of a provable one-sided bias and
/// the first pixel oracle glyph paint has ever had, not a visible difference.
///
/// `glyph_premultiply_tests.rs` is that end-to-end oracle, over a real glyph
/// edge; this module is the font-free half, and it is what covers the
/// **colour**-glyph site, which needs a COLR face no CI host is guaranteed to
/// have. (COLR is the whole of it: a colour bitmap strike — CBDT/CBLC, sbix —
/// is premultiplied before it is scaled (#804, `scale_strike`) and drawn
/// without this blitter; `strike_scale_tests` and
/// `tests/text_and_fonts/color_bitmap_glyph_804_tests.rs` cover it.)
///
/// The two blitters are tested through their own private methods rather than
/// through `draw_glyphs`, for the same reason: a synthetic mask is the only way
/// to choose the alphas, and choosing them is the whole point. A real edge's
/// alphas are whatever the font and the hinter produced, and about half of them
/// sit where truncation and rounding agree — the fixed-point trap.
///
/// # Which fixture kills which mutant
///
/// Measured, one run each, against the five fixtures here plus the one in
/// `glyph_premultiply_tests.rs`, and re-run in full after the oracle's face was
/// pinned (which changes the margins, not the verdicts):
///
/// | mutation | killed by |
/// |---|---|
/// | the helper truncates (#461's bug) | all six |
/// | the helper uses `+128` | all six — but the oracle only by 9 of 6 822 samples; the exhaustive fixture here is what guarantees it |
/// | the helper `ceil`s | all six |
/// | the helper uses `+126` | all six |
/// | the helper uses `(ca + 127) >> 8` (the classic fast premultiply) | all six |
/// | the **mask site** alone re-truncates, helper intact | `the_mask_glyph_premultiply_rounds`, `a_translucent_brush_rounds_too`, and the pixel oracle |
/// | the mask site writes `alpha = premultiply_channel(a, a)` | the same two, and the pixel oracle's `invalid` arm |
/// | the **colour site** alone re-truncates, helper intact | `the_colour_glyph_premultiply_rounds` **only** |
/// | the colour site's `sa == 255` branch halves every channel | `the_colour_glyph_premultiply_rounds` **only**, and only since `every_alpha` reached 255 |
///
/// The last two rows are the reason this module exists: no document fixture
/// paints a COLR glyph, so either of those regressing is invisible to every
/// other test in the workspace, the pixel oracle included. The last row is also
/// the third fixed point this work turned up — see `every_alpha`.
///
/// One mutation is **equivalent** and cannot be killed by anything, so a future
/// run should not chase it: `premultiply_channel` is symmetric in its two
/// arguments, so swapping them changes no value.
#[cfg(test)]
mod premultiply_tests {
    use super::*;
    use tiny_skia::PremultipliedColorU8;

    /// The straight-alpha brush these fixtures use. None of the three channels
    /// is `0` or `255`: at either of those `c * a / 255` is an integer for
    /// every `a`, truncation and rounding agree, and the fixture would sit on
    /// the fixed point and pass against the bug.
    ///
    /// All three are also **coprime to 255**, which is a second fixed point and
    /// a less obvious one. `c * a mod 255` only ever takes multiples of
    /// `gcd(c, 255)`, so a channel like `200` (`gcd = 5`) reaches just 51 of the
    /// 255 possible fractions and can never produce one of `127/255` — the
    /// single fraction at which round-half-up and round-to-nearest disagree.
    /// A fixture built on `200, 150, 100` is blind to that mutant by
    /// construction; measured, and the reason these are `199, 151, 101`.
    const CR: u8 = 199;
    const CG: u8 = 151;
    const CB: u8 = 101;

    /// What the sites did before #461: `(c as f32 * (a as f32 / 255.0)) as u8`.
    fn truncating_premultiply(c: u8, alpha: u8) -> u8 {
        let af = alpha as f32 / 255.0;
        (c as f32 * af) as u8
    }

    /// Round-to-nearest, arrived at a **different way** from the implementation
    /// — `f64` and `.round()` rather than integer `+127` — so that the blitter
    /// fixtures below compare against an independent value.
    ///
    /// Asserting them against `premultiply_channel` instead makes them pin only
    /// *"the site calls the helper"*: measured, a `ceil` mutation of the helper
    /// left both of them green, because both sides of the comparison moved
    /// together. The helper's own correctness is pinned exhaustively by
    /// `rounding_never_breaks_the_premultiplied_invariant`; these pin the sites.
    fn rounded_premultiply(c: u8, alpha: u8) -> u8 {
        (c as f64 * alpha as f64 / 255.0).round() as u8
    }

    /// Step 2 of #461: *prove* rather than argue that tiny-skia still accepts
    /// the rounded values. The domain is 256x256, so it is checked entire
    /// rather than sampled.
    ///
    /// `PremultipliedColorU8::from_rgba` is tiny-skia's own validation — it
    /// answers `None` for any channel above its alpha — so this asserts against
    /// the library's rule, not against a restatement of it.
    #[test]
    fn rounding_never_breaks_the_premultiplied_invariant() {
        let mut discriminating = 0usize;
        for alpha in 0..=255u8 {
            for c in 0..=255u8 {
                let v = premultiply_channel(c, alpha);

                assert!(
                    v <= alpha,
                    "premultiplied channel {v} exceeds its alpha {alpha} (c = {c})"
                );
                assert!(
                    PremultipliedColorU8::from_rgba(v, v, v, alpha).is_some(),
                    "tiny-skia rejects the premultiplied pixel ({v}, {alpha}) for c = {c}"
                );

                // Rounded to nearest: at most half a level from the exact value.
                let exact = c as f64 * alpha as f64 / 255.0;
                assert!(
                    (v as f64 - exact).abs() <= 0.5,
                    "premultiply_channel({c}, {alpha}) = {v}, exact = {exact}"
                );

                if v != truncating_premultiply(c, alpha) {
                    discriminating += 1;
                }
            }
        }

        // Positive control. Without it a `premultiply_channel` that truncated
        // would still satisfy every assertion above except the 0.5 bound, and a
        // future rewrite of that bound into something looser would go green on
        // an empty claim. 31 770 of the 65 536 cases separate the two rules.
        assert!(
            discriminating > 30_000,
            "only {discriminating} of 65536 (c, alpha) pairs separate rounding from \
             truncation — the fixture is no longer discriminating"
        );
    }

    /// Where the helper stands against the two rounding spellings this file
    /// already had, measured rather than assumed — the first draft of this test
    /// asserted it agreed with both and was wrong about one of them.
    ///
    /// `draw_image`'s `(x as f32 * af + 0.5) as u8`: identical, all 65 536
    /// pairs. So that site could be folded onto the helper with no pixel
    /// changing, which this PR deliberately does not do — it is correct today,
    /// and changing correct code is how a text-rendering PR grows a second,
    /// unreviewed surface.
    ///
    /// `blit_rgba`'s `(x * a + 128) / 255`: **not** identical — and the reason
    /// is not the one it looks like. It is tempting to call `+128`
    /// "round-half-up", but this domain contains **no ties at all** (a tie needs
    /// `2 * c * alpha` to be an odd multiple of 255), so round-half-up and
    /// round-to-nearest are the same function here and `+128` would have to
    /// equal `+127`. What `+128` really does is move the rounding *threshold*
    /// down by `1/510`: it rounds up at a fraction of `127/255 = 0.498`, one
    /// level too eagerly, at the 128 pairs where `c * alpha ≡ 127 (mod 255)`.
    /// Error `0.502`, in the opposite direction to #461's truncation. A
    /// sub-level imprecision on an image path with no coverage, not the glyph
    /// bug, so it is recorded here rather than changed.
    ///
    /// Either way this pins #473's framing: the glyph sites were the only
    /// premultiplies in the file that had dropped the rounding term altogether.
    #[test]
    fn the_helper_agrees_with_the_float_spelling_and_not_with_plus_128() {
        let mut plus_128_differs = 0usize;
        for alpha in 0..=255u8 {
            for c in 0..=255u8 {
                let helper = premultiply_channel(c, alpha);

                let draw_image_spelling = {
                    let af = alpha as f32 / 255.0;
                    (c as f32 * af + 0.5) as u8
                };
                assert_eq!(
                    helper, draw_image_spelling,
                    "integer and float rounding disagree at (c = {c}, alpha = {alpha})"
                );

                let blit_rgba_spelling = ((c as u16 * alpha as u16 + 128) / 255) as u8;
                if helper != blit_rgba_spelling {
                    plus_128_differs += 1;
                    assert_eq!(
                        c as u16 * alpha as u16 % 255,
                        127,
                        "+128 differs somewhere other than a 127/255 fraction, at \
                         (c = {c}, alpha = {alpha})"
                    );
                    assert_eq!(
                        blit_rgba_spelling,
                        helper + 1,
                        "+128 differs by something other than rounding up, at \
                         (c = {c}, alpha = {alpha})"
                    );
                }
            }
        }
        assert_eq!(
            plus_128_differs, 128,
            "the +128 spelling's disagreement with round-to-nearest changed"
        );
    }

    /// Every alpha a mask can carry, in one row, so no alpha the rounding could
    /// be wrong at is left out — and so the fixture cannot sit on a fixed point
    /// by accident.
    ///
    /// **`255` is in the range even though rounding cannot be wrong there**, and
    /// that is the point: `blit_color_glyph` has a separate `sa == 255` branch
    /// that copies the channels straight through and never reaches the helper,
    /// so `255` covers a *branch* rather than an arithmetic case. It was
    /// `1..=254` in the first round, and a mutant that halved every channel
    /// inside that branch survived all six fixtures (#794 review, mutant J).
    /// The pixel oracle cannot cover it either — it skips fully opaque pixels by
    /// construction, since they separate no rounding rule.
    fn every_alpha() -> Vec<u8> {
        (1..=255u8).collect()
    }

    fn painted_row(painter: &TinySkiaPainter, len: usize) -> Vec<[u8; 4]> {
        let d = painter.pixels();
        (0..len)
            .map(|x| [d[x * 4], d[x * 4 + 1], d[x * 4 + 2], d[x * 4 + 3]])
            .collect()
    }

    /// Site 1: the mask path — an ordinary (non-colour) glyph combined with the
    /// brush colour. Every glyph of Latin text on the software backend takes it.
    #[test]
    fn the_mask_glyph_premultiply_rounds() {
        let mask = every_alpha();
        let mut painter = TinySkiaPainter::new(mask.len() as u32, 1);
        painter.blit_alpha_mask(
            &mask,
            mask.len() as u32,
            1,
            0.0,
            0.0,
            CR,
            CG,
            CB,
            255,
            Transform::identity(),
            None,
        );

        let row = painted_row(&painter, mask.len());
        let mut moved = 0usize;
        for (i, &alpha) in mask.iter().enumerate() {
            let px = row[i];
            assert_eq!(px[3], alpha, "alpha changed at column {i}");
            for (ch, &c) in [CR, CG, CB].iter().enumerate() {
                assert_eq!(
                    px[ch],
                    rounded_premultiply(c, alpha),
                    "channel {ch} at alpha {alpha}: truncation gives {}, rounding gives {}",
                    truncating_premultiply(c, alpha),
                    rounded_premultiply(c, alpha)
                );
                if rounded_premultiply(c, alpha) != truncating_premultiply(c, alpha) {
                    moved += 1;
                }
            }
        }

        // Positive control: this fixture would pass unchanged against the
        // truncating code if no alpha it sampled separated the two rules.
        // 381 of the 765 channel samples do (alpha 255 is not one of them: it
        // agrees, which is the point of including it — see `every_alpha`).
        assert!(
            moved > 300,
            "only {moved} of {} channel samples separate rounding from truncation",
            mask.len() * 3
        );
    }

    /// Site 2: the **COLR** path, which carries its own straight-alpha RGBA and
    /// ignores the brush. Not the bitmap-strike path (CBDT/CBLC, sbix, #804),
    /// which is premultiplied before scaling and drawn without this blitter.
    ///
    /// It is reachable from a document fixture on a host that happens to have a
    /// COLR face installed, and unreachable on one that does not — which is the
    /// same thing as saying no fixture may depend on it. Hence driving the
    /// blitter directly.
    ///
    /// This is the **only** thing in the workspace that kills a regression of
    /// either branch of this method, the `sa == 255` fast path included; see
    /// `every_alpha`.
    #[test]
    fn the_colour_glyph_premultiply_rounds() {
        let alphas = every_alpha();
        let mut rgba = Vec::with_capacity(alphas.len() * 4);
        for &a in &alphas {
            rgba.extend_from_slice(&[CR, CG, CB, a]);
        }

        let mut painter = TinySkiaPainter::new(alphas.len() as u32, 1);
        painter.blit_color_glyph(
            &rgba,
            alphas.len() as u32,
            1,
            0.0,
            0.0,
            Transform::identity(),
            None,
        );

        let row = painted_row(&painter, alphas.len());
        let mut moved = 0usize;
        for (i, &alpha) in alphas.iter().enumerate() {
            let px = row[i];
            assert_eq!(px[3], alpha, "alpha changed at column {i}");
            for (ch, &c) in [CR, CG, CB].iter().enumerate() {
                assert_eq!(
                    px[ch],
                    rounded_premultiply(c, alpha),
                    "channel {ch} at alpha {alpha}: truncation gives {}, rounding gives {}",
                    truncating_premultiply(c, alpha),
                    rounded_premultiply(c, alpha)
                );
                if rounded_premultiply(c, alpha) != truncating_premultiply(c, alpha) {
                    moved += 1;
                }
            }
        }
        // Positive control, as above: 381 of the 765 channel samples separate
        // the two rules on this path too.
        assert!(
            moved > 300,
            "only {moved} of {} channel samples separate rounding from truncation",
            alphas.len() * 3
        );
    }

    /// The brush's own alpha is folded into the mask before the premultiply, so
    /// a translucent brush is a second, independent way to reach a partial
    /// alpha — and the one that is not the fixed point `ca == 255` the two
    /// fixtures above sit on.
    ///
    /// **The `(coverage * CA + 127) / 255` below is a deliberate second copy of
    /// the combine in `blit_alpha_mask`, not a self-reference.** This fixture
    /// owns it; the src line it mirrors is a different line of code, so a
    /// mutation there fails the `px[3]` assertion. (Only the *channel*
    /// assertions go through `rounded_premultiply`, which is derived
    /// independently for the reason on that function.)
    ///
    /// **What it deliberately does not assert:** the combine rounds, and then
    /// the channel is rounded against that already-rounded alpha, so relative
    /// to the exact `c * coverage * ca / 255²` a channel can be about a level
    /// out. That double rounding is pre-existing and untouched by #461 — this
    /// fixture asserts against the rounded `a`, which is what the premultiply is
    /// actually given.
    #[test]
    fn a_translucent_brush_rounds_too() {
        let mask = every_alpha();
        const CA: u8 = 137;
        let mut painter = TinySkiaPainter::new(mask.len() as u32, 1);
        painter.blit_alpha_mask(
            &mask,
            mask.len() as u32,
            1,
            0.0,
            0.0,
            CR,
            CG,
            CB,
            CA,
            Transform::identity(),
            None,
        );

        let row = painted_row(&painter, mask.len());
        for (i, &coverage) in mask.iter().enumerate() {
            let alpha = ((coverage as u16 * CA as u16 + 127) / 255) as u8;
            if alpha == 0 {
                continue;
            }
            let px = row[i];
            assert_eq!(px[3], alpha, "combined alpha at column {i}");
            for (ch, &c) in [CR, CG, CB].iter().enumerate() {
                assert_eq!(
                    px[ch],
                    rounded_premultiply(c, alpha),
                    "channel {ch} at coverage {coverage} (combined alpha {alpha})"
                );
            }
        }
    }
}

/// #2254 (the review gaps of #2251): each glyph blit helper on its own, at a
/// half pixel and under an uneven scale, where the glyph atlas's whole-pixel
/// origins do not reach it. Every texel of a glyph image must be drawn, and
/// drawn as often as every other.
#[cfg(test)]
mod half_pixel_glyph_blit_helper_tests {
    use super::*;

    /// A 4x3 glyph image whose texel `(x, y)` has red `40 * x + 20` and green
    /// `60 * y + 30`, all opaque: each texel is told apart by its colour.
    fn ramp() -> Vec<u8> {
        (0..3_u32)
            .flat_map(|y| {
                (0..4_u32).map(move |x| [(40 * x + 20) as u8, (60 * y + 30) as u8, 9, 255])
            })
            .flatten()
            .collect()
    }

    /// How many device pixels each texel of [`ramp`] landed on.
    fn counts(pixmap: &Pixmap) -> [[u32; 4]; 3] {
        let mut n = [[0_u32; 4]; 3];
        for p in pixmap.data().as_chunks::<4>().0 {
            if p[3] != 0 {
                let (x, y) = ((p[0] as usize - 20) / 40, (p[1] as usize - 30) / 60);
                n[y][x] += 1;
            }
        }
        n
    }

    /// `(gx, gy, transform)` placements and the pixels each texel must get.
    fn placements() -> [(f32, f32, Transform, u32); 5] {
        [
            (10.0, 10.0, Transform::identity(), 1),
            (10.5, 10.0, Transform::identity(), 1),
            (10.0, 10.5, Transform::identity(), 1),
            (10.5, 10.5, Transform::identity(), 1),
            // Off the atlas's grid: an uneven scale, the glyph's corner at
            // device (21.5, 31.5).
            (
                10.25,
                10.5,
                Transform::from_row(2.0, 0.0, 0.0, 3.0, 1.0, 0.0),
                6,
            ),
        ]
    }

    #[test]
    fn a_premultiplied_colour_glyph_on_a_half_pixel_keeps_every_texel() {
        let data = ramp();
        for (gx, gy, ts, want) in placements() {
            let mut pixmap = Pixmap::new(64, 64).unwrap();
            blit_premultiplied_into(&mut pixmap, None, &data, 4, 3, gx, gy, ts, 255);
            let n = counts(&pixmap);
            assert!(
                n.iter().flatten().all(|&c| c == want),
                "at ({gx}, {gy}) under {ts:?}: pixels per texel {n:?}"
            );
        }
    }

    #[test]
    fn a_straight_colour_glyph_on_a_half_pixel_keeps_every_texel() {
        let data = ramp();
        let mut scratch = Vec::new();
        for (gx, gy, ts, want) in placements() {
            let mut pixmap = Pixmap::new(64, 64).unwrap();
            blit_color_glyph_into(&mut pixmap, None, &mut scratch, &data, 4, 3, gx, gy, ts);
            let n = counts(&pixmap);
            assert!(
                n.iter().flatten().all(|&c| c == want),
                "at ({gx}, {gy}) under {ts:?}: pixels per texel {n:?}"
            );
        }
    }

    #[test]
    fn a_coverage_glyph_on_a_half_pixel_keeps_every_texel() {
        // Coverage `10 + 20 * x + 80 * y` per texel, drawn in opaque white: the
        // texel is read back from the pixel's alpha.
        let mask: Vec<u8> = (0..3_u32)
            .flat_map(|y| (0..4_u32).map(move |x| (10 + 20 * x + 80 * y) as u8))
            .collect();
        let mut scratch = Vec::new();
        for (gx, gy, ts, want) in placements() {
            let mut pixmap = Pixmap::new(64, 64).unwrap();
            blit_alpha_mask_into(
                &mut pixmap,
                None,
                &mut scratch,
                &mask,
                4,
                3,
                gx,
                gy,
                [255, 255, 255, 255],
                ts,
            );
            let mut n = [[0_u32; 4]; 3];
            for p in pixmap.data().as_chunks::<4>().0 {
                if p[3] != 0 {
                    let v = p[3] as u32 - 10;
                    n[(v / 80) as usize][((v % 80) / 20) as usize] += 1;
                }
            }
            assert!(
                n.iter().flatten().all(|&c| c == want),
                "at ({gx}, {gy}) under {ts:?}: pixels per texel {n:?}"
            );
        }
    }
}

/// [`Touched`] and [`Painter::lift_clips`] (#549, #2057's cost): a layer
/// composites only where it was drawn, an overlap once, and a lift draws with
/// the clips below the lifted ones and gives them back.
#[cfg(test)]
mod touched_and_lift_tests {
    use super::*;
    use peniko::kurbo::Rect;

    const RED: AlphaColor<Srgb> = AlphaColor::new([0.8, 0.0, 0.0, 1.0]);

    fn rect(p: &mut TinySkiaPainter, x0: f64, y0: f64, x1: f64, y1: f64) {
        p.fill_color(
            Fill::NonZero,
            Affine::IDENTITY,
            RED,
            &PaintShape::Rect(Rect::new(x0, y0, x1, y1)),
        );
    }

    fn alpha(p: &TinySkiaPainter, x: u32, y: u32) -> u8 {
        p.pixels()[((y * p.width() + x) * 4 + 3) as usize]
    }

    /// An opaque draw composited at 0.5.
    fn half(a: u8) -> bool {
        (127..=128).contains(&a)
    }

    /// Every pixel added is covered, by rects that never overlap, at most
    /// [`TOUCHED_RECTS`] of them: over a few thousand pseudo-random rects, small
    /// and large, scattered and clustered.
    #[test]
    fn touched_covers_what_was_added_with_disjoint_rects() {
        let mut seed = 0x2057_u64;
        let mut next = |n: u32| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) % n as u64) as u32
        };
        for _ in 0..300 {
            let mut t = Touched::EMPTY;
            let mut added = Vec::new();
            for _ in 0..12 {
                let (x0, y0) = (next(60), next(60));
                let span = if next(2) == 0 { 4 } else { 30 };
                let r = DeviceRect {
                    x0,
                    y0,
                    x1: x0 + 1 + next(span),
                    y1: y0 + 1 + next(span),
                };
                t.add(r);
                added.push(r);
                let kept = t.rects();
                assert!(kept.len() <= TOUCHED_RECTS);
                for (i, a) in kept.iter().enumerate() {
                    for b in &kept[i + 1..] {
                        assert!(a.intersect(*b).is_empty(), "{a:?} overlaps {b:?}");
                    }
                }
                for a in &added {
                    for y in a.y0..a.y1 {
                        for x in a.x0..a.x1 {
                            let cell = DeviceRect {
                                x0: x,
                                y0: y,
                                x1: x + 1,
                                y1: y + 1,
                            };
                            assert!(
                                kept.iter().any(|k| device_rect_within(cell, *k)),
                                "({x}, {y}) of {a:?} is not in {kept:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A layer drawn into at two far corners composites the two draws, not
    /// the rect spanning them, and still composites both.
    #[test]
    fn a_layer_composites_where_it_was_drawn() {
        let mut p = TinySkiaPainter::new(400, 400);
        let bounds = PaintShape::Rect(Rect::new(0.0, 0.0, 400.0, 400.0));
        p.push_layer(BlendMode::Normal, 0.5, Affine::IDENTITY, &bounds);
        rect(&mut p, 10.0, 10.0, 20.0, 20.0);
        rect(&mut p, 370.0, 370.0, 380.0, 380.0);
        p.pop_layer();
        assert!(half(alpha(&p, 15, 15)));
        assert!(half(alpha(&p, 375, 375)));
        assert_eq!(alpha(&p, 200, 200), 0);
        let px = p.stats().layer_px;
        assert!(px <= 2 * 16 * 16, "{px} layer pixels for two 10x10 draws");
    }

    /// Two draws that overlap in a layer at 0.5 are composited once there:
    /// the overlap is as translucent as the rest, not composited twice.
    #[test]
    fn an_overlap_in_a_layer_is_composited_once() {
        let mut p = TinySkiaPainter::new(200, 200);
        let bounds = PaintShape::Rect(Rect::new(0.0, 0.0, 200.0, 200.0));
        p.push_layer(BlendMode::Normal, 0.5, Affine::IDENTITY, &bounds);
        rect(&mut p, 10.0, 10.0, 110.0, 30.0);
        rect(&mut p, 100.0, 25.0, 115.0, 60.0);
        p.pop_layer();
        for (x, y) in [(50, 20), (105, 27), (107, 50)] {
            assert!(half(alpha(&p, x, y)), "at ({x}, {y}): {}", alpha(&p, x, y));
        }
    }

    /// Inside a clip, a translucent layer and a second clip, lifting the top
    /// three draws with no clip at all, into the layer; the clips are back
    /// after, in the order they were pushed, and the layer still composites
    /// at its opacity. A lift inside the lift lifts only the clip pushed
    /// since.
    #[test]
    fn a_lift_draws_under_the_clips_below_and_gives_them_back() {
        let mut p = TinySkiaPainter::new(200, 200);
        let clip = |p: &mut TinySkiaPainter, x0, y0, x1, y1| {
            p.push_clip(
                Fill::NonZero,
                Affine::IDENTITY,
                &PaintShape::Rect(Rect::new(x0, y0, x1, y1)),
            )
        };
        clip(&mut p, 0.0, 0.0, 100.0, 200.0);
        p.push_layer(
            BlendMode::Normal,
            0.5,
            Affine::IDENTITY,
            &PaintShape::Rect(Rect::new(0.0, 0.0, 200.0, 200.0)),
        );
        clip(&mut p, 0.0, 0.0, 50.0, 200.0);
        rect(&mut p, 0.0, 0.0, 200.0, 10.0);
        assert!(p.lift_clips(2));
        rect(&mut p, 0.0, 20.0, 200.0, 30.0);
        clip(&mut p, 0.0, 40.0, 200.0, 50.0);
        assert!(p.lift_clips(1));
        rect(&mut p, 0.0, 60.0, 200.0, 70.0);
        p.restore_lifted_clips();
        // The nested lift's clip is back: this fills its band alone.
        rect(&mut p, 0.0, 0.0, 200.0, 200.0);
        p.pop_layer();
        p.restore_lifted_clips();
        rect(&mut p, 0.0, 80.0, 200.0, 90.0);
        p.pop_layer();
        p.pop_layer();
        p.pop_layer();
        rect(&mut p, 0.0, 100.0, 200.0, 110.0);
        // Before the lift: both clips.
        assert_eq!((half(alpha(&p, 40, 5)), alpha(&p, 70, 5)), (true, 0));
        // Lifted: the outer clip still cuts at 100, the inner one does not.
        assert_eq!((half(alpha(&p, 70, 25)), alpha(&p, 150, 25)), (true, 0));
        // The nested lift drops the clip pushed inside the first one only.
        assert_eq!((half(alpha(&p, 70, 65)), alpha(&p, 150, 65)), (true, 0));
        assert_eq!((half(alpha(&p, 70, 45)), alpha(&p, 70, 55)), (true, 0));
        // Back under both clips, still in the layer.
        assert_eq!((half(alpha(&p, 40, 85)), alpha(&p, 70, 85)), (true, 0));
        // Everything closed.
        assert_eq!((alpha(&p, 150, 105), alpha(&p, 40, 105)), (255, 255));
    }
}

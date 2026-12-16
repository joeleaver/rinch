//! A rounded dashed or dotted border: the closed centre line, measured and
//! dashed as Skia measures it, and painted under the ring clip.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{
    Affine, BezPath, Cap, Circle, Join, ParamCurve, PathSeg, Point, Rect, Stroke, Vec2,
};

use super::sides::push_dot;
use super::*;
use crate::paint::painter::Painter;
use crate::paint::radii::BorderRadii;

/// The closed centre line of a rounded border: `rect` is the centre line's
/// box, `radii` its corners (fitted here). It starts at the left end of the
/// top edge and runs clockwise, which is where Chrome 156's dashes start:
/// of the eight places a rounded rect's path can start, in either direction,
/// only this one (and its mirror image, the right end of the bottom edge run
/// anticlockwise, which lays the same dashes on a symmetric box) reproduces
/// Chrome's dashes on both a `1px` and a `2px` rounded border. It is built
/// here, not taken from a kurbo `RoundedRect`, so the dashes do not depend on
/// where a shape's path happens to start.
pub(in crate::paint) fn centre_line(rect: Rect, radii: BorderRadii) -> BezPath {
    let r = radii.fitted(rect.width(), rect.height());
    let Rect { x0, y0, x1, y1 } = rect;
    let mut path = BezPath::new();
    path.move_to((x0 + r.top_left.x, y0));
    // One cubic per corner, as Skia keeps one conic per corner: the dashes are
    // measured by splitting each corner the way Skia splits it.
    const K: f64 = 0.552_284_749_8;
    let corner = |path: &mut BezPath, rad: Vec2, start: Point, end: Point, c1: Vec2, c2: Vec2| {
        path.line_to(start);
        if rad.x > 0.0 && rad.y > 0.0 {
            path.curve_to(start + c1, end + c2, end);
        } else {
            path.line_to(end);
        }
    };
    let (tr, br, bl, tl) = (r.top_right, r.bottom_right, r.bottom_left, r.top_left);
    corner(
        &mut path,
        tr,
        Point::new(x1 - tr.x, y0),
        Point::new(x1, y0 + tr.y),
        Vec2::new(K * tr.x, 0.0),
        Vec2::new(0.0, -K * tr.y),
    );
    corner(
        &mut path,
        br,
        Point::new(x1, y1 - br.y),
        Point::new(x1 - br.x, y1),
        Vec2::new(0.0, K * br.y),
        Vec2::new(K * br.x, 0.0),
    );
    corner(
        &mut path,
        bl,
        Point::new(x0 + bl.x, y1),
        Point::new(x0, y1 - bl.y),
        Vec2::new(-K * bl.x, 0.0),
        Vec2::new(0.0, K * bl.y),
    );
    corner(
        &mut path,
        tl,
        Point::new(x0, y0 + tl.y),
        Point::new(x0 + tl.x, y0),
        Vec2::new(0.0, -K * tl.y),
        Vec2::new(-K * tl.x, 0.0),
    );
    path.close_path();
    path
}

/// A path measured as Skia measures it (`SkContourMeasure`), so that the
/// dashes fall where Chrome's do along a curve.
///
/// Skia measures a curve as a polyline: it splits a corner at its middle
/// until the curve's midpoint is within half a pixel (on each axis) of the
/// chord's, and maps a distance to a curve parameter linearly within a
/// chord. That polyline is a little shorter than the curve (a 2x `12px`
/// radius by about 0.2 px a corner), which matters twice: Blink floors the
/// measured length before fitting the dashes, and a dash's place along the
/// path follows the chords. Measuring the true arc length instead put one
/// dash too many round a long rounded box at 2x, and the dashes drifted by
/// a pixel along its edges (review of #2391).
struct Measure {
    /// `(segment, t0, t1, d0, d1)`: a chord of `segment` from `t0` to `t1`,
    /// at distances `d0` to `d1` along the path.
    pieces: Vec<(PathSeg, f64, f64, f64, f64)>,
    length: f64,
}

impl Measure {
    /// Skia's `CHEAP_DIST_LIMIT`.
    const TOLERANCE: f64 = 0.5;

    fn new(path: &BezPath) -> Self {
        let mut m = Measure {
            pieces: Vec::new(),
            length: 0.0,
        };
        for seg in path.segments() {
            match seg {
                PathSeg::Line(l) => m.push(seg, 0.0, 1.0, (l.p1 - l.p0).hypot()),
                _ => m.split(seg, 0.0, 1.0, 0),
            }
        }
        m
    }

    fn push(&mut self, seg: PathSeg, t0: f64, t1: f64, len: f64) {
        if len <= 0.0 {
            return;
        }
        let d0 = self.length;
        self.length += len;
        self.pieces.push((seg, t0, t1, d0, self.length));
    }

    fn split(&mut self, seg: PathSeg, t0: f64, t1: f64, depth: u32) {
        let (a, b) = (seg.eval(t0), seg.eval(t1));
        let tm = (t0 + t1) / 2.0;
        let off = seg.eval(tm) - a.midpoint(b);
        if depth < 10 && off.x.abs().max(off.y.abs()) > Self::TOLERANCE {
            self.split(seg, t0, tm, depth + 1);
            self.split(seg, tm, t1, depth + 1);
        } else {
            self.push(seg, t0, t1, (b - a).hypot());
        }
    }

    /// The segment and parameter at distance `d`.
    fn at(&self, d: f64) -> Option<(usize, f64)> {
        let i = self
            .pieces
            .iter()
            .position(|p| d <= p.4 + 1e-9)
            .or_else(|| self.pieces.len().checked_sub(1))?;
        let (_, t0, t1, d0, d1) = self.pieces[i];
        let f = ((d - d0) / (d1 - d0)).clamp(0.0, 1.0);
        Some((i, t0 + (t1 - t0) * f))
    }

    fn point(&self, d: f64) -> Option<Point> {
        self.at(d).map(|(i, t)| self.pieces[i].0.eval(t))
    }

    /// The part of the path from `a` to `b`, appended as one open subpath.
    fn segment(&self, a: f64, b: f64, out: &mut BezPath) {
        let mut started = false;
        for &(seg, t0, t1, d0, d1) in &self.pieces {
            if d1 <= a || d0 >= b {
                continue;
            }
            let lerp = |d: f64| t0 + (t1 - t0) * ((d - d0) / (d1 - d0)).clamp(0.0, 1.0);
            let (ta, tb) = (lerp(a.max(d0)), lerp(b.min(d1)));
            let part = seg.subsegment(ta..tb);
            if !started {
                out.move_to(part.start());
                started = true;
            }
            match part {
                PathSeg::Line(l) => out.line_to(l.p1),
                PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
                PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
            }
        }
    }
}

/// A rounded dashed or dotted border (`DrawCurvedDashedDottedBoxSide`):
/// the closed centre line dashed, clipped to `ring`, or to `ring` and
/// `side_clip` for one side of a border whose sides differ.
#[allow(clippy::too_many_arguments)]
pub(in crate::paint) fn paint_rounded(
    painter: &mut dyn Painter,
    transform: Affine,
    color: AlphaColor<Srgb>,
    centre: &BezPath,
    ring: &BezPath,
    side_clip: Option<&BezPath>,
    width: f64,
    stroke_width: f64,
    dash: Dash,
) {
    // Blink takes the length as a whole number of pixels.
    let measure = Measure::new(centre);
    let length = measure.length.floor();
    let pattern = pattern(dash, length, width, true);
    painter.push_clip(Fill::NonZero, transform, &ring.clone().into());
    if let Some(clip) = side_clip {
        painter.push_clip(Fill::NonZero, transform, &clip.clone().into());
    }
    match pattern {
        Some(p) if p.round => {
            let mut dots = BezPath::new();
            let period = p.on + p.off;
            let mut at = 0.0;
            // Not at `length` itself on a closed path: that is the start.
            while at < length - 1e-6 {
                if let Some(c) = measure.point(at) {
                    push_dot(&mut dots, Circle::new(c, width / 2.0), &[]);
                }
                at += period;
            }
            if !dots.is_empty() {
                painter.fill_color(Fill::NonZero, transform, color, &dots.into());
            }
        }
        Some(p) => {
            let mut dashes = BezPath::new();
            let period = p.on + p.off;
            let mut at = 0.0;
            // Skia dashes to the measured end, past the floored length.
            while at < measure.length {
                measure.segment(at, (at + p.on).min(measure.length), &mut dashes);
                at += period;
            }
            // The stroke is `2.2 w` wide and the ring clips it, so the
            // dashes' ends are clipped along with their sides.
            let stroke = Stroke::new(stroke_width * 2.2)
                .with_caps(Cap::Butt)
                .with_join(Join::Miter);
            painter.stroke_color(&stroke, transform, color, &dashes.into());
        }
        None => {
            let stroke = Stroke::new(stroke_width * 2.2).with_join(Join::Miter);
            painter.stroke_color(&stroke, transform, color, &centre.clone().into());
        }
    }
    if side_clip.is_some() {
        painter.pop_layer();
    }
    painter.pop_layer();
}

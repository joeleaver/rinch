//! Curves flattened before Vello sees them (#2321): [`fine`] and its lazy
//! [`Flat`] shape.

use peniko::kurbo::{Affine, Point, Rect, Vec2};

use crate::paint::painter::PaintShape;

/// The most, in device px, a curve `VelloPainter` hands Vello strays from the
/// true curve (#2321). Vello flattens every curve itself at a fixed 0.25
/// device px (`flatten.wgsl`), and each chord lies inside a convex arc, so a
/// rounded corner covered up to 64 levels less than its area (52 measured at
/// 1x, a 5px corner). A pixel's coverage error is at most the distance the
/// polygon strays, so at 0.03 a corner pixel is within about 8 levels of the
/// area (measured 3–8). Lines are not flattened again, and Vello's area
/// coverage of a polygon is exact, so this is the whole error. Glyphs never
/// come through here (`draw_glyphs` hands Vello outlines, or atlas masks, of
/// its own).
///
/// Why 0.03: each line costs about 130 instructions to work out and encode,
/// and the corner's lines go as `1 / sqrt(tolerance)`. At 0.02 the 140
/// rounded boxes of `vello_paint::split_surface_140_boxes` cost 6.6% more
/// than Vello's own curves; at 0.03 they cost the same (−0.1%), at 0.04 5%
/// less but up to 12 levels off. Measured by sweeping it (review of #2380).
pub(crate) const CURVE_TOLERANCE: f64 = 0.03;

/// `shape` with its curves flattened to lines at most [`CURVE_TOLERANCE`]
/// device px from them under `transform`, or `None` when it has none to
/// flatten (a rect, a line, a square rounded rect, a path of lines, or a
/// transform that collapses it). The lines stay in `shape`'s own space, so
/// the transform, a brush transform and a stroke's width mean what they did.
///
/// It is a [`Shape`](peniko::kurbo::Shape) whose path elements are worked
/// out as Vello's encoder reads them ([`FlatIter`]), not a path built first:
/// no polygon is written to memory and read back.
pub(crate) fn fine(transform: Affine, shape: &PaintShape) -> Option<Flat<'_>> {
    use peniko::kurbo::PathEl;
    use std::f64::consts::{FRAC_PI_2, TAU};
    let curved = match shape {
        PaintShape::Rect(_) | PaintShape::Line(_) => false,
        PaintShape::RoundedRect(r) => {
            let r = r.radii();
            r.top_left > 0.0 || r.top_right > 0.0 || r.bottom_right > 0.0 || r.bottom_left > 0.0
        }
        PaintShape::Circle(c) => c.radius > 0.0,
        PaintShape::BezPath(p) => p
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::QuadTo(..) | PathEl::CurveTo(..))),
    };
    if !curved {
        return None;
    }
    // The transform's largest stretch: a local error of `t` is at most
    // `t * stretch` device px.
    let [a, b, c, d, _, _] = transform.as_coeffs();
    let (sum, det) = (a * a + b * b + c * c + d * d, a * d - b * c);
    let stretch = ((sum + (sum * sum - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt();
    if !(stretch.is_finite() && stretch > 0.0) {
        return None;
    }
    let tolerance = CURVE_TOLERANCE / stretch;
    let bounds = shape.control_bounds().inflate(tolerance, tolerance);
    let mut ops = Ops::default();
    match shape {
        PaintShape::BezPath(p) => {
            return Some(Flat {
                ops,
                path: Some(p.elements()),
                tolerance,
                bounds,
            });
        }
        PaintShape::RoundedRect(rr) => {
            // As kurbo's `RoundedRect` path runs, so a dash pattern stroked
            // along it has the same phase on both painters: from the
            // top-left corner's start on the left edge `(x0, y0 + r)`, round
            // that corner, then clockwise on screen.
            let Rect { x0, y0, x1, y1 } = rr.rect();
            let r = rr.radii();
            let (up, right, down, left) = (
                Vec2::new(0.0, -1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(-1.0, 0.0),
            );
            // Each corner: its radius, its centre, and the directions it runs
            // from and to.
            let corners = [
                (
                    r.top_left,
                    Point::new(x0 + r.top_left, y0 + r.top_left),
                    [left, up],
                ),
                (
                    r.top_right,
                    Point::new(x1 - r.top_right, y0 + r.top_right),
                    [up, right],
                ),
                (
                    r.bottom_right,
                    Point::new(x1 - r.bottom_right, y1 - r.bottom_right),
                    [right, down],
                ),
                (
                    r.bottom_left,
                    Point::new(x0 + r.bottom_left, y1 - r.bottom_left),
                    [down, left],
                ),
            ];
            ops.push(Op::Move(Point::new(x0, y0 + r.top_left)));
            // The corners usually share a radius: work its polygon out once.
            let mut last: Option<(f64, ArcPolygon)> = None;
            for (i, (rad, centre, [from, to])) in corners.into_iter().enumerate() {
                if rad > 0.0 {
                    let poly = match last {
                        Some((r, p)) if r == rad => p,
                        _ => ArcPolygon::new(rad, tolerance, FRAC_PI_2),
                    };
                    last = Some((rad, poly));
                    if i > 0 {
                        ops.push(Op::Line(centre + from * rad));
                    }
                    ops.push(Op::ArcOp(ArcOp {
                        centre,
                        from,
                        end: centre + to * rad,
                        poly,
                    }));
                } else if i > 0 {
                    ops.push(Op::Line(centre));
                }
            }
            ops.push(Op::Close);
        }
        PaintShape::Circle(c) => {
            let east = Vec2::new(1.0, 0.0);
            let start = c.center + east * c.radius;
            ops.push(Op::Move(start));
            ops.push(Op::ArcOp(ArcOp {
                centre: c.center,
                from: east,
                end: start,
                poly: ArcPolygon::new(c.radius, tolerance, TAU),
            }));
            ops.push(Op::Close);
        }
        PaintShape::Rect(_) | PaintShape::Line(_) => return None,
    }
    Some(Flat {
        ops,
        path: None,
        tolerance,
        bounds,
    })
}

/// [`fine`]'s lines as a path (tests, and anything that needs them twice).
#[cfg(test)]
pub(crate) fn flattened(transform: Affine, shape: &PaintShape) -> Option<peniko::kurbo::BezPath> {
    use peniko::kurbo::Shape;
    fine(transform, shape).map(|f| f.path_elements(0.0).collect())
}

/// A curved [`PaintShape`] flattened lazily: see [`fine`]. A path's own
/// elements when `path` is set, else a rounded rect's or circle's outline as
/// `ops`.
pub(crate) struct Flat<'a> {
    ops: Ops,
    path: Option<&'a [peniko::kurbo::PathEl]>,
    tolerance: f64,
    bounds: Rect,
}

/// At most a move, four lines and four arcs, and a close.
#[derive(Clone, Copy, Default)]
struct Ops {
    ops: [Op; 10],
    len: usize,
}

impl Ops {
    fn push(&mut self, op: Op) {
        self.ops[self.len] = op;
        self.len += 1;
    }
}

#[derive(Clone, Copy, Default)]
enum Op {
    #[default]
    Close,
    Move(Point),
    Line(Point),
    ArcOp(ArcOp),
}

/// A circular arc about `centre` from the unit direction `from` to the point
/// `end` (on the circle), drawn as `poly`'s chords.
#[derive(Clone, Copy)]
struct ArcOp {
    centre: Point,
    from: Vec2,
    end: Point,
    poly: ArcPolygon,
}

/// The polygon an arc of radius `r` sweeping `sweep` radians is drawn as,
/// within `tolerance` of it.
///
/// A chord across angle `a` between two points on the circle lies up to
/// `s = r (1 - cos(a / 2))` inside it, and the polygon of such chords covers
/// less than the circle everywhere. Moving the vertices out to
/// `2r / (1 + cos(a / 2))` puts them about `s / 2` outside and each chord's
/// middle as far inside, so `a` may be the angle whose `s` is twice the
/// tolerance (about 1.4x fewer chords), and the coverage errors either side
/// partly cancel. The vertices sit half a step in from the arc's ends, so the
/// two end chords (from an end on the circle to the first vertex outside it)
/// stray no further.
#[derive(Clone, Copy)]
struct ArcPolygon {
    /// Vertices between the arc's ends (0: one chord is within tolerance).
    n: usize,
    /// Their distance from the centre.
    radius: f64,
    /// `sin_cos` of half the angle between two of them.
    half: (f64, f64),
}

impl ArcPolygon {
    /// `sweep` is signed: positive turns from +x towards +y (clockwise on
    /// screen).
    fn new(r: f64, tolerance: f64, sweep: f64) -> Self {
        let none = Self {
            n: 0,
            radius: r,
            half: (0.0, 1.0),
        };
        // `x = 2 tolerance / r` is `1 - cos(a / 2)` for the widest chord. An
        // arc that sags no more than the tolerance is one chord.
        let x = 2.0 * tolerance / r;
        if r.is_nan() || r <= 0.0 || x >= 1.0 || 0.5 * x >= 1.0 - (sweep / 2.0).cos() {
            return none;
        }
        // `acos(1 - x) >= sqrt(2x) (1 + x / 12)`: no wider than allowed.
        let a = 2.0 * (2.0 * x).sqrt() * (1.0 + x / 12.0);
        // A negative sweep turns the other way: `half`'s sine carries it.
        let n = ((sweep.abs() / a).ceil() as usize).clamp(1, 4096);
        let half = (sweep / (2 * n) as f64).sin_cos();
        Self {
            n,
            radius: 2.0 * r / (1.0 + half.1),
            half,
        }
    }
}

/// `v` turned by the angle whose `sin_cos` is `(sin, cos)`.
fn rotate(v: Vec2, (sin, cos): (f64, f64)) -> Vec2 {
    Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

impl peniko::kurbo::Shape for Flat<'_> {
    type PathElementsIter<'iter>
        = FlatIter<'iter>
    where
        Self: 'iter;

    fn path_elements(&self, _tolerance: f64) -> FlatIter<'_> {
        FlatIter {
            ops: &self.ops,
            path: self.path,
            index: 0,
            current: Point::ZERO,
            start: Point::ZERO,
            emit: Emit::Idle,
            tolerance: self.tolerance,
            quarter: None,
        }
    }

    fn area(&self) -> f64 {
        peniko::kurbo::BezPath::from_vec(self.path_elements(0.0).collect()).area()
    }

    fn perimeter(&self, accuracy: f64) -> f64 {
        peniko::kurbo::BezPath::from_vec(self.path_elements(0.0).collect()).perimeter(accuracy)
    }

    fn winding(&self, pt: Point) -> i32 {
        peniko::kurbo::BezPath::from_vec(self.path_elements(0.0).collect()).winding(pt)
    }

    fn bounding_box(&self) -> Rect {
        self.bounds
    }
}

/// [`Flat`]'s path elements, worked out one at a time: its subpaths, their
/// start points and their direction are the source's, and its lines are
/// kept as they are.
///
/// A path's cubic that is a circular arc (what kurbo makes of a
/// `RoundedRect`'s or `BorderRadii`'s circular corners, so a solid rounded
/// border's ring and a shadow's shape: endpoints on one circle, tangent to
/// it, equal arms, and its middle on it too) is drawn as [`ArcPolygon`]'s
/// chords, as a rounded rect is. Any other quad or cubic is cut into `n`
/// equal steps of its parameter, `n` by Wang's formula (`n^2 >= d(d - 1) M /
/// (8 tol)`, `M` the largest second difference of its control points), which
/// bounds the distance from the curve to its chords by the tolerance with no
/// recursion.
pub(crate) struct FlatIter<'a> {
    ops: &'a Ops,
    path: Option<&'a [peniko::kurbo::PathEl]>,
    index: usize,
    current: Point,
    start: Point,
    emit: Emit,
    tolerance: f64,
    /// The last circular quarter's polygon, by radius and turn.
    quarter: Option<(f64, f64, ArcPolygon)>,
}

/// The lines of the curve being emitted.
#[derive(Clone, Copy)]
enum Emit {
    Idle,
    /// `left` more vertices at `radius` from `centre`, the next in direction
    /// `v`, each turned by `turn` from the last; then `end`.
    Arc {
        centre: Point,
        v: Vec2,
        turn: (f64, f64),
        radius: f64,
        left: usize,
        end: Point,
    },
    /// The points at `t = i / n` of the Bezier `pts` (a quad when `quad`),
    /// up to `n - 1`; then its end.
    Curve {
        pts: [Vec2; 4],
        quad: bool,
        i: usize,
        n: usize,
    },
}

impl FlatIter<'_> {
    fn start_arc(&mut self, arc: ArcOp) {
        let (sin, cos) = arc.poly.half;
        self.emit = Emit::Arc {
            centre: arc.centre,
            v: rotate(arc.from, arc.poly.half),
            turn: (2.0 * sin * cos, 2.0 * cos * cos - 1.0),
            radius: arc.poly.radius,
            left: arc.poly.n,
            end: arc.end,
        };
        self.current = arc.end;
    }
}

impl Iterator for FlatIter<'_> {
    type Item = peniko::kurbo::PathEl;

    fn next(&mut self) -> Option<peniko::kurbo::PathEl> {
        use peniko::kurbo::PathEl;
        loop {
            match &mut self.emit {
                Emit::Idle => {}
                Emit::Arc {
                    centre,
                    v,
                    turn,
                    radius,
                    left,
                    end,
                } => {
                    if *left > 0 {
                        *left -= 1;
                        let p = *centre + *v * *radius;
                        *v = rotate(*v, *turn);
                        return Some(PathEl::LineTo(p));
                    }
                    let end = *end;
                    self.emit = Emit::Idle;
                    return Some(PathEl::LineTo(end));
                }
                Emit::Curve { pts, quad, i, n } => {
                    let [a, b, c, d] = *pts;
                    if *i < *n {
                        let t = *i as f64 / *n as f64;
                        let mt = 1.0 - t;
                        *i += 1;
                        let p = if *quad {
                            a * (mt * mt) + b * (2.0 * mt * t) + c * (t * t)
                        } else {
                            a * (mt * mt * mt)
                                + b * (3.0 * mt * mt * t)
                                + c * (3.0 * mt * t * t)
                                + d * (t * t * t)
                        };
                        return Some(PathEl::LineTo(p.to_point()));
                    }
                    let end = if *quad { c } else { d };
                    self.emit = Emit::Idle;
                    return Some(PathEl::LineTo(end.to_point()));
                }
            }
            let el = match self.path {
                None => {
                    if self.index >= self.ops.len {
                        return None;
                    }
                    let op = self.ops.ops[self.index];
                    self.index += 1;
                    match op {
                        Op::Move(p) => PathEl::MoveTo(p),
                        Op::Line(p) => PathEl::LineTo(p),
                        Op::Close => PathEl::ClosePath,
                        Op::ArcOp(arc) => {
                            self.start_arc(arc);
                            continue;
                        }
                    }
                }
                Some(els) => {
                    let el = *els.get(self.index)?;
                    self.index += 1;
                    el
                }
            };
            match el {
                PathEl::MoveTo(p) => {
                    (self.current, self.start) = (p, p);
                    return Some(el);
                }
                PathEl::LineTo(p) => {
                    self.current = p;
                    return Some(el);
                }
                PathEl::ClosePath => {
                    self.current = self.start;
                    return Some(el);
                }
                PathEl::QuadTo(p1, p2) => {
                    let (a, b, c) = (self.current.to_vec2(), p1.to_vec2(), p2.to_vec2());
                    let n = wang_steps(0.25 * (a - 2.0 * b + c).hypot(), self.tolerance);
                    self.emit = Emit::Curve {
                        pts: [a, b, c, c],
                        quad: true,
                        i: 1,
                        n,
                    };
                    self.current = p2;
                }
                PathEl::CurveTo(p1, p2, p3) => {
                    if let Some((centre, r, from, sweep)) =
                        circular_arc(self.current, p1, p2, p3, self.tolerance)
                    {
                        let quarter_turn = (sweep.abs() - std::f64::consts::FRAC_PI_2).abs() < 1e-9;
                        let poly = match self.quarter {
                            Some((qr, qs, p)) if quarter_turn && qr == r && qs == sweep => p,
                            _ => {
                                let p = ArcPolygon::new(r, self.tolerance, sweep);
                                if quarter_turn {
                                    self.quarter = Some((r, sweep, p));
                                }
                                p
                            }
                        };
                        self.start_arc(ArcOp {
                            centre,
                            from,
                            end: p3,
                            poly,
                        });
                    } else {
                        let (a, b, c, d) = (
                            self.current.to_vec2(),
                            p1.to_vec2(),
                            p2.to_vec2(),
                            p3.to_vec2(),
                        );
                        let m = (a - 2.0 * b + c).hypot().max((b - 2.0 * c + d).hypot());
                        self.emit = Emit::Curve {
                            pts: [a, b, c, d],
                            quad: false,
                            i: 1,
                            n: wang_steps(0.75 * m, self.tolerance),
                        };
                        self.current = p3;
                    }
                }
            }
        }
    }
}

/// Wang's step count for a curve whose `d(d - 1) / 8 * M` is `k`.
fn wang_steps(k: f64, tolerance: f64) -> usize {
    let n = (k / tolerance).sqrt().ceil();
    if n.is_finite() {
        (n as usize).clamp(1, 4096)
    } else {
        1
    }
}

/// The circle the cubic `(p0, p1, p2, p3)` is an arc of, as `(centre,
/// radius, from, sweep)` (`from` the unit direction of its start, `sweep`
/// signed as [`ArcPolygon::new`] takes it), or `None` when it is not one to
/// within `tolerance` (local px), or sweeps more than a quarter turn.
///
/// The arc is drawn as the circle, so the cubic must be the circle's own
/// cubic: its arms each `4/3 tan(sweep / 4) r` long (kurbo's, which puts its
/// middle on the circle) to within the tolerance, tangent at both ends, and
/// its middle on the circle. A cubic wider than a quarter turn is left to
/// Wang's steps: one cubic is too far from a circle there, and past a half
/// turn the angle between the ends no longer says which way round it goes
/// (review of #2380). The sweep's sign is the start tangent's.
fn circular_arc(
    p0: Point,
    p1: Point,
    p2: Point,
    p3: Point,
    tolerance: f64,
) -> Option<(Point, f64, Vec2, f64)> {
    use std::f64::consts::FRAC_PI_2;
    let (t0, t1, d) = (p1 - p0, p3 - p2, p3 - p0);
    let (l0, l1) = (t0.hypot(), t1.hypot());
    if l0.is_nan() || l0 <= 0.0 || l1.is_nan() || l1 <= 0.0 {
        return None;
    }
    // The centre is on the normal at `p0`, on the side `p3` is, as far from
    // `p3` as from `p0`: `r = |d|^2 / (2 u.d)`.
    let mut u = Vec2::new(-t0.y, t0.x) / l0;
    if u.dot(d) < 0.0 {
        u = -u;
    }
    let ud = u.dot(d);
    if ud.is_nan() || ud <= 0.0 {
        return None;
    }
    let r = d.hypot2() / (2.0 * ud);
    let centre = p0 + u * r;
    let (a, b) = (p0 - centre, p3 - centre);
    // Which way round: the start tangent's turn about the centre. The end
    // must be reached turning that way, by no more than a quarter turn (and
    // a hair, for rounding).
    let turn = a.cross(t0).signum();
    let (cross, dot) = (a.cross(b), a.dot(b));
    if cross * turn <= 0.0 || dot < -1e-6 * r * r {
        return None;
    }
    let sweep = if dot.abs() < 1e-12 * r * r {
        FRAC_PI_2
    } else {
        cross.abs().atan2(dot).min(FRAC_PI_2)
    };
    // The circle's own cubic, to within the tolerance: tangent at the end,
    // both arms the right length, and the middle on the circle.
    let arm = if sweep == FRAC_PI_2 {
        4.0 / 3.0 * (std::f64::consts::FRAC_PI_8).tan() * r
    } else {
        4.0 / 3.0 * (sweep / 4.0).tan() * r
    };
    let mid =
        ((p0.to_vec2() + 3.0 * p1.to_vec2() + 3.0 * p2.to_vec2() + p3.to_vec2()) / 8.0).to_point();
    if t1.dot(b).abs() > tolerance * l1
        || (l0 - arm).abs() > tolerance
        || (l1 - arm).abs() > tolerance
        || ((mid - centre).hypot() - r).abs() > tolerance
    {
        return None;
    }
    Some((centre, r, a / r, sweep * turn))
}

#[cfg(test)]
mod flattened_tests;

//! A box's sides for the dash layout: the straight dashed or dotted side,
//! the solid side beside one, and their mitre cuts at the corners.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, BezPath, Circle, PathEl, Point, Rect, Shape, Vec2};

use super::*;
use crate::paint::painter::Painter;

/// Which side of a box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::paint) enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// A half-plane a side is cut to at a mitred corner: points `p` with
/// `(p - origin) x dir` of the same sign as `keep`'s.
#[derive(Clone, Copy, Debug)]
pub(in crate::paint) struct Cut {
    origin: Point,
    dir: Vec2,
    sign: f64,
}

impl Cut {
    fn new(origin: Point, through: Point, keep: Point) -> Self {
        let dir = through - origin;
        let sign = dir.cross(keep - origin).signum();
        Cut { origin, dir, sign }
    }

    fn side(&self, p: Point) -> f64 {
        self.dir.cross(p - self.origin) * self.sign
    }
}

/// The border box and the four widths, in device px.
#[derive(Clone, Copy, Debug)]
pub(in crate::paint) struct BoxEdges {
    pub(in crate::paint) rect: Rect,
    /// Top, right, bottom, left.
    pub(in crate::paint) widths: [f64; 4],
}

impl BoxEdges {
    fn width(&self, side: Side) -> f64 {
        self.widths[side as usize]
    }

    /// The cut at the corner between `side` and `adjacent`: the line from
    /// the outer corner to the inner one, keeping `side`'s part.
    pub(in crate::paint) fn miter(&self, side: Side, adjacent: Side) -> Cut {
        let r = self.rect;
        let [t, rt, b, l] = self.widths;
        let (outer, inner) = match (side, adjacent) {
            (Side::Top, Side::Left) | (Side::Left, Side::Top) => {
                (Point::new(r.x0, r.y0), Point::new(r.x0 + l, r.y0 + t))
            }
            (Side::Top, Side::Right) | (Side::Right, Side::Top) => {
                (Point::new(r.x1, r.y0), Point::new(r.x1 - rt, r.y0 + t))
            }
            (Side::Bottom, Side::Right) | (Side::Right, Side::Bottom) => {
                (Point::new(r.x1, r.y1), Point::new(r.x1 - rt, r.y1 - b))
            }
            _ => (Point::new(r.x0, r.y1), Point::new(r.x0 + l, r.y1 - b)),
        };
        let keep = match side {
            Side::Top => Point::new((r.x0 + r.x1) / 2.0, r.y0),
            Side::Bottom => Point::new((r.x0 + r.x1) / 2.0, r.y1),
            Side::Left => Point::new(r.x0, (r.y0 + r.y1) / 2.0),
            Side::Right => Point::new(r.x1, (r.y0 + r.y1) / 2.0),
        };
        Cut::new(outer, inner, keep)
    }
}

/// Append one straight side's marks to `out`, cut by `cuts`.
pub(in crate::paint) fn straight_side(
    out: &mut BezPath,
    edges: &BoxEdges,
    side: Side,
    dash: Dash,
    cuts: &[Cut],
) {
    let r = edges.rect;
    let w = edges.width(side);
    if w <= 0.0 {
        return;
    }
    let horizontal = matches!(side, Side::Top | Side::Bottom);
    let (start, length) = if horizontal {
        (r.x0, r.width())
    } else {
        (r.y0, r.height())
    };
    // The band across the side.
    let (b0, b1) = match side {
        Side::Top => (r.y0, r.y0 + w),
        Side::Bottom => (r.y1 - w, r.y1),
        Side::Left => (r.x0, r.x0 + w),
        Side::Right => (r.x1 - w, r.x1),
    };
    let at = |along: f64, across: f64| {
        if horizontal {
            Point::new(start + along, across)
        } else {
            Point::new(across, start + along)
        }
    };
    let marks = straight_marks(dash, length, w);
    for (a, b) in marks.spans {
        if cuts.is_empty() {
            // A plain rect, wound as `push_polygon` winds: kurbo's `Rect`
            // path runs clockwise on screen.
            let rect = Rect::from_points(at(a, b0), at(b, b1));
            out.extend(rect.path_elements(0.0));
        } else {
            let poly = [at(a, b0), at(b, b0), at(b, b1), at(a, b1)];
            push_polygon(out, &poly, cuts);
        }
    }
    for c in marks.dots {
        push_dot(out, Circle::new(at(c, (b0 + b1) / 2.0), w / 2.0), cuts);
    }
}

/// Append a round dot cut by `cuts`. A dot no cut crosses is four cubics, as
/// kurbo draws a circle, wound like the rects (clockwise on screen); one a
/// cut crosses is flattened and cut as a polygon; one wholly cut off is
/// dropped.
pub(super) fn push_dot(out: &mut BezPath, circle: Circle, cuts: &[Cut]) {
    let mut crossed = false;
    for cut in cuts {
        let d = cut.side(circle.center) / cut.dir.hypot();
        if d <= -circle.radius {
            return;
        }
        crossed |= d < circle.radius;
    }
    if !crossed {
        out.extend(circle.path_elements(TOLERANCE));
        return;
    }
    let mut flat = Vec::new();
    peniko::kurbo::flatten(circle.path_elements(TOLERANCE), TOLERANCE, |el| {
        if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
            flat.push(p);
        }
    });
    push_polygon(out, &flat, cuts);
}

/// Append a solid side's whole band, cut by `cuts` (a solid side beside a
/// dashed or dotted one, which Blink mitres).
pub(in crate::paint) fn solid_side(out: &mut BezPath, edges: &BoxEdges, side: Side, cuts: &[Cut]) {
    let r = edges.rect;
    let w = edges.width(side);
    let band = match side {
        Side::Top => Rect::new(r.x0, r.y0, r.x1, r.y0 + w),
        Side::Bottom => Rect::new(r.x0, r.y1 - w, r.x1, r.y1),
        Side::Left => Rect::new(r.x0, r.y0, r.x0 + w, r.y1),
        Side::Right => Rect::new(r.x1 - w, r.y0, r.x1, r.y1),
    };
    let poly = [
        Point::new(band.x0, band.y0),
        Point::new(band.x1, band.y0),
        Point::new(band.x1, band.y1),
        Point::new(band.x0, band.y1),
    ];
    push_polygon(out, &poly, cuts);
}

/// Append `poly` cut by every half-plane in `cuts` (Sutherland-Hodgman), as a
/// closed subpath, wound clockwise (on screen) whichever way it was built, so
/// a non-zero fill of them all is their union.
pub(super) fn push_polygon(out: &mut BezPath, poly: &[Point], cuts: &[Cut]) {
    let mut pts: Vec<Point> = poly.to_vec();
    for cut in cuts {
        if pts.is_empty() {
            break;
        }
        let mut next = Vec::with_capacity(pts.len() + 2);
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (sa, sb) = (cut.side(a), cut.side(b));
            if sa >= 0.0 {
                next.push(a);
            }
            if (sa >= 0.0) != (sb >= 0.0) {
                let t = sa / (sa - sb);
                next.push(a.lerp(b, t));
            }
        }
        pts = next;
    }
    if pts.len() < 3 {
        return;
    }
    let area: f64 = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    if area.abs() < 1e-9 {
        return;
    }
    if area < 0.0 {
        pts.reverse();
    }
    out.move_to(pts[0]);
    for &p in &pts[1..] {
        out.line_to(p);
    }
    out.close_path();
}

/// A uniform dashed or dotted border on a square box: the four sides, which
/// overlap in the corners, as one non-zero fill.
pub(in crate::paint) fn paint_square_uniform(
    painter: &mut dyn Painter,
    transform: Affine,
    color: AlphaColor<Srgb>,
    rect: Rect,
    width: f64,
    dash: Dash,
) {
    let edges = BoxEdges {
        rect,
        widths: [width; 4],
    };
    // A mark is at most six elements (a dot's move, four cubics and close),
    // and the marks are at least `2w` apart: reserve that, so building the
    // path does not reallocate as it grows.
    let marks = (2.0 * (rect.width() + rect.height()) / (2.0 * width)).ceil() as usize + 8;
    let mut path = BezPath::from_vec(Vec::with_capacity(marks.min(4096) * 6));
    for side in [Side::Top, Side::Right, Side::Bottom, Side::Left] {
        straight_side(&mut path, &edges, side, dash, &[]);
    }
    if !path.is_empty() {
        painter.fill_color(Fill::NonZero, transform, color, &path.into());
    }
}

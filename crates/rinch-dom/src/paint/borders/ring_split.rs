//! Splitting a rounded border's ring into its sides' regions.

use peniko::kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};

use super::bevel;
use crate::paint::radii::BorderRadii;

/// A crossing of a divider with an outline: (position along the divider,
/// the outline's segment, the segment's t).
type Crossing = (f64, usize, f64);

/// One convex outline (one closed subpath) prepared for [`split_ring`]: its
/// segments, and where the divider comes into it and leaves it.
struct Cut {
    segs: Vec<peniko::kurbo::PathSeg>,
    enter: Crossing,
    leave: Crossing,
}

impl Cut {
    /// `outline` crossed by the polyline `divider`, which starts outside (or
    /// on) it, comes in once and ends on its edge; `inside` says whether a
    /// point is in it. `None` when it does not cross twice.
    fn new(outline: &BezPath, divider: &[Point], inside: impl Fn(Point) -> bool) -> Option<Self> {
        use peniko::kurbo::{Line, PathSeg};
        let segs: Vec<PathSeg> = outline.segments().collect();
        let n = divider.len();
        if n < 2 {
            return None;
        }
        // The divider stays inside once in (the outline is convex and the
        // staircase monotone), so its first vertex inside is found by
        // bisection, and only the divider segments around it are tried
        // against the outline's curves, which take a cubic solve each. The
        // straight edges are cheap and tried against every segment (a
        // square inner corner can sit on the staircase).
        let (mut lo, mut hi) = (0, n - 1);
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if inside(divider[mid]) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let near = lo.saturating_sub(1)..=hi;
        let boxes: Vec<Rect> = segs
            .iter()
            .map(|s| s.bounding_box().inflate(1e-6, 1e-6))
            .collect();
        let (mut enter, mut leave): (Option<Crossing>, Option<Crossing>) = (None, None);
        for (i, w) in divider.windows(2).enumerate() {
            let line = Line::new(w[0], w[1]);
            let span = Rect::from_points(w[0], w[1]);
            for (j, seg) in segs.iter().enumerate() {
                let b = boxes[j];
                if span.x1 < b.x0 || span.x0 > b.x1 || span.y1 < b.y0 || span.y0 > b.y1 {
                    continue;
                }
                if !matches!(seg, PathSeg::Line(_)) && !near.contains(&i) {
                    continue;
                }
                for x in seg.intersect_line(line) {
                    let hit = (i as f64 + x.line_t, j, x.segment_t);
                    if enter.is_none_or(|e| hit.0 < e.0) {
                        enter = Some(hit);
                    }
                    if leave.is_none_or(|l| hit.0 > l.0) {
                        leave = Some(hit);
                    }
                }
            }
        }
        let (enter, leave) = (enter?, leave?);
        (leave.0 - enter.0 > 1e-9).then_some(Self { segs, enter, leave })
    }

    fn point(&self, (_, j, t): Crossing) -> Point {
        use peniko::kurbo::ParamCurve;
        self.segs[j].eval(t)
    }

    /// The outline forward from `from` to `to`, appended to `path` (which is
    /// at `from` already).
    fn walk(&self, from: Crossing, to: Crossing, path: &mut BezPath) {
        use peniko::kurbo::ParamCurve;
        let n = self.segs.len();
        let (mut j, mut t) = (from.1, from.2);
        for _ in 0..=n {
            if j == to.1 && to.2 >= t {
                path.push(self.segs[j].subsegment(t..to.2).as_path_el());
                return;
            }
            path.push(self.segs[j].subsegment(t..1.0).as_path_el());
            j = (j + 1) % n;
            t = 0.0;
        }
    }

    /// The outline backward from `from` to `to`, appended to `path` (which
    /// is at `from` already).
    fn walk_back(&self, from: Crossing, to: Crossing, path: &mut BezPath) {
        let mut forward = BezPath::new();
        forward.move_to(self.point(to));
        self.walk(to, from, &mut forward);
        // Reversed, it starts with a move to `from`, where `path` is.
        path.extend(
            forward
                .reverse_subpaths()
                .into_iter()
                .skip(1)
                .filter(|el| !matches!(el, peniko::kurbo::PathEl::ClosePath)),
        );
    }
}

/// A corner's piece of the ring, the convex `outline` less the convex
/// `hole` (each with its inside test), cut in two by the polyline `divider`
/// (a staircase from outside the outline, in through the ring, ending on the
/// edge the two share): the half holding `keep`, then the other. Each half
/// is one closed path of the outlines' own segments (curves split where the
/// divider crosses them) and the divider between the two outlines.
pub(super) fn split_ring(
    (outline, in_outline): (&BezPath, impl Fn(Point) -> bool),
    hole: Option<(&BezPath, impl Fn(Point) -> bool)>,
    divider: &[Point],
    keep: Point,
) -> Option<(BezPath, BezPath)> {
    let o = Cut::new(outline, divider, in_outline)?;
    let h = match hole {
        Some((hole, in_hole)) => Some(Cut::new(hole, divider, in_hole)?),
        None => None,
    };
    // The divider's points strictly between positions `a` and `b`.
    let between = |a: f64, b: f64| {
        divider
            .iter()
            .enumerate()
            .filter(move |&(i, _)| (i as f64) > a && (i as f64) < b)
            .map(|(_, &q)| q)
    };
    let mut first = BezPath::new();
    let mut second = BezPath::new();
    first.move_to(o.point(o.enter));
    o.walk(o.enter, o.leave, &mut first);
    second.move_to(o.point(o.leave));
    o.walk(o.leave, o.enter, &mut second);
    match &h {
        Some(h) => {
            // Back round the hole to where the divider came into it, then
            // out along the divider; the other half the other way.
            first.line_to(h.point(h.leave));
            h.walk_back(h.leave, h.enter, &mut first);
            for q in between(o.enter.0, h.enter.0)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                first.line_to(q);
            }
            for q in between(o.enter.0, h.enter.0) {
                second.line_to(q);
            }
            second.line_to(h.point(h.enter));
            h.walk_back(h.enter, h.leave, &mut second);
        }
        None => {
            for q in between(o.enter.0, o.leave.0)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                first.line_to(q);
            }
            for q in between(o.enter.0, o.leave.0) {
                second.line_to(q);
            }
        }
    }
    first.close_path();
    second.close_path();
    if first.winding(keep) != 0 {
        Some((first, second))
    } else {
        Some((second, first))
    }
}

/// [`side_quad`] with its two diagonals as staircases on the device grid
/// ([`stairs`]), so the parts of a box split each pixel on a diagonal
/// whole, as Blink's aliased side clips do (#2375). `transform` only
/// translates (its offset puts the staircase on the device grid).
pub(super) fn side_region(
    outer: Rect,
    side: bevel::Side,
    radii: BorderRadii,
    bw: f64,
    transform: Affine,
) -> BezPath {
    let [.., e, f] = transform.as_coeffs();
    let Rect { x0, y0, x1, y1 } = outer;
    let half = outer.width().min(outer.height()) / 2.0;
    // Each corner: the box's corner, the way in along its diagonal, and how
    // deep into it the ring can reach: past that the diagonal crosses no
    // ring pixel, and is drawn straight.
    let corner = |p: (f64, f64), dir: (f64, f64), r: Vec2| {
        let reach = (r.x.max(r.y).max(bw) + 2.0).min(half);
        (Point::new(p.0, p.1), Vec2::new(dir.0, dir.1), reach)
    };
    let tl = corner((x0, y0), (1.0, 1.0), radii.top_left);
    let tr = corner((x1, y0), (-1.0, 1.0), radii.top_right);
    let br = corner((x1, y1), (-1.0, -1.0), radii.bottom_right);
    let bl = corner((x0, y1), (1.0, -1.0), radii.bottom_left);
    // The side's corners in the order its outer edge runs.
    let (first, second) = match side {
        bevel::Side::Top => (tl, tr),
        bevel::Side::Right => (tr, br),
        bevel::Side::Bottom => (br, bl),
        bevel::Side::Left => (bl, tl),
    };
    let offset = Vec2::new(e, f);
    // A corner's diagonal from the box's corner to the middle of the box:
    // the staircase as deep as the ring reaches, then straight.
    let diagonal = |(p, dir, reach): (Point, Vec2, f64)| {
        let mut pts = stairs(p + offset, p + offset + dir * reach);
        for q in &mut pts {
            *q -= offset;
        }
        pts.push(p + dir * half);
        pts
    };
    let mut path = BezPath::new();
    path.move_to(first.0);
    // Out along the edge, in along the second corner's diagonal, back along
    // the first's.
    for q in diagonal(second) {
        path.line_to(q);
    }
    for q in diagonal(first).into_iter().rev() {
        path.line_to(q);
    }
    path.close_path();
    path
}

/// The 45° segment `p` to `q` (device px) as a staircase on the pixel grid:
/// on each pixel row it crosses, a vertical edge at the pixel boundary
/// nearest where the segment crosses the row's middle, a pixel whose centre
/// is on the segment going to the larger x. Two regions that share the
/// segment and both take this staircase split every pixel on it whole.
/// Starts at `p`, ends at `q`.
pub(super) fn stairs(p: Point, q: Point) -> Vec<Point> {
    let mut pts = vec![p];
    let (dy, dx) = (q.y - p.y, q.x - p.x);
    if dy == 0.0 {
        pts.push(q);
        return pts;
    }
    let (sy, slope) = (dy.signum(), dx / dy);
    let (lo, hi) = (p.y.min(q.y), p.y.max(q.y));
    let mut row = if sy > 0.0 {
        lo.floor()
    } else {
        hi.ceil() - 1.0
    };
    loop {
        let (r0, r1) = (row.max(lo), (row + 1.0).min(hi));
        if r1 > r0 {
            let mid = row + 0.5;
            let boundary = (p.x + slope * (mid - p.y) - 0.5).ceil();
            let (from, to) = if sy > 0.0 { (r0, r1) } else { (r1, r0) };
            pts.push(Point::new(boundary, from));
            pts.push(Point::new(boundary, to));
        }
        row += sy;
        if row + 1.0 <= lo || row >= hi {
            break;
        }
    }
    pts.push(q);
    pts
}

/// The part of a box that belongs to one side, for clipping a rounded
/// border's side: the outer edge and the 45° diagonals in from its corners,
/// which meet where the arc paths' halves do (a corner split at its middle).
pub(super) fn side_quad(outer: Rect, side: bevel::Side) -> BezPath {
    let Rect { x0, y0, x1, y1 } = outer;
    let d = outer.width().min(outer.height()) / 2.0;
    let pts = match side {
        bevel::Side::Top => [(x0, y0), (x1, y0), (x1 - d, y0 + d), (x0 + d, y0 + d)],
        bevel::Side::Right => [(x1, y0), (x1, y1), (x1 - d, y1 - d), (x1 - d, y0 + d)],
        bevel::Side::Bottom => [(x1, y1), (x0, y1), (x0 + d, y1 - d), (x1 - d, y1 - d)],
        bevel::Side::Left => [(x0, y1), (x0, y0), (x0 + d, y0 + d), (x0 + d, y1 - d)],
    };
    let mut path = BezPath::new();
    path.move_to(pts[0]);
    for p in &pts[1..] {
        path.line_to(*p);
    }
    path.close_path();
    path
}

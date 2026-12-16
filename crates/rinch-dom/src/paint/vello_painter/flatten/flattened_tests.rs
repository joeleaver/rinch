//! #2321: what `flattened` hands Vello in place of a curve.
use super::*;
use peniko::kurbo::{BezPath, Circle, Line, PathEl, Point, RoundedRect, Shape};

/// The vertices of a flattened path (it holds no curves).
fn vertices(p: &BezPath) -> Vec<Point> {
    p.elements()
        .iter()
        .filter_map(|e| match e {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
            PathEl::ClosePath => None,
            e => panic!("a curve survived: {e:?}"),
        })
        .collect()
}

/// The most any point of a chord between two vertices in `corner`
/// (consecutive in `pts`) strays from the circle of radius `r` about `c`,
/// either way.
fn worst_deviation(pts: &[Point], corner: impl Fn(Point) -> bool, c: Point, r: f64) -> f64 {
    pts.windows(2)
        .filter(|w| corner(w[0]) && corner(w[1]))
        .flat_map(|w| (0..=32).map(move |i| w[0].lerp(w[1], i as f64 / 32.0)))
        .map(|p| ((p - c).hypot() - r).abs())
        .fold(0.0, f64::max)
}

#[test]
fn a_rounded_corner_is_within_the_tolerance_in_device_px() {
    // A radius-8 corner under scale 1, 2 and 3 (and off the origin): no
    // point of the polygon strays more than the tolerance from the arc, in
    // device px, and the arc starts and ends on the straight edges.
    for s in [1.0, 2.0, 3.0] {
        let rr = RoundedRect::new(11.0, 7.0, 51.0, 37.0, 8.0);
        let p = flattened(Affine::scale(s), &PaintShape::RoundedRect(rr)).unwrap();
        let in_corner = |v: Point| v.x <= 19.0 && v.y <= 15.0;
        let all = vertices(&p);
        let corner = all.iter().filter(|v| in_corner(**v)).count();
        assert!(all.contains(&Point::new(11.0, 15.0)) && all.contains(&Point::new(19.0, 7.0)));
        let c = Point::new(19.0, 15.0);
        let dev = worst_deviation(&all, in_corner, c, 8.0) * s;
        assert!(dev <= CURVE_TOLERANCE * 1.001, "{s}x: {dev} device px off");
        // And not far finer than asked (each chord costs encoding).
        assert!(dev >= CURVE_TOLERANCE * 0.4, "{s}x: {dev} (over-flattened)");
        assert!(corner >= 4, "{s}x: {corner} vertices");
    }
}

#[test]
fn a_curved_path_is_within_the_tolerance() {
    // A circle as a path of cubics (kurbo's), flattened by kurbo.
    let circle = Circle::new((20.0, 20.0), 8.0);
    let p = PaintShape::BezPath(circle.to_path(1e-6));
    let all = vertices(&flattened(Affine::scale(2.0), &p).unwrap());
    let dev = worst_deviation(&all, |_| true, circle.center, 8.0) * 2.0;
    assert!(dev <= CURVE_TOLERANCE * 1.01, "{dev}");
}

#[test]
fn a_rotated_or_stretched_transform_divides_by_its_largest_stretch() {
    // scale(1, 4) stretches y fourfold; a 45deg rotation stretches by 1.
    let c = Circle::new((0.0, 0.0), 5.0);
    let n = |t: Affine| vertices(&flattened(t, &PaintShape::Circle(c)).unwrap()).len();
    assert_eq!(
        n(Affine::rotate(std::f64::consts::FRAC_PI_4)),
        n(Affine::IDENTITY)
    );
    assert_eq!(
        n(Affine::scale_non_uniform(1.0, 4.0)),
        n(Affine::scale(4.0))
    );
    assert!(n(Affine::scale(4.0)) > n(Affine::IDENTITY));
}

#[test]
fn shapes_with_no_curves_are_left_alone() {
    let t = Affine::scale(2.0);
    let r = Rect::new(0.0, 0.0, 10.0, 10.0);
    assert!(flattened(t, &PaintShape::Rect(r)).is_none());
    assert!(flattened(t, &PaintShape::Line(Line::new((0.0, 0.0), (5.0, 5.0)))).is_none());
    assert!(flattened(t, &PaintShape::RoundedRect(RoundedRect::from_rect(r, 0.0))).is_none());
    assert!(flattened(t, &PaintShape::BezPath(r.to_path(0.1))).is_none());
    // A collapsed transform draws nothing either way.
    let curved = PaintShape::RoundedRect(RoundedRect::from_rect(r, 3.0));
    assert!(flattened(Affine::scale(0.0), &curved).is_none());
    assert!(flattened(t, &curved).is_some());
}

#[test]
fn a_path_keeps_its_subpaths_and_its_lines() {
    // Two subpaths, one a curve and one already lines: both survive, the
    // line's points exactly.
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.quad_to((10.0, 0.0), (10.0, 10.0));
    p.close_path();
    p.move_to((20.0, 0.0));
    p.line_to((30.0, 0.0));
    p.line_to((30.0, 7.0));
    p.close_path();
    let f = flattened(Affine::IDENTITY, &PaintShape::BezPath(p.clone())).unwrap();
    let moves = f
        .elements()
        .iter()
        .filter(|e| matches!(e, PathEl::MoveTo(_)))
        .count();
    assert_eq!(moves, 2);
    let v = vertices(&f);
    assert!(v.ends_with(&[
        Point::new(20.0, 0.0),
        Point::new(30.0, 0.0),
        Point::new(30.0, 7.0)
    ]));
    assert!(
        (f.area() - p.area()).abs() < 0.5,
        "{} vs {}",
        f.area(),
        p.area()
    );
}

/// The signed area of a polygon given by its vertices (y down: positive
/// is clockwise on screen).
fn signed_area(v: &[Point]) -> f64 {
    v.iter()
        .zip(v.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f64>()
        / 2.0
}

fn move_tos(p: &BezPath) -> Vec<Point> {
    p.elements()
        .iter()
        .filter_map(|e| match e {
            PathEl::MoveTo(p) => Some(*p),
            _ => None,
        })
        .collect()
}

#[test]
fn a_rounded_rect_runs_as_kurbos_does() {
    // Same start, same direction, same corner order: a dash pattern
    // stroked along either has the same phase (review of #2380: starting
    // at the top edge moved every dash by a quarter arc).
    let rr = RoundedRect::new(11.0, 7.0, 51.0, 37.0, (7.0, 3.0, 11.0, 6.0));
    let ours = flattened(Affine::IDENTITY, &PaintShape::RoundedRect(rr)).unwrap();
    let kurbo = rr.to_path(1e-6);
    let ends =
        |p: &BezPath| -> Vec<Point> { p.elements().iter().filter_map(|e| e.end_point()).collect() };
    let (ov, kv) = (ends(&ours), ends(&kurbo));
    assert_eq!(ov[0], kv[0], "first point");
    assert_eq!(ov[0], Point::new(11.0, 14.0));
    // Every point of kurbo's path on the rect's edges (where its arcs
    // start and end) is one of ours, in order.
    let on_edge = |p: &&Point| p.x == 11.0 || p.x == 51.0 || p.y == 7.0 || p.y == 37.0;
    let mut it = ov.iter();
    for k in kv.iter().filter(on_edge) {
        assert!(it.any(|o| (*o - *k).hypot() < 1e-9), "{k:?} out of order");
    }
    assert!(signed_area(&vertices(&ours)) > 0.0);
    // And the dashes land where kurbo's do, to within the tolerance.
    let dashes = |p: &BezPath| {
        move_tos(&peniko::kurbo::dash(p.elements().iter().copied(), 0.0, &[3.0, 2.0]).collect())
    };
    let (od, kd) = (dashes(&ours), dashes(&kurbo));
    assert_eq!(od.len(), kd.len());
    for (o, k) in od.iter().zip(&kd) {
        assert!((*o - *k).hypot() < 0.1, "dash at {o:?}, kurbo's at {k:?}");
    }
}

#[test]
fn a_flattened_path_keeps_its_start_and_winding() {
    // A path of general cubics and a quad (Wang's steps), and the same
    // reversed: the first point, every subpath's start and the sign of
    // the area are kept (#2371's dashed borders root their own paths).
    let mut p = BezPath::new();
    p.move_to((3.0, 20.0));
    p.curve_to((3.0, 4.0), (30.0, 9.0), (40.0, 2.0));
    p.quad_to((60.0, 20.0), (40.0, 30.0));
    p.curve_to((20.0, 40.0), (10.0, 35.0), (3.0, 20.0));
    p.close_path();
    for path in [p.clone(), p.reverse_subpaths()] {
        let f = flattened(Affine::scale(2.0), &PaintShape::BezPath(path.clone())).unwrap();
        assert_eq!(f.elements()[0], path.elements()[0]);
        assert_eq!(move_tos(&f), move_tos(&path));
        // Chords inside a convex curve lose at most the tolerance (in
        // local px: half the device tolerance at scale 2) along its length.
        let (a, b) = (signed_area(&vertices(&f)), path.area());
        let most = CURVE_TOLERANCE / 2.0 * path.perimeter(1e-6);
        assert!(
            a.signum() == b.signum() && (a - b).abs() < most,
            "{a} vs {b} (at most {most} apart)"
        );
    }
    // Wang's steps are within the tolerance of the curve.
    let c = peniko::kurbo::CubicBez::new((3.0, 20.0), (3.0, 4.0), (30.0, 9.0), (40.0, 2.0));
    let mut one = BezPath::new();
    one.move_to(c.p0);
    one.curve_to(c.p1, c.p2, c.p3);
    let f = vertices(&flattened(Affine::IDENTITY, &PaintShape::BezPath(one)).unwrap());
    use peniko::kurbo::{ParamCurve, ParamCurveNearest};
    for i in 0..=200 {
        let q = c.eval(i as f64 / 200.0);
        let d = f
            .windows(2)
            .map(|w| Line::new(w[0], w[1]).nearest(q, 1e-9).distance_sq.sqrt())
            .fold(f64::INFINITY, f64::min);
        assert!(
            d <= CURVE_TOLERANCE * 1.001,
            "{d} at t = {}",
            i as f64 / 200.0
        );
    }
}

#[test]
fn a_rings_arcs_are_drawn_as_circular_polygons() {
    // A solid rounded border's ring: kurbo's rounded rect with the
    // inner one wound against it. Both outlines' arcs are recognised as
    // circular (vertices a good part of the tolerance outside the
    // circle, as `ArcPolygon` puts them; kurbo's cubic is only 0.03% of
    // the radius out, which is where Wang's steps would put them),
    // within the tolerance, and the ring keeps both subpaths' starts and
    // their directions.
    let outer = RoundedRect::new(10.0, 10.0, 60.0, 40.0, 6.0).to_path(0.1);
    let inner = RoundedRect::new(11.0, 11.0, 59.0, 39.0, 5.0).to_path(0.1);
    let mut ring = outer.clone();
    ring.extend(inner.reverse_subpaths());
    let f = flattened(Affine::IDENTITY, &PaintShape::BezPath(ring.clone())).unwrap();
    assert_eq!(move_tos(&f), move_tos(&ring));
    assert!(
        (f.area() - ring.area()).abs() < 0.2,
        "{} vs {}",
        f.area(),
        ring.area()
    );
    let c = Point::new(16.0, 16.0);
    let v = vertices(&f);
    let outside = v
        .iter()
        .filter(|v| v.x < 16.0 && v.y < 16.0 && (**v - c).hypot() > 6.0 + CURVE_TOLERANCE / 4.0)
        .count();
    assert!(outside > 0, "not drawn as an ArcPolygon");
    let corner = |v: Point| v.x <= 16.0 && v.y <= 16.0 && (v - c).hypot() > 5.5;
    let dev = worst_deviation(&v, corner, c, 6.0);
    assert!(dev <= CURVE_TOLERANCE * 1.01, "{dev}");
}

/// The most any vertex or chord middle of `poly` is from the curve `c`
/// (measured to a fine polyline of it).
fn off_curve(poly: &[Point], c: peniko::kurbo::CubicBez) -> f64 {
    use peniko::kurbo::{ParamCurve, ParamCurveNearest};
    let fine: Vec<Point> = (0..=4000).map(|i| c.eval(i as f64 / 4000.0)).collect();
    let dist = |q: Point| {
        fine.windows(2)
            .map(|w| Line::new(w[0], w[1]).nearest(q, 1e-12).distance_sq)
            .fold(f64::INFINITY, f64::min)
            .sqrt()
    };
    poly.iter()
        .copied()
        .chain(poly.windows(2).map(|w| w[0].midpoint(w[1])))
        .map(dist)
        .fold(0.0, f64::max)
}

#[test]
fn a_cubic_past_a_quarter_turn_follows_the_cubic() {
    // A single cubic built as the circle's own for 100, 180 and 200
    // degrees (both ways round, at several rotations and radii) is not
    // taken for an arc: past a quarter turn one cubic is no circle, and
    // past a half turn the ends' angle names the other way round (review
    // of #2380: 200 degrees was drawn as its 160-degree complement).
    // Its lines stay within the tolerance of the cubic itself.
    for deg in [100.0f64, 180.0, 200.0] {
        for turn in [1.0, -1.0] {
            for rot in (0..12).map(|i| i as f64 * 30.0 + 10.0) {
                for r in [5.0, 20.0, 100.0] {
                    let sweep = deg.to_radians() * turn;
                    let (a0, a1) = (rot.to_radians(), rot.to_radians() + sweep);
                    let k = 4.0 / 3.0 * (sweep / 4.0).tan() * r;
                    let c = Point::new(50.0, 50.0);
                    let at = |a: f64| c + Vec2::new(a.cos(), a.sin()) * r;
                    let tan = |a: f64| Vec2::new(-a.sin(), a.cos());
                    let cubic = peniko::kurbo::CubicBez::new(
                        at(a0),
                        at(a0) + tan(a0) * k,
                        at(a1) - tan(a1) * k,
                        at(a1),
                    );
                    assert!(
                        circular_arc(cubic.p0, cubic.p1, cubic.p2, cubic.p3, CURVE_TOLERANCE)
                            .is_none(),
                        "{deg} deg ({turn}) at {rot}, r {r}: taken for an arc"
                    );
                    let mut p = BezPath::new();
                    p.move_to(cubic.p0);
                    p.curve_to(cubic.p1, cubic.p2, cubic.p3);
                    let v =
                        vertices(&flattened(Affine::IDENTITY, &PaintShape::BezPath(p)).unwrap());
                    let off = off_curve(&v, cubic);
                    assert!(
                        off <= CURVE_TOLERANCE * 1.05,
                        "{deg} deg ({turn}) at {rot}, r {r}: {off} px off the cubic"
                    );
                }
            }
        }
    }
}

#[test]
fn a_large_near_arc_follows_the_cubic() {
    // An SVG quarter arc whose arms are 0.1% long, at radii 300 and
    // 1000: within a thousandth of the radius of a circle's, but drawn
    // as the circle it would be 0.13-0.45 px off the cubic. It goes
    // through Wang's steps instead. kurbo's own quarter arc, at those
    // radii and both ways round, is still recognised.
    for r in [300.0, 1000.0] {
        let k = 4.0 / 3.0 * std::f64::consts::FRAC_PI_8.tan() * r;
        let (p0, p3) = (Point::new(0.0, r), Point::new(r, 0.0));
        let exact = (p0, p0 + Vec2::new(0.0, -k), p3 + Vec2::new(-k, 0.0), p3);
        assert!(circular_arc(exact.0, exact.1, exact.2, exact.3, CURVE_TOLERANCE).is_some());
        assert!(circular_arc(exact.3, exact.2, exact.1, exact.0, CURVE_TOLERANCE).is_some());
        let k = k * 1.001;
        let near =
            peniko::kurbo::CubicBez::new(p0, p0 + Vec2::new(0.0, -k), p3 + Vec2::new(-k, 0.0), p3);
        assert!(circular_arc(near.p0, near.p1, near.p2, near.p3, CURVE_TOLERANCE).is_none());
        let mut p = BezPath::new();
        p.move_to(near.p0);
        p.curve_to(near.p1, near.p2, near.p3);
        let v = vertices(&flattened(Affine::IDENTITY, &PaintShape::BezPath(p)).unwrap());
        let off = off_curve(&v, near);
        assert!(
            off <= CURVE_TOLERANCE * 1.05,
            "r {r}: {off} px off the cubic"
        );
    }
    // And a rounded rect's kurbo path (both of a ring's windings) still
    // is, at any radius: see `a_rings_arcs_are_drawn_as_circular_polygons`.
    let big = RoundedRect::new(0.0, 0.0, 2000.0, 2000.0, 900.0).to_path(0.1);
    let PathEl::CurveTo(p1, p2, p3) = big.elements()[1] else {
        panic!("{:?}", big.elements()[1]);
    };
    let PathEl::MoveTo(p0) = big.elements()[0] else {
        panic!()
    };
    assert!(circular_arc(p0, p1, p2, p3, CURVE_TOLERANCE).is_some());
}

#[test]
fn a_curve_after_a_close_starts_where_the_subpath_did() {
    // `ClosePath` returns to the subpath's start; a curve after it with
    // no `MoveTo` starts there (not at the last point before the close).
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((30.0, 0.0));
    p.line_to((30.0, 20.0));
    p.close_path();
    p.quad_to((40.0, 40.0), (10.0, 30.0));
    let v = vertices(&flattened(Affine::IDENTITY, &PaintShape::BezPath(p)).unwrap());
    let quad = peniko::kurbo::QuadBez::new((0.0, 0.0), (40.0, 40.0), (10.0, 30.0)).raise();
    // The vertices after the close (the quad's), with its start.
    let after: Vec<Point> = std::iter::once(Point::ZERO)
        .chain(v[3..].iter().copied())
        .collect();
    let off = off_curve(&after, quad);
    assert!(off <= CURVE_TOLERANCE * 1.05, "{off} px off the quad");
}

//! A computed `d` (#3308): Stylo's own path value, which interpolates, and
//! the outline the painters draw, built from it once.
//!
//! `d` interpolates as browsers do it (SVG 2 §9.3.2, Stylo's `Animate for
//! SVGPathData`): both paths are made absolute, and when their command lists
//! then match command for command (the same length, each pair the same
//! command, an arc's flags by their own rule) every number interpolates;
//! otherwise the value is discrete and flips half-way.

use peniko::kurbo::{Arc as KurboArc, BezPath, Point, SvgArc, Vec2};
use std::sync::Arc;
use style::values::animated::{Animate, Procedure};
use style::values::generics::Optional;
use style::values::generics::basic_shape::{ArcSize, ArcSweep, GenericShapeCommand};
use style::values::specified::svg_path::{CoordPair, SVGPathData};

/// A computed `d` that is a path (`none` is `None` where this is held).
#[derive(Debug, Clone)]
pub struct SvgPath {
    /// The path as Stylo computed it (as written, relative commands kept).
    data: SVGPathData,
    /// The outline the painters draw, in user units.
    outline: Arc<BezPath>,
}

impl PartialEq for SvgPath {
    /// The same path data: the outline is a function of it.
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
    }
}

impl SvgPath {
    /// `data`, with the outline built from it.
    pub(crate) fn new(data: SVGPathData) -> Self {
        let outline = Arc::new(outline(&data));
        Self { data, outline }
    }

    /// The outline the painters draw.
    pub fn outline(&self) -> &BezPath {
        &self.outline
    }

    /// The value as CSS spells it: `path("M 0 5 H 10")`, the commands as
    /// written (relative ones kept).
    pub fn to_css(&self) -> String {
        let mut css = String::from("path(");
        self.data
            .to_css(&mut style_traits::CssWriter::new(&mut css), true)
            .expect("writing into a String cannot fail");
        css.push(')');
        css
    }

    /// The path at progress `t` from `self` to `to`, when the two have the
    /// same commands once made absolute; `None` when they do not, and the
    /// value is discrete.
    pub fn interpolate(&self, to: &SvgPath, t: f32) -> Option<SvgPath> {
        let data = self
            .data
            .animate(&to.data, Procedure::Interpolate { progress: t as f64 })
            .ok()?;
        Some(Self::new(data))
    }
}

/// `data` as a kurbo path. Stylo makes every command absolute and reduces
/// the set to move, line, cubic, arc and close (a quadratic is its exact
/// cubic, `H`/`V` lines, the smooth forms their reflected control points);
/// an arc is cut into cubics at the tolerance `BezPath::from_svg` uses, and
/// one with coincident ends or a zero radius is a line, as SVG says.
fn outline(data: &SVGPathData) -> BezPath {
    use GenericShapeCommand as C;
    let point = |p: CoordPair| Point::new(p.x as f64, p.y as f64);
    let mut path = BezPath::new();
    let mut current = Point::ZERO;
    for command in data.normalize(true).commands() {
        match *command {
            C::Move { point: p } => {
                current = point(p.into());
                path.move_to(current);
            }
            C::Line { point: p } => {
                current = point(p.into());
                path.line_to(current);
            }
            C::CubicCurve {
                point: p,
                control1,
                control2,
            } => {
                current = point(p.into());
                path.curve_to(point(control1.into()), point(control2.into()), current);
            }
            C::Arc {
                point: p,
                radii,
                arc_sweep,
                arc_size,
                rotate,
            } => {
                let to = point(p.into());
                let rx = radii.rx as f64;
                let ry = match radii.ry {
                    Optional::Some(ry) => ry as f64,
                    Optional::None => rx,
                };
                let arc = SvgArc {
                    from: current,
                    to,
                    radii: Vec2::new(rx, ry),
                    x_rotation: (rotate as f64).to_radians(),
                    large_arc: arc_size == ArcSize::Large,
                    sweep: arc_sweep == ArcSweep::Cw,
                };
                match KurboArc::from_svg_arc(&arc) {
                    Some(arc) => arc.to_cubic_beziers(0.1, |p1, p2, p3| path.curve_to(p1, p2, p3)),
                    None => path.line_to(to),
                }
                current = to;
            }
            C::Close => {
                path.close_path();
                // The pen returns to the subpath's start.
                if let Some(start) = subpath_start(&path) {
                    current = start;
                }
            }
            // `normalize(true)` emits none of these.
            C::HLine { .. }
            | C::VLine { .. }
            | C::QuadCurve { .. }
            | C::SmoothCubic { .. }
            | C::SmoothQuad { .. } => {}
        }
    }
    path
}

/// Where the last subpath of `path` started.
fn subpath_start(path: &BezPath) -> Option<Point> {
    path.elements().iter().rev().find_map(|el| match el {
        peniko::kurbo::PathEl::MoveTo(p) => Some(*p),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(d: &str) -> SvgPath {
        let (data, ok) = SVGPathData::parse_bytes(d.as_bytes());
        assert!(ok, "{d}");
        SvgPath::new(data)
    }

    #[test]
    fn relative_and_absolute_commands_draw_the_same_outline() {
        let a = path("M10 10 L20 10 L20 20 Z");
        let b = path("m10 10 h10 v10 z");
        assert_eq!(a.outline().elements(), b.outline().elements());
    }

    #[test]
    fn an_arc_matches_kurbos_own_svg_reading() {
        let d = "M10 50 A40 40 0 0 1 90 50 a20 10 30 1 0 -20 0";
        let ours = path(d);
        let kurbo = BezPath::from_svg(d).unwrap();
        assert_eq!(ours.outline().elements(), kurbo.elements());
    }

    #[test]
    fn same_commands_interpolate_number_by_number() {
        let a = path("M0 0 L10 0");
        let b = path("m0 20 l30 0");
        let mid = a.interpolate(&b, 0.5).unwrap();
        assert_eq!(mid, path("M0 10 L20 10"));
    }

    #[test]
    fn different_commands_do_not_interpolate() {
        assert!(
            path("M0 0 L10 0")
                .interpolate(&path("M0 0 C1 1 2 2 10 0"), 0.5)
                .is_none()
        );
        assert!(
            path("M0 0 L10 0")
                .interpolate(&path("M0 0 L10 0 L5 5"), 0.5)
                .is_none()
        );
    }
}

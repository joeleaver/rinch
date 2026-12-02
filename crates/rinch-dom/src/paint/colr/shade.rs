//! The gradients of a COLR paint graph, shaded per pixel (#3151).
//!
//! Written here rather than taken from tiny-skia's shaders, because the COLR
//! spec asks for two things those shaders do not do:
//!
//! - **Premultiplied interpolation** (CPAL, "Interpolation of colors"): the
//!   colour line is interpolated with alpha multiplied into each channel.
//!   tiny-skia interpolates straight colour and premultiplies afterwards, as
//!   Skia's default does, which differs wherever two stops' alphas differ.
//! - **Negative radii** (COLR, radial gradients): skrifa's stop normalisation
//!   can move a circle's radius below zero, and the spec's algorithm paints
//!   only where the interpolated radius is not negative (zero included, as
//!   Skia's two-point conical draws it). tiny-skia refuses a negative radius
//!   outright.
//!
//! Colours are interpolated in sRGB, not linear light: the spec asks for
//! linear light, but Vello (whose `peniko` gradients default to premultiplied
//! sRGB) and Chrome interpolate the encoded values, and the two painters
//! should draw one glyph the same. [`ColorLine::at`] is the one place that
//! choice lives.

use skrifa::color::{ColorStop, Extend};
use skrifa::raw::types::Point;

/// A premultiplied colour, channels in `0.0..=1.0`, alpha last.
pub(super) type Premul = [f32; 4];

/// A colour line: stops sorted by offset (skrifa sorts and normalises them
/// to `0..=1`) and what lies outside them.
pub(super) struct ColorLine {
    stops: Vec<(f32, Premul)>,
    extend: Extend,
}

impl ColorLine {
    /// The colour line of `stops`, each resolved to a premultiplied colour
    /// by `colour` (palette index, stop alpha).
    pub(super) fn new(
        stops: &[ColorStop],
        extend: Extend,
        mut colour: impl FnMut(u16, f32) -> Premul,
    ) -> Option<Self> {
        if stops.is_empty() {
            return None;
        }
        Some(Self {
            stops: stops
                .iter()
                .map(|s| (s.offset, colour(s.palette_index, s.alpha)))
                .collect(),
            extend,
        })
    }

    /// The colour at `t` on the line, after the extend mode. Total: a `t`
    /// with no place on the line (NaN, or an infinity under `repeat` or
    /// `reflect`, which have no colour at infinity) is transparent, and so
    /// is any lookup the stops cannot answer, so no font's numbers reach a
    /// panic or a NaN pixel.
    pub(super) fn at(&self, t: f32) -> Premul {
        const NONE: Premul = [0.0; 4];
        let t = match self.extend {
            Extend::Repeat => t - t.floor(),
            Extend::Reflect => {
                let m = t.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
            // `Unknown` is read as `Pad`, as skrifa and Vello read it.
            Extend::Pad | Extend::Unknown => t,
        };
        if t.is_nan() {
            return NONE;
        }
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return NONE;
        };
        if t <= first.0 {
            return first.1;
        }
        if t >= last.0 {
            return last.1;
        }
        // The first stop past `t`: of several stops at one offset, the last
        // is the colour from that offset on (a hard stop).
        let hi = self.stops.partition_point(|s| s.0 <= t);
        let (Some(&(o0, c0)), Some(&(o1, c1))) =
            (self.stops.get(hi.wrapping_sub(1)), self.stops.get(hi))
        else {
            return NONE;
        };
        let f = ((t - o0) / (o1 - o0)).clamp(0.0, 1.0);
        if f.is_nan() {
            return NONE;
        }
        std::array::from_fn(|i| c0[i] + (c1[i] - c0[i]) * f)
    }
}

/// Where on a gradient's colour line a point (in the gradient's own space)
/// falls.
pub(super) enum Geometry {
    Linear {
        p0: (f64, f64),
        /// `p1 - p0` over its squared length.
        d: (f64, f64),
    },
    Radial {
        c0: (f64, f64),
        cd: (f64, f64),
        r0: f64,
        dr: f64,
        /// `cd · cd - dr²`, the quadratic's leading coefficient.
        a: f64,
    },
    Sweep {
        c: (f64, f64),
        start: f64,
        end: f64,
    },
}

impl Geometry {
    /// A linear gradient from `p0` to `p1` (skrifa has projected the third
    /// point already). `None` when the points coincide: the spec calls the
    /// gradient ill-formed and it is not rendered (that is also what a `p2`
    /// on the line `p0 p1` comes to after the projection).
    pub(super) fn linear(p0: Point<f32>, p1: Point<f32>) -> Option<Self> {
        let (dx, dy) = ((p1.x - p0.x) as f64, (p1.y - p0.y) as f64);
        let len2 = dx * dx + dy * dy;
        if !(len2.is_finite() && len2 > DEGENERATE) {
            return None;
        }
        Some(Self::Linear {
            p0: (p0.x as f64, p0.y as f64),
            d: (dx / len2, dy / len2),
        })
    }

    /// A two-point radial gradient. `None` when the circles are the same
    /// one, which the spec paints nothing for.
    pub(super) fn radial(c0: Point<f32>, r0: f32, c1: Point<f32>, r1: f32) -> Option<Self> {
        let cd = ((c1.x - c0.x) as f64, (c1.y - c0.y) as f64);
        let dr = (r1 - r0) as f64;
        if cd.0 * cd.0 + cd.1 * cd.1 <= DEGENERATE && dr.abs() <= DEGENERATE.sqrt() {
            return None;
        }
        Some(Self::Radial {
            c0: (c0.x as f64, c0.y as f64),
            cd,
            r0: r0 as f64,
            dr,
            a: cd.0 * cd.0 + cd.1 * cd.1 - dr * dr,
        })
    }

    /// A sweep gradient about `c`. skrifa hands the angles over in degrees
    /// *clockwise* (swapped from the font's counter-clockwise ones), with
    /// `start <= end`, for a canvas whose y points down; here the space is
    /// the font's, y up, so the angle is measured from `-y`.
    pub(super) fn sweep(c: Point<f32>, start: f32, end: f32) -> Self {
        Self::Sweep {
            c: (c.x as f64, c.y as f64),
            start: start as f64,
            end: end as f64,
        }
    }

    /// The position on the colour line of the point `(x, y)`, or `None`
    /// where the gradient paints nothing there.
    pub(super) fn t(&self, x: f64, y: f64) -> Option<f32> {
        match *self {
            Self::Linear { p0, d } => Some(((x - p0.0) * d.0 + (y - p0.1) * d.1) as f32),
            Self::Radial { c0, cd, r0, dr, a } => radial_t(x - c0.0, y - c0.1, cd, r0, dr, a),
            Self::Sweep { c, start, end } => {
                // Angles at or past 360 degrees are not sampled: the angle is
                // always in `0..360`.
                let angle = (-(y - c.1)).atan2(x - c.0).to_degrees().rem_euclid(360.0);
                let span = end - start;
                Some(if span.abs() <= f64::EPSILON {
                    // Start and end coincide (skrifa passes this on for
                    // `pad` only): the first colour before the angle, the
                    // last from it on.
                    if angle < start { -1.0 } else { 1.0 }
                } else {
                    ((angle - start) / span) as f32
                })
            }
        }
    }
}

/// A squared length below which two points are one (font units, so a
/// thousandth of a unit apart).
const DEGENERATE: f64 = 1e-6;

/// The radial gradient's position for the point `pd` from the first centre,
/// as the spec draws it: of the circles through the point, the one with the
/// largest `t` whose radius `r0 + t * dr` is not negative.
fn radial_t(px: f64, py: f64, cd: (f64, f64), r0: f64, dr: f64, a: f64) -> Option<f32> {
    // |pd - t cd|² = (r0 + t dr)², as a t² - 2 b t + c = 0.
    let b = px * cd.0 + py * cd.1 + r0 * dr;
    let c = px * px + py * py - r0 * r0;
    let radius = |t: f64| r0 + t * dr;
    if a.abs() < 1e-9 * (cd.0 * cd.0 + cd.1 * cd.1 + dr * dr).max(1.0) {
        // One circle through the point (the circles touch): linear in t.
        if b == 0.0 {
            return None;
        }
        let t = c / (2.0 * b);
        return (radius(t) >= 0.0).then_some(t as f32);
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let (t1, t2) = ((b + root) / a, (b - root) / a);
    let (hi, lo) = if t1 >= t2 { (t1, t2) } else { (t2, t1) };
    if radius(hi) >= 0.0 {
        Some(hi as f32)
    } else if radius(lo) >= 0.0 {
        Some(lo as f32)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(offset: f32, palette_index: u16) -> ColorStop {
        ColorStop {
            offset,
            palette_index,
            alpha: 1.0,
        }
    }

    fn two(extend: Extend) -> ColorLine {
        // Index 0 opaque red, 1 transparent blue.
        ColorLine::new(&[stop(0.0, 0), stop(1.0, 1)], extend, |i, _| {
            if i == 0 {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            }
        })
        .unwrap()
    }

    /// Premultiplied: half way from opaque red to transparent blue is red at
    /// half alpha, with no blue in it (straight interpolation would give
    /// a purple, (0.5, 0, 0.5) at alpha 0.5).
    #[test]
    fn the_colour_line_interpolates_premultiplied() {
        assert_eq!(two(Extend::Pad).at(0.5), [0.5, 0.0, 0.0, 0.5]);
    }

    #[test]
    fn extend_modes() {
        let pad = two(Extend::Pad);
        assert_eq!(pad.at(-3.0), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(pad.at(7.0), [0.0; 4]);
        let repeat = two(Extend::Repeat);
        assert_eq!(repeat.at(1.25), two(Extend::Pad).at(0.25));
        assert_eq!(repeat.at(-0.75), two(Extend::Pad).at(0.25));
        let reflect = two(Extend::Reflect);
        assert_eq!(reflect.at(1.25), two(Extend::Pad).at(0.75));
        assert_eq!(reflect.at(-0.25), two(Extend::Pad).at(0.25));
    }

    /// A `t` with no place on the line is transparent, never a panic or a
    /// NaN channel: NaN under every mode, an infinity under `repeat` and
    /// `reflect` (pad keeps its end colours there).
    #[test]
    fn the_colour_line_is_total() {
        for extend in [Extend::Pad, Extend::Repeat, Extend::Reflect] {
            assert_eq!(two(extend).at(f32::NAN), [0.0; 4], "{extend:?}");
        }
        for extend in [Extend::Repeat, Extend::Reflect] {
            assert_eq!(two(extend).at(f32::INFINITY), [0.0; 4], "{extend:?}");
            assert_eq!(two(extend).at(f32::NEG_INFINITY), [0.0; 4], "{extend:?}");
        }
        assert_eq!(two(Extend::Pad).at(f32::NEG_INFINITY), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(two(Extend::Pad).at(f32::INFINITY), [0.0; 4]);
        // A stop offset that is NaN (skrifa normalises them; a lookup must
        // still not index out of the stops).
        let odd = ColorLine::new(&[stop(f32::NAN, 0), stop(1.0, 1)], Extend::Pad, |_, _| {
            [1.0; 4]
        })
        .unwrap();
        for t in [-1.0, 0.0, 0.5, 2.0] {
            assert!(odd.at(t).iter().all(|c| c.is_finite()), "{t}");
        }
    }

    /// Two stops at one offset: the later one from that offset on.
    #[test]
    fn a_hard_stop_takes_the_later_colour() {
        let line = ColorLine::new(
            &[stop(0.0, 0), stop(0.5, 0), stop(0.5, 1), stop(1.0, 1)],
            Extend::Pad,
            |i, _| [i as f32, 0.0, 0.0, 1.0],
        )
        .unwrap();
        assert_eq!(line.at(0.49)[0], 0.0);
        assert_eq!(line.at(0.5)[0], 1.0);
    }

    fn pt(x: f32, y: f32) -> Point<f32> {
        Point::new(x, y)
    }

    #[test]
    fn coincident_linear_points_and_equal_circles_draw_nothing() {
        assert!(Geometry::linear(pt(5.0, 5.0), pt(5.0, 5.0)).is_none());
        assert!(Geometry::radial(pt(1.0, 1.0), 3.0, pt(1.0, 1.0), 3.0).is_none());
    }

    /// Concentric circles from radius 0 to 10: `t` is the distance over 10.
    #[test]
    fn concentric_radial() {
        let g = Geometry::radial(pt(0.0, 0.0), 0.0, pt(0.0, 0.0), 10.0).unwrap();
        assert!((g.t(3.0, 4.0).unwrap() - 0.5).abs() < 1e-6);
        assert!((g.t(0.0, -20.0).unwrap() - 2.0).abs() < 1e-6);
        // The centre itself is the circle of radius 0: painted, at `t = 0`
        // (the spec and Skia paint a radius of zero; only negative is out).
        assert_eq!(g.t(0.0, 0.0), Some(0.0));
    }

    /// A negative start radius (skrifa's normalisation of stops before 0):
    /// the cone where the radius is not positive paints nothing, and the
    /// rest keeps its `t`. Radius `-10 + 20 t` from the centre: zero at
    /// `t = 0.5`, so a point at distance 5 is `t = 0.75` (the larger root
    /// whose radius, 5, is positive), never the negative-radius one.
    #[test]
    fn a_negative_radius_is_not_painted() {
        let g = Geometry::radial(pt(0.0, 0.0), -10.0, pt(0.0, 0.0), 10.0).unwrap();
        let t = g.t(5.0, 0.0).unwrap();
        assert!((t - 0.75).abs() < 1e-6, "{t}");
        // Both radii negative, growing: the line goes on past `t = 1` (the
        // spec draws every `t` whose radius is positive), so radius `-10 +
        // 5 t` reaches a point at distance 1 at `t = 2.2`, and nothing
        // reaches it at a negative radius.
        let past = Geometry::radial(pt(0.0, 0.0), -10.0, pt(0.0, 0.0), -5.0).unwrap();
        assert!((past.t(1.0, 0.0).unwrap() - 2.2).abs() < 1e-6);
        // Shrinking into negative radii (`10 - 20 t`): a point at distance
        // 11 is on the circles at `t = 1.05` (radius -11, not drawn) and
        // `t = -0.05` (radius 11): the larger `t` loses to its sign.
        let shrinking = Geometry::radial(pt(0.0, 0.0), 10.0, pt(0.0, 0.0), -10.0).unwrap();
        assert!((shrinking.t(11.0, 0.0).unwrap() + 0.05).abs() < 1e-6);
    }

    /// Two circles side by side, neither inside the other: points off the
    /// cone they sweep get no colour; on it, the larger `t` wins.
    #[test]
    fn a_two_point_cone_paints_only_inside_it() {
        let g = Geometry::radial(pt(0.0, 0.0), 1.0, pt(10.0, 0.0), 1.0).unwrap();
        // The cylinder between the circles: on the axis at x, t = (x + 1) / 10
        // (the circle whose right edge is there).
        assert!((g.t(4.0, 0.0).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(g.t(4.0, 5.0), None, "outside the cylinder");
    }

    /// The sweep is measured clockwise from +x on a y-down canvas, which in
    /// the font's y-up space is clockwise from +x as well: a point straight
    /// below the centre (font y negative) is 90 degrees.
    #[test]
    fn sweep_angles_run_clockwise() {
        let g = Geometry::sweep(pt(0.0, 0.0), 0.0, 360.0);
        assert!((g.t(1.0, 0.0).unwrap() - 0.0).abs() < 1e-6);
        assert!((g.t(0.0, -1.0).unwrap() - 0.25).abs() < 1e-6);
        assert!((g.t(0.0, 1.0).unwrap() - 0.75).abs() < 1e-6);
    }
}

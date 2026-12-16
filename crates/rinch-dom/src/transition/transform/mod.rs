//! Transform function lists, and how they interpolate (#414).
//!
//! A computed `transform` keeps the function list it was composed from
//! ([`TransformValue::functions`](crate::computed_style::TransformValue)),
//! because CSS never interpolates the composed matrix entry by entry — doing so
//! gives the right rotation angle with a uniform scale of `cos(Δθ/2)`, so a
//! 90° turn shrank to 70.7% at its midpoint and a 180° one to a point.
//!
//! [`interpolate_lists`] is css-transforms-2 §"Interpolation of Transforms" as
//! Chrome implements it, measured in Chrome 153 (the fixtures in
//! `tests/it/scroll_and_transforms/transform_interpolation_tests.rs`, and for the 3D functions
//! `tests/it/scroll_and_transforms/transform_3d_tests.rs`):
//!
//! 1. Pair the lists function by function. Two functions pair when they share a
//!    primitive: every `translate*` is a translate (`translateZ` included),
//!    every `scale*` a scale, every `rotate*` a rotation (`rotate`, `rotateX`
//!    and `rotate3d` pair with one another). `skewX`, `skewY` and `skew` do
//!    **not** pair with one another in Chrome, `matrix()` pairs with
//!    `matrix()`, `matrix3d()` with `matrix3d()` and not with `matrix()`, and
//!    `perspective()` with `perspective()`.
//! 2. A paired function interpolates its arguments linearly — so `rotate` goes
//!    170° → −170° through 0°, not the short way. Two rotations about
//!    different axes are the exception: they interpolate by quaternion slerp,
//!    which does take the shorter arc. `perspective(d)` interpolates `1/d`.
//! 3. Where one list runs out while every pair so far matched, it is padded
//!    with the identity function of the other list's type. `none` is the empty
//!    list, so it pads completely.
//! 4. From the first pair that does not match, the rest of each list is
//!    composed to one matrix and the two are interpolated by **decomposition**
//!    (translation, scale, shear and rotation angle, each interpolated, then
//!    recomposed — Chromium's decomposition, see [`interpolate_affine`]). A
//!    `matrix()` pair is interpolated the same way, and so is a `matrix3d()`
//!    pair. When either matrix is not a 2D one (a 3D function in a
//!    remainder, a `matrix3d()` that leaves the plane), the 4×4s are
//!    decomposed in 3D before anything is flattened — css-transforms-2's
//!    translation, scale, three shears, perspective and a quaternion slerped
//!    the shorter way, a 2D end still decomposed in 2D — and the result is
//!    kept as a `matrix3d()`, z and all (#989, see `interpolate_mat4`).
//!
//! Not modelled at all: the `perspective` and `transform-style` properties.
//! `transform-origin`'s z component and `backface-visibility` are applied
//! where a list is composed for the page, by [`compose_about_origin_z`]
//! (#997) — not here, since an interpolated list is composed about the same
//! origin as any other.
//!
//! A percentage `translate` stays exact throughout. It lives in the
//! `Translate` function's `pct` until the list is composed, and in an
//! [`Affine`]'s `pct_w`/`pct_h` after that; a decomposition interpolates the
//! translation linearly and never mixes it into the rotation or scale, so the
//! percentage coefficients interpolate linearly beside the pixel part.

use serde::Serialize;

mod affine_interpolation;
mod lists;
mod mat4;
mod mat4_interpolation;
#[cfg(test)]
mod tests;

pub use affine_interpolation::interpolate_affine;
pub use lists::{
    compose, compose_about_origin_z, compose_matrices, interpolate_lists, lists_equivalent,
};
use mat4::{Mat4, NO_BOX};
use mat4_interpolation::{interpolate_mat4, sin_cos_snapped};

/// A 2D affine transform whose translation may depend on the element's border
/// box: the final `(e, f)` is `matrix[4..6] + pct_w·W + pct_h·H`.
///
/// This is what [`TransformValue`](crate::computed_style::TransformValue)
/// stores composed; see its type doc for why four coefficients suffice.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Affine {
    /// `[a, b, c, d, e, f]`, column-vector convention.
    pub matrix: [f64; 6],
    /// The `(e, f)` contribution per unit of the element's width.
    pub pct_w: [f64; 2],
    /// The `(e, f)` contribution per unit of the element's height.
    pub pct_h: [f64; 2],
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        pct_w: [0.0, 0.0],
        pct_h: [0.0, 0.0],
    };

    /// A plain matrix, with no box-relative part.
    pub fn from_matrix(matrix: [f64; 6]) -> Self {
        Affine {
            matrix,
            pct_w: [0.0, 0.0],
            pct_h: [0.0, 0.0],
        }
    }

    /// `self` followed by `next` in list order — `self · next`, so `next`
    /// takes effect in the frame `self` establishes. The box-relative part of
    /// `next` is carried through `self`'s linear part, exactly as a percentage
    /// translate later in a list is (#212).
    pub fn then(&self, next: &Affine) -> Affine {
        let a = &self.matrix;
        let b = &next.matrix;
        let lin = |v: [f64; 2]| [a[0] * v[0] + a[2] * v[1], a[1] * v[0] + a[3] * v[1]];
        let (nw, nh) = (lin(next.pct_w), lin(next.pct_h));
        Affine {
            matrix: [
                a[0] * b[0] + a[2] * b[1],
                a[1] * b[0] + a[3] * b[1],
                a[0] * b[2] + a[2] * b[3],
                a[1] * b[2] + a[3] * b[3],
                a[0] * b[4] + a[2] * b[5] + a[4],
                a[1] * b[4] + a[3] * b[5] + a[5],
            ],
            pct_w: [self.pct_w[0] + nw[0], self.pct_w[1] + nw[1]],
            pct_h: [self.pct_h[0] + nh[0], self.pct_h[1] + nh[1]],
        }
    }
}

/// One transform function of a computed `transform` list, in the form it is
/// interpolated in. Angles are radians; a `pct` is a fraction (`0.5` = 50%).
///
/// The 3D functions are kept as 3D functions (#405): a list is composed as
/// 4×4 matrices and only the result is flattened to the [`Affine`] rinch
/// paints with (see [`compose`]), because flattening function by function is
/// wrong — `rotateX(90deg) scaleY(2) rotateX(-90deg)` is the identity, while
/// each function's own flattening is singular.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum TransformOp {
    /// Every `translate*`: a pixel part and a fraction of the border box's
    /// width (x) and height (y), plus the pixel `z` of `translateZ` /
    /// `translate3d` (`<length>` only — a `z` has no percentage). A `calc()`
    /// carries both parts.
    Translate {
        px: [f64; 2],
        pct: [f64; 2],
        z: f64,
    },
    /// Every `scale*`: x, y and z.
    Scale(f64, f64, f64),
    /// `rotate()`, `rotateZ()`, and `rotate3d()` about the z axis: a rotation
    /// in the page.
    Rotate(f64),
    /// `rotateX()`, `rotateY()`, and `rotate3d()` about any other axis. The
    /// axis is a unit vector and never the z axis — [`TransformOp::rotate3d`]
    /// turns that one into [`TransformOp::Rotate`].
    Rotate3D {
        axis: [f64; 3],
        angle: f64,
    },
    SkewX(f64),
    SkewY(f64),
    Skew(f64, f64),
    /// `perspective()`, stored as `1 / d` — the quantity Chrome interpolates
    /// (the matrix entry is `-1/d`). `perspective(none)` is `0`.
    Perspective(f64),
    /// `matrix()`, and what a decomposed interpolation leaves behind — which
    /// may carry a box-relative translation, hence an [`Affine`].
    Matrix(Affine),
    /// `matrix3d()`, and what a 3D decomposed interpolation leaves behind
    /// (#989), as a row-major 4×4 (`m[row][col]`, column vectors — so CSS's
    /// `m41, m42` are `m[0][3], m[1][3]`).
    Matrix3D([[f64; 4]; 4]),
}

impl TransformOp {
    /// `rotate3d(x, y, z, angle)`. The axis need not be normalised; a zero
    /// axis rotates nothing (Chrome draws `rotate3d(0, 0, 0, 30deg)`
    /// unrotated), and the z axis gives a plain [`TransformOp::Rotate`], so
    /// `rotate3d(0, 0, -2, 30deg)` is `rotate(-30deg)`.
    pub fn rotate3d(x: f64, y: f64, z: f64, angle: f64) -> TransformOp {
        let len = (x * x + y * y + z * z).sqrt();
        if len < 1e-12 || !len.is_finite() {
            return TransformOp::Rotate(0.0);
        }
        let axis = [x / len, y / len, z / len];
        if axis[0].abs() < 1e-12 && axis[1].abs() < 1e-12 {
            return TransformOp::Rotate(angle * axis[2].signum());
        }
        TransformOp::Rotate3D { axis, angle }
    }

    /// `perspective(d)`; `f64::INFINITY` is `perspective(none)`. A depth below
    /// 1px is clamped to 1px, as Chrome does (`perspective(0px)` computes to
    /// a `m34` of `-1`).
    pub fn perspective(d: f64) -> TransformOp {
        if d.is_finite() {
            TransformOp::Perspective(1.0 / d.max(1.0))
        } else {
            TransformOp::Perspective(0.0)
        }
    }

    /// `matrix3d()` from its sixteen arguments in CSS order (column-major).
    pub fn matrix3d(v: [f64; 16]) -> TransformOp {
        let mut m = [[0.0; 4]; 4];
        for (col, chunk) in v.chunks(4).enumerate() {
            for (row, x) in chunk.iter().enumerate() {
                m[row][col] = *x;
            }
        }
        TransformOp::Matrix3D(m)
    }

    /// Whether this function maps the page's plane onto itself, so the list
    /// it is in can be composed as 2D affines. A function that is not is
    /// composed as a 4×4 ([`Mat4`]) and the list flattened afterwards.
    fn is_planar(&self) -> bool {
        match self {
            TransformOp::Translate { z, .. } => *z == 0.0,
            TransformOp::Scale(_, _, z) => *z == 1.0,
            TransformOp::Rotate3D { .. } => false,
            TransformOp::Perspective(inv) => *inv == 0.0,
            TransformOp::Matrix3D(_) => false,
            TransformOp::Rotate(_)
            | TransformOp::SkewX(_)
            | TransformOp::SkewY(_)
            | TransformOp::Skew(..)
            | TransformOp::Matrix(_) => true,
        }
    }

    /// This function as an affine transform. Only meaningful for a
    /// `planar` function; a 3D one is its 4×4 flattened on
    /// its own, which is what a list of one function draws.
    pub fn to_affine(&self) -> Affine {
        match self {
            TransformOp::Translate { px, pct, .. } => Affine {
                matrix: [1.0, 0.0, 0.0, 1.0, px[0], px[1]],
                pct_w: [pct[0], 0.0],
                pct_h: [0.0, pct[1]],
            },
            TransformOp::Scale(sx, sy, _) => Affine::from_matrix([*sx, 0.0, 0.0, *sy, 0.0, 0.0]),
            TransformOp::Rotate(rad) => {
                let (sin, cos) = rad.sin_cos();
                Affine::from_matrix([cos, sin, -sin, cos, 0.0, 0.0])
            }
            TransformOp::SkewX(rad) => Affine::from_matrix([1.0, 0.0, rad.tan(), 1.0, 0.0, 0.0]),
            TransformOp::SkewY(rad) => Affine::from_matrix([1.0, rad.tan(), 0.0, 1.0, 0.0, 0.0]),
            TransformOp::Skew(ax, ay) => {
                Affine::from_matrix([1.0, ay.tan(), ax.tan(), 1.0, 0.0, 0.0])
            }
            TransformOp::Matrix(m) => *m,
            TransformOp::Rotate3D { .. }
            | TransformOp::Perspective(_)
            | TransformOp::Matrix3D(_) => self.to_mat4().flatten(),
        }
    }

    /// This function as a 4×4.
    fn to_mat4(&self) -> Mat4 {
        match self {
            TransformOp::Translate { px, pct, z } => {
                let mut m = Mat4::IDENTITY;
                m.m[0][3] = px[0];
                m.m[1][3] = px[1];
                m.m[2][3] = *z;
                m.pct_w = Mat4::box_translation(pct[0], 0.0);
                m.pct_h = Mat4::box_translation(0.0, pct[1]);
                m
            }
            TransformOp::Scale(x, y, z) => {
                let mut m = Mat4::IDENTITY;
                m.m[0][0] = *x;
                m.m[1][1] = *y;
                m.m[2][2] = *z;
                m
            }
            TransformOp::Rotate3D { axis, angle } => {
                // css-transforms-2's `rotate3d()` matrix.
                let [x, y, z] = *axis;
                let (s, c) = sin_cos_snapped(*angle);
                let k = 1.0 - c;
                Mat4 {
                    m: [
                        [
                            1.0 + k * (x * x - 1.0),
                            -z * s + k * x * y,
                            y * s + k * x * z,
                            0.0,
                        ],
                        [
                            z * s + k * x * y,
                            1.0 + k * (y * y - 1.0),
                            -x * s + k * y * z,
                            0.0,
                        ],
                        [
                            -y * s + k * x * z,
                            x * s + k * y * z,
                            1.0 + k * (z * z - 1.0),
                            0.0,
                        ],
                        [0.0, 0.0, 0.0, 1.0],
                    ],
                    pct_w: NO_BOX,
                    pct_h: NO_BOX,
                }
            }
            TransformOp::Perspective(inv) => {
                let mut m = Mat4::IDENTITY;
                m.m[3][2] = -inv;
                m
            }
            TransformOp::Matrix3D(m) => Mat4::from_m(m),
            _ => Mat4::lift(&self.to_affine()),
        }
    }

    /// The primitive a function interpolates as (step 1 of the module doc):
    /// every `translate*` is one, every `scale*` one, and every `rotate*` —
    /// `rotateX` and `rotate3d` included — one. `matrix()` and `matrix3d()`
    /// do not pair with each other in Chrome 153 (measured).
    fn primitive(&self) -> u8 {
        match self {
            TransformOp::Translate { .. } => 0,
            TransformOp::Scale(..) => 1,
            TransformOp::Rotate(_) | TransformOp::Rotate3D { .. } => 2,
            TransformOp::SkewX(_) => 3,
            TransformOp::SkewY(_) => 4,
            TransformOp::Skew(..) => 5,
            TransformOp::Perspective(_) => 6,
            TransformOp::Matrix(_) => 7,
            TransformOp::Matrix3D(_) => 8,
        }
    }

    /// Whether the two functions interpolate as a pair (step 1 of the module
    /// doc).
    fn pairs_with(&self, other: &TransformOp) -> bool {
        self.primitive() == other.primitive()
    }

    /// The identity function of this function's type — what `none`, or the
    /// shorter of two lists, is padded with.
    fn identity_like(&self) -> TransformOp {
        match self {
            TransformOp::Translate { .. } => TransformOp::Translate {
                px: [0.0, 0.0],
                pct: [0.0, 0.0],
                z: 0.0,
            },
            TransformOp::Scale(..) => TransformOp::Scale(1.0, 1.0, 1.0),
            TransformOp::Rotate(_) => TransformOp::Rotate(0.0),
            TransformOp::Rotate3D { axis, .. } => TransformOp::Rotate3D {
                axis: *axis,
                angle: 0.0,
            },
            TransformOp::SkewX(_) => TransformOp::SkewX(0.0),
            TransformOp::SkewY(_) => TransformOp::SkewY(0.0),
            TransformOp::Skew(..) => TransformOp::Skew(0.0, 0.0),
            TransformOp::Perspective(_) => TransformOp::Perspective(0.0),
            TransformOp::Matrix(_) => TransformOp::Matrix(Affine::IDENTITY),
            TransformOp::Matrix3D(_) => TransformOp::Matrix3D(Mat4::IDENTITY.m),
        }
    }

    /// A rotation as `(unit axis, angle)`.
    fn axis_angle(&self) -> ([f64; 3], f64) {
        match self {
            TransformOp::Rotate(a) => ([0.0, 0.0, 1.0], *a),
            TransformOp::Rotate3D { axis, angle } => (*axis, *angle),
            _ => unreachable!("axis_angle is only asked of a rotation"),
        }
    }

    /// The arguments, flattened, for interpolation and comparison of a pair.
    fn args(&self) -> ArgVec {
        match self {
            TransformOp::Translate { px, pct, z } => {
                ArgVec::of(&[px[0], px[1], pct[0], pct[1], *z])
            }
            TransformOp::Scale(x, y, z) => ArgVec::of(&[*x, *y, *z]),
            TransformOp::Skew(x, y) => ArgVec::of(&[*x, *y]),
            TransformOp::Rotate(_) | TransformOp::Rotate3D { .. } => {
                let (axis, angle) = self.axis_angle();
                ArgVec::of(&[axis[0], axis[1], axis[2], angle])
            }
            TransformOp::SkewX(a) | TransformOp::SkewY(a) | TransformOp::Perspective(a) => {
                ArgVec::of(&[*a])
            }
            TransformOp::Matrix(m) => ArgVec::of(&[
                m.matrix[0],
                m.matrix[1],
                m.matrix[2],
                m.matrix[3],
                m.matrix[4],
                m.matrix[5],
                m.pct_w[0],
                m.pct_w[1],
                m.pct_h[0],
                m.pct_h[1],
            ]),
            TransformOp::Matrix3D(m) => {
                let mut v = [0.0; 16];
                for (i, x) in m.iter().flatten().enumerate() {
                    v[i] = *x;
                }
                ArgVec::of(&v)
            }
        }
    }

    /// Interpolate a pair that [`pairs_with`](Self::pairs_with) holds for.
    fn interpolate_pair(&self, to: &TransformOp, t: f64) -> TransformOp {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        match (self, to) {
            (
                TransformOp::Translate {
                    px: ap,
                    pct: ac,
                    z: az,
                },
                TransformOp::Translate {
                    px: bp,
                    pct: bc,
                    z: bz,
                },
            ) => TransformOp::Translate {
                px: [mix(ap[0], bp[0]), mix(ap[1], bp[1])],
                pct: [mix(ac[0], bc[0]), mix(ac[1], bc[1])],
                z: mix(*az, *bz),
            },
            (TransformOp::Scale(ax, ay, az), TransformOp::Scale(bx, by, bz)) => {
                TransformOp::Scale(mix(*ax, *bx), mix(*ay, *by), mix(*az, *bz))
            }
            (TransformOp::Rotate(a), TransformOp::Rotate(b)) => TransformOp::Rotate(mix(*a, *b)),
            (TransformOp::Rotate(_) | TransformOp::Rotate3D { .. }, _) => {
                interpolate_rotations(self.axis_angle(), to.axis_angle(), t)
            }
            (TransformOp::SkewX(a), TransformOp::SkewX(b)) => TransformOp::SkewX(mix(*a, *b)),
            (TransformOp::SkewY(a), TransformOp::SkewY(b)) => TransformOp::SkewY(mix(*a, *b)),
            (TransformOp::Skew(ax, ay), TransformOp::Skew(bx, by)) => {
                TransformOp::Skew(mix(*ax, *bx), mix(*ay, *by))
            }
            (TransformOp::Perspective(a), TransformOp::Perspective(b)) => {
                TransformOp::Perspective(mix(*a, *b))
            }
            (TransformOp::Matrix(a), TransformOp::Matrix(b)) => {
                TransformOp::Matrix(interpolate_affine(a, b, t))
            }
            // Decomposed as Chrome does: in 2D when both are 2D matrices, in
            // 3D otherwise (#989). A `matrix3d()` has no box-relative part.
            (TransformOp::Matrix3D(a), TransformOp::Matrix3D(b)) => {
                let (ma, mb) = (Mat4::from_m(a), Mat4::from_m(b));
                match interpolate_mat4(&ma, &mb, t) {
                    Some(r) => TransformOp::Matrix3D(r.whole().m),
                    None => {
                        if t < 0.5 {
                            self.clone()
                        } else {
                            to.clone()
                        }
                    }
                }
            }
            _ => unreachable!("interpolate_pair is only called on a pair"),
        }
    }
}

/// Interpolate two rotations as Chrome does: about their common axis when
/// they have one (so the angle is linear, and `170deg` → `-170deg` goes the
/// long way through `0deg` as a plain `rotate()` pair does), and otherwise
/// by spherical interpolation of their quaternions.
fn interpolate_rotations(
    (axis_a, angle_a): ([f64; 3], f64),
    (axis_b, angle_b): ([f64; 3], f64),
    t: f64,
) -> TransformOp {
    let mix = |a: f64, b: f64| a + (b - a) * t;
    let dot3 = axis_a[0] * axis_b[0] + axis_a[1] * axis_b[1] + axis_a[2] * axis_b[2];
    if (dot3 - 1.0).abs() < 1e-9 || angle_a == 0.0 && angle_b == 0.0 {
        return TransformOp::rotate3d(axis_a[0], axis_a[1], axis_a[2], mix(angle_a, angle_b));
    }
    if angle_a == 0.0 {
        return TransformOp::rotate3d(axis_b[0], axis_b[1], axis_b[2], mix(0.0, angle_b));
    }
    if angle_b == 0.0 {
        return TransformOp::rotate3d(axis_a[0], axis_a[1], axis_a[2], mix(angle_a, 0.0));
    }
    let quat = |axis: [f64; 3], angle: f64| {
        let (s, c) = (angle / 2.0).sin_cos();
        [axis[0] * s, axis[1] * s, axis[2] * s, c]
    };
    let (qa, mut qb) = (quat(axis_a, angle_a), quat(axis_b, angle_b));
    // Chromium's slerp, which takes the shorter arc: a negative dot product
    // negates one end (`q` and `-q` are the same rotation). Measured —
    // `rotateX(300deg)` → `rotateY(60deg)` goes the short way in Chrome 153,
    // where css-transforms-2's pseudo-code, which negates nothing, would not.
    let mut dot = qa[0] * qb[0] + qa[1] * qb[1] + qa[2] * qb[2] + qa[3] * qb[3];
    if dot < 0.0 {
        qb = qb.map(|x| -x);
        dot = -dot;
    }
    let dot = dot.min(1.0);
    let q = if (dot - 1.0).abs() < 1e-9 {
        qa
    } else {
        let theta = dot.acos();
        let w = (t * theta).sin() / (1.0 - dot * dot).sqrt();
        let s1 = (t * theta).cos() - dot * w;
        [
            s1 * qa[0] + w * qb[0],
            s1 * qa[1] + w * qb[1],
            s1 * qa[2] + w * qb[2],
            s1 * qa[3] + w * qb[3],
        ]
    };
    let angle = 2.0 * q[3].clamp(-1.0, 1.0).acos();
    let s = (angle / 2.0).sin();
    if s.abs() < 1e-12 {
        return TransformOp::Rotate(0.0);
    }
    TransformOp::rotate3d(q[0] / s, q[1] / s, q[2] / s, angle)
}

/// A small fixed-capacity argument list, so comparing two function lists
/// allocates nothing.
struct ArgVec {
    len: usize,
    v: [f64; 16],
}

impl ArgVec {
    fn of(args: &[f64]) -> Self {
        let mut v = [0.0; 16];
        v[..args.len()].copy_from_slice(args);
        ArgVec { len: args.len(), v }
    }
    fn as_slice(&self) -> &[f64] {
        &self.v[..self.len]
    }
}

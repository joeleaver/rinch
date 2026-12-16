//! [`Mat4`], the 4×4 a list with a 3D function in it composes to.

use super::Affine;

/// The box-relative part of a [`Mat4`]: its first three rows, per unit of the
/// border box's width or height.
pub(super) type BoxRows = [[f64; 4]; 3];

pub(super) const NO_BOX: BoxRows = [[0.0; 4]; 3];

/// A 4×4 transform whose translation may depend on the element's border box,
/// the 3D counterpart of [`Affine`]: the matrix is `m + pct_w·W + pct_h·H`.
///
/// A function puts its box-relative part only in its translation column, but
/// composition moves it: a percentage translate *before* a `perspective()`
/// meets the perspective's `-1/d` in the `z` column, and a `translateZ` after
/// that carries it back into the translation. So the whole of the first three
/// rows is kept. It stays linear under composition for the reason [`Affine`]
/// gives — a product of two box-relative parts has no second-order term,
/// because each has a zero `w` row. What is dropped is a box-relative part the
/// `w` row picks up (a `perspective()` after a percentage translate that a
/// rotation turned into z), where the translation stops being linear in the
/// box's size at all; it goes with the other projective terms
/// [`Mat4::flatten`] drops.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mat4 {
    pub(super) m: [[f64; 4]; 4],
    pub(super) pct_w: BoxRows,
    pub(super) pct_h: BoxRows,
}

impl Mat4 {
    pub(super) const IDENTITY: Mat4 = Mat4 {
        m: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        pct_w: NO_BOX,
        pct_h: NO_BOX,
    };

    pub(super) fn from_m(m: &[[f64; 4]; 4]) -> Mat4 {
        Mat4 {
            m: *m,
            pct_w: NO_BOX,
            pct_h: NO_BOX,
        }
    }

    /// A translation column's box-relative part as [`BoxRows`].
    pub(super) fn box_translation(x: f64, y: f64) -> BoxRows {
        let mut p = NO_BOX;
        p[0][3] = x;
        p[1][3] = y;
        p
    }

    /// A 2D affine as the 4×4 that leaves z alone.
    pub(super) fn lift(a: &Affine) -> Mat4 {
        let [a0, b, c, d, e, f] = a.matrix;
        Mat4 {
            m: [
                [a0, c, 0.0, e],
                [b, d, 0.0, f],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            pct_w: Self::box_translation(a.pct_w[0], a.pct_w[1]),
            pct_h: Self::box_translation(a.pct_h[0], a.pct_h[1]),
        }
    }

    /// `self · next`, as [`Affine::then`].
    pub(super) fn then(&self, next: &Mat4) -> Mat4 {
        let (a, b) = (&self.m, &next.m);
        let mut m = [[0.0; 4]; 4];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, x) in row.iter_mut().enumerate() {
                *x = (0..4).map(|k| a[r][k] * b[k][c]).sum();
            }
        }
        // (A + W·Pa)(B + W·Pb) = AB + W·(A·Pb + Pa·B), rows 0..3 of it: `A·Pb`
        // is `next`'s box-relative part carried through `self` (`Pb` has no
        // `w` row, so only A's first three columns meet it), `Pa·B` is
        // `self`'s carried on through `next`.
        let carry = |pa: &BoxRows, pb: &BoxRows| {
            let mut out = NO_BOX;
            for (r, row) in out.iter_mut().enumerate() {
                for (c, x) in row.iter_mut().enumerate() {
                    *x = (0..3).map(|k| a[r][k] * pb[k][c]).sum::<f64>()
                        + (0..4).map(|k| pa[r][k] * b[k][c]).sum::<f64>();
                }
            }
            out
        };
        Mat4 {
            m,
            pct_w: carry(&self.pct_w, &next.pct_w),
            pct_h: carry(&self.pct_h, &next.pct_h),
        }
    }

    /// A 3×3 minor: the determinant of rows `r` and columns `c`.
    pub(super) fn minor(&self, r: [usize; 3], c: [usize; 3]) -> f64 {
        let m = &self.m;
        m[r[0]][c[0]] * (m[r[1]][c[1]] * m[r[2]][c[2]] - m[r[1]][c[2]] * m[r[2]][c[1]])
            - m[r[0]][c[1]] * (m[r[1]][c[0]] * m[r[2]][c[2]] - m[r[1]][c[2]] * m[r[2]][c[0]])
            + m[r[0]][c[2]] * (m[r[1]][c[0]] * m[r[2]][c[1]] - m[r[1]][c[1]] * m[r[2]][c[0]])
    }

    /// The determinant, by Laplace expansion along row 0. The box-relative
    /// part is a translation and changes nothing about it.
    pub(super) fn determinant(&self) -> f64 {
        (0..4)
            .map(|c| {
                let cols = match c {
                    0 => [1, 2, 3],
                    1 => [0, 2, 3],
                    2 => [0, 1, 3],
                    _ => [0, 1, 2],
                };
                let sign = if c % 2 == 0 { 1.0 } else { -1.0 };
                sign * self.m[0][c] * self.minor([1, 2, 3], cols)
            })
            .sum()
    }

    /// Whether Chrome would refuse to invert this, and so neither draws nor
    /// hits an element transformed by it (#1051): a determinant that is not a
    /// normal `f32`. Measured in Chrome 153: `scaleZ(2.5e-38)` is drawn and
    /// `scaleZ(1e-38)` — or `scaleZ(1e-20) scaleZ(1e-20)` — is not, while a
    /// determinant that is only small (`scaleZ(1e-20)`) is drawn.
    pub(super) fn singular(&self) -> bool {
        let det = self.determinant();
        !det.is_finite() || det.abs() < f32::MIN_POSITIVE as f64
    }

    /// Whether this turns the plane's back to the viewer: the `(3, 3)` entry
    /// of the inverse is negative, i.e. its cofactor and the determinant have
    /// opposite signs (Chrome's `IsBackFaceVisible`, which also answers "no"
    /// for a singular matrix). The box-relative part is a translation and
    /// cannot turn anything.
    pub(super) fn back_facing(&self) -> bool {
        let det = self.determinant();
        if det == 0.0 || !det.is_finite() {
            return false;
        }
        let cofactor33 = self.minor([0, 1, 3], [0, 1, 3]);
        // Chrome's `kEpsilon` is float epsilon: `scale(0.015) rotateY(180deg)`
        // (`cofactor33 · det = -s⁴ ≈ -5e-8`) still faces the viewer there.
        cofactor33 * det < -(f32::EPSILON as f64)
    }

    /// Project onto the page as Chrome does for an element no ancestor gives
    /// a `perspective` or `preserve-3d`: apply the matrix to the plane
    /// `z = 0`, divide by `w`, drop the resulting `z`. That is the 2D affine
    /// taken from rows and columns 0, 1 and 3, divided by `m44`.
    ///
    /// Exact when the `w` row does not depend on x or y (`m14 = m24 = 0` in
    /// CSS's naming). When it does — a `perspective()` acting on a rotation
    /// out of the page — the figure is a trapezoid no affine can draw, and
    /// those two terms are dropped (#405). A `w` at or below 0 puts the
    /// plane at or behind the viewer, where Chrome 153 draws nothing and
    /// `elementFromPoint` finds nothing; it flattens to the zero matrix, which
    /// paint and hit testing already treat as nothing (`scale(0)`). Of the
    /// box-relative part only the translation is kept: anything it put in the
    /// linear columns came from a projective `w` row too.
    pub(super) fn flatten(&self) -> Affine {
        let m = &self.m;
        // At or behind the viewer: Chrome draws nothing and hits nothing.
        // The zero matrix is the path `scale(0)` already takes.
        if m[3][3].is_nan() || m[3][3] <= 1e-9 {
            return Affine::from_matrix([0.0; 6]);
        }
        let w = m[3][3];
        Affine {
            matrix: [
                m[0][0] / w,
                m[1][0] / w,
                m[0][1] / w,
                m[1][1] / w,
                m[0][3] / w,
                m[1][3] / w,
            ],
            pct_w: [self.pct_w[0][3] / w, self.pct_w[1][3] / w],
            pct_h: [self.pct_h[0][3] / w, self.pct_h[1][3] / w],
        }
    }
}

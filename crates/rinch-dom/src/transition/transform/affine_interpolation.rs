//! Interpolating two 2D matrices by decomposition, as Chromium does.

use super::Affine;

/// A 2D matrix's linear part decomposed as `L = R(angle) · K · S`, where `K`
/// is the shear `[[1, skew], [0, 1]]` and `S` the scale. The translation is
/// not decomposed at all: it interpolates linearly.
///
/// This is Chromium's `Matrix44::Decompose2d` (Gram–Schmidt: the x scale is
/// the first column's length, the shear its projection onto the second), which
/// is what Chrome 153 interpolates with — measured, not assumed. The
/// css-transforms-1 pseudo-code ("Decomposing a 2D matrix") keeps a residual
/// 2×2 matrix instead of one shear, and gives visibly different values for a
/// sheared pair (`skewX(10deg)` → `skewY(20deg)` differs in the third entry at
/// 0.2 by 0.0014, `skewX(30deg) rotate(20deg)` → `scale(2, 0.5)
/// rotate(200deg)` by 0.04). `tests/it/scroll_and_transforms/transform_interpolation_tests.rs` pins
/// the Chrome numbers.
#[derive(Debug, Clone, Copy)]
pub(super) struct Decomposed {
    pub(super) scale: [f64; 2],
    pub(super) skew: f64,
    pub(super) angle: f64,
}

/// `None` for a singular matrix, which has no decomposition.
pub(super) fn decompose(m: &[f64; 6]) -> Option<Decomposed> {
    let [a, b, c, d, ..] = *m;
    let det = a * d - b * c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    // A negative determinant is a reflection; one axis's scale carries it.
    // Flipping both would be a half turn, which the rotation already covers.
    let (mut sx, mut sy) = (1.0, 1.0);
    if det < 0.0 {
        if a < d {
            sx = -1.0;
        } else {
            sy = -1.0;
        }
    }
    sx *= a.hypot(b);
    let (u0x, u0y) = (a / sx, b / sx);
    // The second column's component along the first is the (scaled) shear.
    let shear = u0x * c + u0y * d;
    let (rx, ry) = (c - u0x * shear, d - u0y * shear);
    sy *= rx.hypot(ry);
    Some(Decomposed {
        scale: [sx, sy],
        skew: shear / sy,
        angle: u0y.atan2(u0x),
    })
}

pub(super) fn recompose(d: &Decomposed, translate: [f64; 2]) -> [f64; 6] {
    let (sin, cos) = d.angle.sin_cos();
    // R · K: the first column is R's, the second is R·(skew, 1).
    let rk = [cos, sin, cos * d.skew - sin, sin * d.skew + cos];
    // · S
    [
        rk[0] * d.scale[0],
        rk[1] * d.scale[0],
        rk[2] * d.scale[1],
        rk[3] * d.scale[1],
        translate[0],
        translate[1],
    ]
}

/// Interpolate two affine transforms by decomposition. The translation —
/// pixel and box-relative parts alike — is linear; scale and shear are linear;
/// the rotation takes the shorter way round (Chrome slerps a quaternion, which
/// for two rotations about one axis is exactly that, a half turn going the way
/// the angles are written). A singular endpoint has no decomposition, and the
/// pair then flips from one to the other half way, as in Chrome.
pub fn interpolate_affine(a: &Affine, b: &Affine, t: f64) -> Affine {
    use std::f64::consts::{PI, TAU};
    let mix = |x: f64, y: f64| x + (y - x) * t;

    let (Some(da), Some(db)) = (decompose(&a.matrix), decompose(&b.matrix)) else {
        return if t < 0.5 { *a } else { *b };
    };

    let mut turn = db.angle - da.angle;
    if turn > PI {
        turn -= TAU;
    } else if turn < -PI {
        turn += TAU;
    }

    let d = Decomposed {
        scale: [mix(da.scale[0], db.scale[0]), mix(da.scale[1], db.scale[1])],
        skew: mix(da.skew, db.skew),
        angle: da.angle + turn * t,
    };
    let translate = [mix(a.matrix[4], b.matrix[4]), mix(a.matrix[5], b.matrix[5])];
    Affine {
        matrix: recompose(&d, translate),
        pct_w: [mix(a.pct_w[0], b.pct_w[0]), mix(a.pct_w[1], b.pct_w[1])],
        pct_h: [mix(a.pct_h[0], b.pct_h[0]), mix(a.pct_h[1], b.pct_h[1])],
    }
}

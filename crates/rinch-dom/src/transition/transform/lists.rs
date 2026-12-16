//! Composing a function list, and interpolating two of them pair by pair.

use super::affine_interpolation::interpolate_affine;
use super::mat4::Mat4;
use super::mat4_interpolation::interpolate_mat4;
use super::{Affine, TransformOp};

/// Compose a function list, in list order, and flatten it to the page.
///
/// A list of `planar` functions composes as 2D
/// affines, exactly as before #405. A list with a 3D function in it composes
/// as 4×4 matrices and is flattened once, at the end (`Mat4::flatten`).
pub fn compose(ops: &[TransformOp]) -> Affine {
    if ops.iter().all(TransformOp::is_planar) {
        ops.iter()
            .fold(Affine::IDENTITY, |acc, op| acc.then(&op.to_affine()))
    } else {
        compose_mat4(ops).flatten()
    }
}

/// A function list composed as a 4×4, in list order, not flattened.
fn compose_mat4(ops: &[TransformOp]) -> Mat4 {
    ops.iter()
        .fold(Mat4::IDENTITY, |acc, op| acc.then(&op.to_mat4()))
}

/// [`compose`], about a `transform-origin` whose z is `origin_z` CSS px, and
/// whether the result turns the element's back to the viewer.
///
/// CSS applies a transform as `T(o) · M · T(-o)`. The x and y of the origin
/// commute with the flattening, so paint applies them to the flattened matrix
/// ([`crate::paint::compose_node_transform`]); the z does not — `T(0, 0, -z)`
/// moves the plane off `z = 0` before `M` turns it — so it is applied here,
/// before `Mat4::flatten`. A list of planar functions never moves z, so the
/// origin's z changes nothing about it and it is never back-facing.
///
/// "Back-facing" is Chrome's `gfx::Transform::IsBackFaceVisible`: the z of the
/// plane's normal `(0, 0, 1)` carried through the inverse transpose is
/// negative. Measured in Chrome 153, it reads the element's **own** transform —
/// under a turned parent a child with none of its own still faces the viewer —
/// and a mirror (`scaleX(-1)`) is not a turn.
///
/// A `singular` 4×4 composes to the zero matrix, the path
/// `scale(0)` and a plane behind the viewer take: Chrome 153 neither draws nor
/// hits such an element, even where its flattening is invertible — `scaleZ(0)`
/// flattens to the identity (#1051). Only here, not in [`compose`]: that one
/// also feeds interpolation, whose ends must keep their flattened values.
pub fn compose_about_origin_z(ops: &[TransformOp], origin_z: f64) -> (Affine, bool) {
    if ops.iter().all(TransformOp::is_planar) {
        return (compose(ops), false);
    }
    let mut m = ops
        .iter()
        .fold(Mat4::IDENTITY, |acc, op| acc.then(&op.to_mat4()));
    // `T(0, 0, z) · M · T(0, 0, -z)`, less its left factor: that one moves
    // only the z the flattening drops, and adds a multiple of the `w` row to
    // the `z` row, which changes neither determinant `back_facing` reads.
    if origin_z != 0.0 {
        let back = TransformOp::Translate {
            px: [0.0, 0.0],
            pct: [0.0, 0.0],
            z: -origin_z,
        };
        m = m.then(&back.to_mat4());
    }
    if m.singular() {
        return (Affine::from_matrix([0.0; 6]), false);
    }
    (m.flatten(), m.back_facing())
}

/// The composed matrix of `ops`, without its box-relative part.
pub fn compose_matrices(ops: &[TransformOp]) -> [f64; 6] {
    compose(ops).matrix
}

/// How the two lists line up, per steps 1 and 3 of the module doc: the length
/// of the prefix that interpolates function by function (padding included),
/// and whether anything after it has to be decomposed.
fn matching_prefix(a: &[TransformOp], b: &[TransformOp]) -> usize {
    let shorter = a.len().min(b.len());
    for i in 0..shorter {
        if !a[i].pairs_with(&b[i]) {
            return i;
        }
    }
    a.len().max(b.len())
}

/// The `i`th function of each list, the missing one padded with the identity
/// of the other's type. Only called below [`matching_prefix`].
fn pair_at(a: &[TransformOp], b: &[TransformOp], i: usize) -> (TransformOp, TransformOp) {
    match (a.get(i), b.get(i)) {
        (Some(x), Some(y)) => (x.clone(), y.clone()),
        (Some(x), None) => (x.clone(), x.identity_like()),
        (None, Some(y)) => (y.identity_like(), y.clone()),
        (None, None) => unreachable!("below the longer list's length"),
    }
}

/// Interpolate two computed transform function lists at progress `t`.
///
/// The result is a function list too — a transition interrupted part way
/// starts its successor *from* this value, and has to be able to go on pairing
/// it function by function.
pub fn interpolate_lists(a: &[TransformOp], b: &[TransformOp], t: f64) -> Vec<TransformOp> {
    let prefix = matching_prefix(a, b);
    let mut out: Vec<TransformOp> = (0..prefix)
        .map(|i| {
            let (x, y) = pair_at(a, b, i);
            x.interpolate_pair(&y, t)
        })
        .collect();
    if prefix < a.len().max(b.len()) {
        let (ra, rb) = (&a[prefix.min(a.len())..], &b[prefix.min(b.len())..]);
        if ra.iter().chain(rb).all(TransformOp::is_planar) {
            out.push(TransformOp::Matrix(interpolate_affine(
                &compose(ra),
                &compose(rb),
                t,
            )));
        } else {
            let (ma, mb) = (compose_mat4(ra), compose_mat4(rb));
            match interpolate_mat4(&ma, &mb, t) {
                Some(r) => r.push_ops(&mut out),
                // No decomposition: the pair flips half way, as in 2D.
                None => out.extend(if t < 0.5 { ra } else { rb }.iter().cloned()),
            }
        }
    }
    out
}

/// Whether two computed transform lists are the same value — the transition
/// machinery's "the value did not change".
///
/// Lists of different lengths are different values (#2724). `none` is the
/// empty list, so `none` and `translateX(0)` differ, and so do `translateX(0)`
/// and `translateX(0) rotate(0deg)`: padding the shorter list with identity
/// functions is how the two *interpolate*, not a sign they are equal. Chrome
/// 157 starts a transition for each of those pairs (an invisible one, the
/// frames all `matrix(1, 0, 0, 1, 0, 0)`), and so the element stays a
/// transform — a stacking context and its fixed boxes' containing block — for
/// the run. Comparing after the padding, as rinch did, started nothing, and
/// `translateX(0)` → `none` stopped being a context on the frame it changed.
///
/// Lists of one length that pair function by function are equal when every
/// pair's arguments are, so `rotate(0deg)` and `rotate(360deg)` differ (a full
/// turn is a change). Lists of one length that do not pair are equal when
/// they compose to the same transform, since their interpolation is a
/// decomposition of exactly that.
pub fn lists_equivalent(a: &[TransformOp], b: &[TransformOp]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let close = |x: &f64, y: &f64| (x - y).abs() <= 0.001;
    let len = a.len();
    if matching_prefix(a, b) == len {
        (0..len).all(|i| {
            let (x, y) = pair_at(a, b, i);
            let (xa, ya) = (x.args(), y.args());
            xa.as_slice()
                .iter()
                .zip(ya.as_slice())
                .all(|(p, q)| close(p, q))
        })
    } else if a.iter().chain(b).all(TransformOp::is_planar) {
        let (ca, cb) = (compose(a), compose(b));
        ca.matrix.iter().zip(&cb.matrix).all(|(p, q)| close(p, q))
            && ca.pct_w.iter().zip(&cb.pct_w).all(|(p, q)| close(p, q))
            && ca.pct_h.iter().zip(&cb.pct_h).all(|(p, q)| close(p, q))
    } else {
        // The 4×4s, not their flattenings: `scaleY(0.5)` and `rotateX(60deg)`
        // flatten alike, and their interpolation leaves the plane (#989).
        let (ca, cb) = (compose_mat4(a), compose_mat4(b));
        let rows = |m: &[[f64; 4]], n: &[[f64; 4]]| {
            m.iter()
                .flatten()
                .zip(n.iter().flatten())
                .all(|(p, q)| close(p, q))
        };
        rows(&ca.m, &cb.m) && rows(&ca.pct_w, &cb.pct_w) && rows(&ca.pct_h, &cb.pct_h)
    }
}

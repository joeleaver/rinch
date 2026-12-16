use super::affine_interpolation::{decompose, recompose};
use super::*;

fn close(a: &[f64; 6], b: &[f64; 6]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

/// Decomposition is exact: recomposing gives the matrix back, for shears,
/// reflections and rotations past 90° alike. Interpolation at `t = 0` and
/// `t = 1` depends on it.
#[test]
fn decompose_then_recompose_round_trips() {
    let cases = [
        [1.0, 0.0, 0.0, 1.0, 3.0, 4.0],
        [0.0, 1.0, -1.0, 0.0, 0.0, 0.0],
        [2.0, 0.5, 0.3, -1.5, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        [1.2, -0.7, 2.1, 0.4, 5.0, -6.0],
        [-0.5, -0.8, 0.9, -0.1, 0.0, 0.0],
    ];
    for m in cases {
        let d = decompose(&m).expect("invertible");
        let r = recompose(&d, [m[4], m[5]]);
        assert!(close(&m, &r), "{m:?} came back as {r:?} via {d:?}");
    }
}

#[test]
fn interpolation_endpoints_are_the_endpoints() {
    let a = Affine::from_matrix([2.0, 0.5, 0.3, -1.5, 1.0, 2.0]);
    let b = Affine::from_matrix([-0.5, -0.8, 0.9, -0.1, 7.0, -3.0]);
    assert!(close(&interpolate_affine(&a, &b, 0.0).matrix, &a.matrix));
    assert!(close(&interpolate_affine(&a, &b, 1.0).matrix, &b.matrix));
}

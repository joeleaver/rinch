use super::*;
use peniko::kurbo::Affine;

/// Off the grid's fixed points: `x.3` is bucket 1, `x.6` bucket 2, and
/// `x.9` rounds up to the next pixel's bucket 0 rather than being clamped
/// to bucket 3. The baseline is rounded half up. Negative positions floor.
#[test]
fn placement_buckets_and_rows() {
    assert_eq!(
        place(10.3, 20.4),
        Placement {
            x: 10,
            y: 20,
            bucket: 1
        }
    );
    assert_eq!(
        place(10.6, 20.5),
        Placement {
            x: 10,
            y: 21,
            bucket: 2
        }
    );
    assert_eq!(
        place(10.9, 20.0),
        Placement {
            x: 11,
            y: 20,
            bucket: 0
        }
    );
    assert_eq!(
        place(10.74, 0.0),
        Placement {
            x: 10,
            y: 0,
            bucket: 3
        }
    );
    assert_eq!(
        place(-0.3, -0.6),
        Placement {
            x: -1,
            y: -1,
            bucket: 3
        }
    );
}

#[test]
fn transforms_the_atlas_draws_under() {
    assert_eq!(atlas_scale(Affine::translate((3.5, 7.25))), Some(1.0));
    assert_eq!(atlas_scale(Affine::scale(2.0)), Some(2.0));
    assert_eq!(atlas_scale(Affine::scale_non_uniform(2.0, 1.0)), None);
    assert_eq!(atlas_scale(Affine::rotate(0.1)), None);
    assert_eq!(atlas_scale(Affine::skew(0.2, 0.0)), None);
    assert_eq!(atlas_scale(Affine::scale(-1.0)), None);
}

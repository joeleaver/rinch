use super::*;
use peniko::kurbo::{ParamCurveArea, PathEl};

fn split_at(slicing: &mut Slicing, below: &mut Scene, id: usize, content: Rect) {
    let verdict = slicing.split(
        below,
        &SurfaceSplit {
            surface_id: id,
            content,
            node_transform: Affine::IDENTITY,
            inner: None,
            clip_to_content: false,
            image_transform: Affine::translate((content.x0, content.y0)),
            extents: (content.width() as u32, content.height() as u32),
            straight_alpha: false,
            ink: content,
            base: None,
        },
    );
    assert_eq!(verdict, SplitVerdict::Split);
}

/// Each subpath's signed area.
fn areas(path: &BezPath) -> Vec<f64> {
    let mut out = Vec::new();
    let mut sub = BezPath::new();
    for el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) && !sub.elements().is_empty() {
            out.push(sub.segments().map(|s| s.signed_area()).sum());
            sub = BezPath::new();
        }
        sub.push(*el);
    }
    if !sub.elements().is_empty() {
        out.push(sub.segments().map(|s| s.signed_area()).sum());
    }
    out
}

/// The inverse clip, filled non-zero: the window wound one way and every
/// region's hole the other, so the holes are holes (#1894 review: wound
/// the same way, a region kept its after-content beneath the surface,
/// 47 levels). Even-odd would not need it, and misrenders on lavapipe.
#[test]
fn the_inverse_clip_winds_each_hole_against_the_window() {
    let mut slicing = Slicing::new(Rect::new(0.0, 0.0, 200.0, 120.0));
    let mut below = Scene::new();
    split_at(
        &mut slicing,
        &mut below,
        1,
        Rect::new(20.0, 12.0, 60.0, 38.0),
    );
    split_at(
        &mut slicing,
        &mut below,
        2,
        Rect::new(100.0, 60.0, 140.0, 86.0),
    );
    let a = areas(&slicing.inverse_path());
    assert_eq!(a.len(), 3, "the window and two holes");
    assert!(a[0].abs() > 0.0);
    for hole in &a[1..] {
        assert!(
            hole.signum() == -a[0].signum(),
            "a hole wound as the window is: {a:?}"
        );
    }
}

/// A second split closes below's inverse clip, so the next draw across a
/// region opens one cut for every region so far.
#[test]
fn a_split_closes_the_inverse_clip() {
    let mut slicing = Slicing::new(Rect::new(0.0, 0.0, 200.0, 120.0));
    let mut below = Scene::new();
    split_at(
        &mut slicing,
        &mut below,
        1,
        Rect::new(20.0, 12.0, 60.0, 38.0),
    );
    slicing.open_inverse(&mut below);
    split_at(
        &mut slicing,
        &mut below,
        2,
        Rect::new(100.0, 60.0, 140.0, 86.0),
    );
    assert!(!slicing.inverse_open);
}

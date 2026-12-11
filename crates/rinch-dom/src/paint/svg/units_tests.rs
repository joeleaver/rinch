//! [`user_units`] on laid-out documents (#3344): the `viewBox`, the
//! transforms from the `<svg>` down and `pathLength` each scale it, and a map
//! that cannot be known answers `None`.

use super::*;
use crate::RinchDocument;
use rinch_core::dom::DomTree;

/// A document holding `<svg viewBox="0 0 50 50">` in a `w`×`w` CSS px box
/// with `markup` inside, laid out; answers it and the element `#t`.
fn doc(w: u32, markup: &str) -> (RinchDocument, RawNodeId) {
    let mut d = RinchDocument::new();
    let body = d.body();
    let host = d.create_element("div");
    d.append_child(body, host);
    d.set_inner_html(
        host,
        &format!(
            "<svg viewBox=\"0 0 50 50\" style=\"display: block; width: {w}px; \
             height: {w}px\">{markup}</svg>"
        ),
    );
    d.resolve_layout(400.0, 400.0);
    let id = crate::testing::query_selector(&d.tree, "#t")[0];
    (d, id)
}

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "expected {b}, got {a}");
}

#[test]
fn the_viewbox_scales_a_user_unit() {
    // 50 user units across 200 CSS px: 4 px a unit.
    let (d, id) = doc(200, r#"<circle id="t" cx="25" cy="25" r="10"/>"#);
    let u = user_units(&d.tree, id).expect("known");
    approx(u.stretch, 4.0);
    assert_eq!(u.dash, Some(1.0));
    assert!(!u.non_scaling_stroke);
}

#[test]
fn every_transform_down_to_the_element_scales_it() {
    // 2 (viewBox) × 3 (group) × 1.5 (the element's own).
    let (d, id) = doc(
        100,
        r#"<g transform="scale(3)"><rect id="t" width="4" height="4" transform="scale(1.5)"/></g>"#,
    );
    approx(user_units(&d.tree, id).expect("known").stretch, 9.0);
}

#[test]
fn a_rotation_does_not_stretch() {
    let (d, id) = doc(
        100,
        r#"<g transform="rotate(30)"><circle id="t" cx="5" cy="5" r="4"/></g>"#,
    );
    approx(user_units(&d.tree, id).expect("known").stretch, 2.0);
}

#[test]
fn path_length_rescales_the_dash() {
    let (d, id) = doc(
        50,
        r#"<circle id="t" cx="25" cy="25" r="20" pathLength="100"/>"#,
    );
    let dash = user_units(&d.tree, id)
        .expect("known")
        .dash
        .expect("measured");
    approx(dash, std::f64::consts::TAU * 20.0 / 100.0);
}

#[test]
fn a_bounding_box_transform_is_not_known() {
    let (d, id) = doc(
        50,
        r#"<circle id="t" cx="25" cy="25" r="20" style="transform-box: fill-box; transform: scale(2)"/>"#,
    );
    assert_eq!(user_units(&d.tree, id), None);
}

#[test]
fn a_non_scaling_stroke_says_so() {
    let (d, id) = doc(
        50,
        r#"<circle id="t" cx="25" cy="25" r="20" vector-effect="non-scaling-stroke"/>"#,
    );
    assert!(user_units(&d.tree, id).expect("known").non_scaling_stroke);
}

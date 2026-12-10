//! The `transform` attribute's grammar, and the CSS it becomes, checked
//! through the cascade: each attribute is set on a `<rect>` and the matrix
//! read back off its computed `transform`.

use super::*;
use rinch_core::dom::{DomContent, DomTree};

/// The computed transform matrix of a `<rect>` whose `transform` attribute
/// is `t`; `None` when the attribute gave it no transform.
fn computed(t: &str) -> Option<[f64; 6]> {
    let mut doc = crate::RinchDocument::new();
    let body = doc.body();
    let svg = doc.create_element("svg");
    let rect = doc.create_element("rect");
    doc.append_child(body, svg);
    doc.append_child(svg, rect);
    doc.set_attribute(rect, "transform", t);
    doc.resolve_layout(100.0, 100.0);
    let tf = &doc.tree.nodes[rect.0].computed_style.transform;
    (!tf.is_none).then_some(tf.matrix)
}

fn assert_coeffs(t: &str, want: [f64; 6]) {
    let got = computed(t).unwrap_or_else(|| panic!("{t:?} should parse"));
    for (g, w) in got.iter().zip(want) {
        // Stylo holds the numbers in `f32`.
        assert!((g - w).abs() < 1e-4, "{t:?}: got {got:?}, want {want:?}");
    }
}

#[test]
fn transform_functions_map_to_svgs_matrices() {
    assert_coeffs("matrix(1 2 3 4 5 6)", [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_coeffs("translate(7)", [1.0, 0.0, 0.0, 1.0, 7.0, 0.0]);
    assert_coeffs("translate(7 -3)", [1.0, 0.0, 0.0, 1.0, 7.0, -3.0]);
    assert_coeffs("scale(2)", [2.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
    assert_coeffs("scale(2, 3)", [2.0, 0.0, 0.0, 3.0, 0.0, 0.0]);
    let (s, c) = 30f64.to_radians().sin_cos();
    assert_coeffs("rotate(30)", [c, s, -s, c, 0.0, 0.0]);
    // About (10, 20): translate(10,20) rotate(30) translate(-10,-20).
    assert_coeffs(
        "rotate(30 10 20)",
        [
            c,
            s,
            -s,
            c,
            10.0 - c * 10.0 + s * 20.0,
            20.0 - s * 10.0 - c * 20.0,
        ],
    );
    let t = 20f64.to_radians().tan();
    assert_coeffs("skewX(20)", [1.0, 0.0, t, 1.0, 0.0, 0.0]);
    assert_coeffs("skewY(20)", [1.0, t, 0.0, 1.0, 0.0, 0.0]);
}

#[test]
fn a_transform_list_multiplies_left_to_right() {
    // translate(5,0) scale(2): x' = 5 + 2x.
    assert_coeffs("translate(5,0) scale(2)", [2.0, 0.0, 0.0, 2.0, 5.0, 0.0]);
    // scale(2) translate(5,0): x' = 2(x + 5).
    assert_coeffs("scale(2),translate(5,0)", [2.0, 0.0, 0.0, 2.0, 10.0, 0.0]);
    assert_coeffs(" scale(2)translate(5) ", [2.0, 0.0, 0.0, 2.0, 10.0, 0.0]);
}

#[test]
fn transform_numbers_follow_svgs_grammar() {
    assert_coeffs("translate(10-5)", [1.0, 0.0, 0.0, 1.0, 10.0, -5.0]);
    assert_coeffs("translate(.5.25)", [1.0, 0.0, 0.0, 1.0, 0.5, 0.25]);
    assert_coeffs("translate(1e1,+2.)", [1.0, 0.0, 0.0, 1.0, 10.0, 2.0]);
    assert_coeffs("translate(1E-1 , 3)", [1.0, 0.0, 0.0, 1.0, 0.1, 3.0]);
    assert_coeffs("translate ( 1 2 )", [1.0, 0.0, 0.0, 1.0, 1.0, 2.0]);
}

#[test]
fn an_unparsable_transform_is_ignored() {
    for t in [
        "translate(1,2,3)",
        "rotate(1 2)",
        "matrix(1 2 3 4 5)",
        "translate()",
        "translate(,1)",
        "translate(1,)",
        "translate(1,,2)",
        "translate(1",
        "translate 1",
        "Translate(1)",
        "skewx(1)",
        "translate(1) bogus(2)",
        "translate(1),",
        "translate(1px)",
        "translate(e1)",
        "translate(.)",
        "translate(1 2 3 4 5 6 7)",
        "translate(1e999)",
        // CSS's grammar is not the attribute's.
        "rotate(45deg)",
    ] {
        assert!(
            parse_svg_transform(t).is_none() || css(t).is_none(),
            "{t:?}"
        );
        assert_eq!(computed(t), None, "{t:?} should leave no transform");
    }
}

#[test]
fn the_list_stays_functions() {
    assert_eq!(css("").as_deref(), Some("none"));
    assert_eq!(
        css("rotate(30) translate(1.5, -2)").as_deref(),
        Some("rotate(30deg) translate(1.5px, -2px)")
    );
    assert_eq!(
        css("rotate(90 5 6)").as_deref(),
        Some("translate(5px, 6px) rotate(90deg) translate(-5px, -6px)")
    );
    assert_eq!(
        parse_svg_transform("skewX(10) scale(2 3)"),
        Some(vec![
            SvgTransformFn::SkewX(10.0),
            SvgTransformFn::Scale(2.0, 3.0)
        ])
    );
}

/// The `<svg>`'s own `transform` attribute is no hint: the `<svg>` is a box,
/// transformed by CSS.
#[test]
fn the_svgs_own_attribute_is_not_mapped() {
    assert!(!crate::svg_hints::maps_attribute("svg", "transform"));
    assert!(crate::svg_hints::maps_attribute("g", "transform"));
    assert!(crate::svg_hints::maps_attribute("circle", "transform"));
    assert!(!crate::svg_hints::maps_attribute("div", "transform"));
}

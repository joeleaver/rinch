//! Unit tests of the SVG painter's parsers.

use super::geometry::*;

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "expected {a} ≈ {b}");
}

fn coeffs(t: &str) -> [f64; 6] {
    parse_svg_transform(t)
        .unwrap_or_else(|| panic!("{t:?} should parse"))
        .as_coeffs()
}

fn assert_coeffs(t: &str, want: [f64; 6]) {
    let got = coeffs(t);
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-9, "{t:?}: got {got:?}, want {want:?}");
    }
}

#[test]
fn transform_functions_map_to_svgs_matrices() {
    assert_coeffs("", [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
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
fn an_unparsable_transform_is_none() {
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
    ] {
        assert!(parse_svg_transform(t).is_none(), "{t:?} should not parse");
    }
}

/// The pixel fixture cannot tell `inf` from `f64`'s 1.6e16 (both shear the
/// shape out of sight), so the pole is pinned here.
#[test]
fn a_skew_of_ninety_degrees_is_not_finite() {
    for t in ["skewX(90)", "skewY(-90)", "skewX(270)"] {
        assert!(!coeffs(t).iter().all(|c| c.is_finite()), "{t}");
    }
    assert!(coeffs("skewX(89.9)").iter().all(|c| c.is_finite()));
}

#[test]
fn radii_follow_svg2s_auto_rule() {
    assert_eq!(resolve_radii(None, None), (0.0, 0.0));
    assert_eq!(resolve_radii(Some(3.0), None), (3.0, 3.0));
    assert_eq!(resolve_radii(None, Some(4.0)), (4.0, 4.0));
    assert_eq!(resolve_radii(Some(3.0), Some(4.0)), (3.0, 4.0));
}

#[test]
fn default_aspect_uniform_scales_and_centers() {
    // Square viewBox in a wide container — content should fit by height
    // and be centered horizontally.
    let (sx, sy, tx, ty) =
        viewbox_to_box_transform((0.0, 0.0, 100.0, 100.0), (0.0, 0.0, 400.0, 200.0), None);
    approx(sx, 2.0); // min(400/100, 200/100) = 2.0
    approx(sy, 2.0);
    approx(tx, 100.0); // (400 - 200) / 2 = 100
    approx(ty, 0.0);
}

#[test]
fn aspect_none_stretches_independently() {
    // The use case in rawdaw's arrangement: a 24:100 viewBox painting a
    // long horizontal gridline strip. Without "none" support, the lines
    // bunch into the center; with it, they fill the full width.
    let (sx, sy, tx, ty) = viewbox_to_box_transform(
        (0.0, 0.0, 24.0, 100.0),
        (0.0, 0.0, 1600.0, 150.0),
        Some("none"),
    );
    approx(sx, 1600.0 / 24.0);
    approx(sy, 1.5);
    approx(tx, 0.0);
    approx(ty, 0.0);
}

#[test]
fn aspect_none_honors_layout_origin_and_vb_offset() {
    // Layout starts at (10, 20); viewBox starts at (5, 5). Both contribute
    // to the translate.
    let (sx, sy, tx, ty) = viewbox_to_box_transform(
        (5.0, 5.0, 100.0, 100.0),
        (10.0, 20.0, 400.0, 200.0),
        Some("none"),
    );
    approx(sx, 4.0);
    approx(sy, 2.0);
    approx(tx, 10.0 - 5.0 * 4.0); // -10
    approx(ty, 20.0 - 5.0 * 2.0); // 10
}

#[test]
fn unknown_aspect_string_falls_back_to_default() {
    // Anything other than literal "none" — including the SVG default
    // `xMidYMid meet` — uses uniform scale. The current implementation
    // doesn't distinguish among the nine alignment modes; this test
    // pins that behavior so future spec-completion changes have a
    // baseline to update.
    let (sx_a, sy_a, tx_a, ty_a) =
        viewbox_to_box_transform((0.0, 0.0, 100.0, 100.0), (0.0, 0.0, 400.0, 200.0), None);
    let (sx_b, sy_b, tx_b, ty_b) = viewbox_to_box_transform(
        (0.0, 0.0, 100.0, 100.0),
        (0.0, 0.0, 400.0, 200.0),
        Some("xMidYMid meet"),
    );
    approx(sx_a, sx_b);
    approx(sy_a, sy_b);
    approx(tx_a, tx_b);
    approx(ty_a, ty_b);
}

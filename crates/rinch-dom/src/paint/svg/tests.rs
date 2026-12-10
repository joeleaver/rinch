//! Unit tests of the SVG painter's parsers. The `transform` attribute's are
//! `crate::svg_hints`'s.

use super::geometry::*;

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "expected {a} ≈ {b}");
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

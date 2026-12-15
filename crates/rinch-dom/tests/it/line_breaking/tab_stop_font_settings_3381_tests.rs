//! #3381: a tab stop is a number of the block's spaces (#1122), and a
//! `font-variation-settings` that changes the space's advance moves the stops.
//!
//! `TabStops::of_block` measures the space with the IFC root's style, which
//! carries `ComputedStyle::font_settings` since #3305. The face is the
//! generated "Rinch Axis Test" (`assets/fonts/axis-test`), whose space is 250
//! units at `wght` 400 and 500 at 900. Chrome 159 on the same markup (the face
//! loaded with `@font-face`, `font-size: 16px`, `white-space: pre`, `\tx`)
//! puts the `x` at 32px by default and at 64px under
//! `font-variation-settings: "wght" 900` (and under `font-weight: 900`, which
//! fontique turns into the same axis value).

use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::text_query::dom_cursor_to_ifc_offset;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");

/// The caret x after the tab of `\tx` in a `white-space: pre` block styled
/// `style`, set in the axis face at 16px.
fn x_after_tab(style: &str) -> f32 {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut d = RinchDocument::new();
    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(AXIS)),
        Some(FontInfoOverride {
            family_name: Some("AxisFace"),
            ..Default::default()
        }),
    );
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    let c: NodeId = d.create_element("div");
    d.set_attribute(
        c,
        "style",
        &format!("font: 16px/24px AxisFace; width: 600px; white-space: pre; {style}"),
    );
    d.append_child(body, c);
    d.set_inner_html(c, "\tx");
    d.resolve_layout(800.0, 600.0);
    let text = d.tree.get(c.0).unwrap().children[0];
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let flat = dom_cursor_to_ifc_offset(&il.text_ranges, text, 1).unwrap();
    d.query_caret_position(c.0, flat).unwrap().0
}

#[track_caller]
fn assert_near(got: f32, chrome: f32) {
    assert!(
        (got - chrome).abs() <= 0.05,
        "got {got}, Chrome 159 {chrome}"
    );
}

#[test]
fn the_default_space_sets_the_stops() {
    // 8 spaces of 4px.
    assert_near(x_after_tab(""), 32.0);
}

#[test]
fn a_variation_that_widens_the_space_moves_the_stops() {
    // 8 spaces of 8px.
    assert_near(x_after_tab("font-variation-settings: \"wght\" 900"), 64.0);
}

#[test]
fn a_weight_on_the_same_axis_moves_them_too() {
    assert_near(x_after_tab("font-weight: 900"), 64.0);
}

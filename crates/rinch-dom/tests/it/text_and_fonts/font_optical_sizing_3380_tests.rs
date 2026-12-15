//! #3380: `font-optical-sizing: auto`, the initial value, sets a face's `opsz`
//! axis to the font size, as Chrome does (CSS Fonts 4 §5.4); `none` leaves the
//! face at its default optical size, and a `font-variation-settings` naming
//! `opsz` wins over either.
//!
//! The face is the generated "Rinch Axis Test" (`assets/fonts/axis-test`):
//! `a` is 500 units at `opsz` 8, the axis default, and 1000 at 72, linearly
//! between; `x` does not move. Chrome 159 on the same face (loaded with
//! `@font-face`, one `a` in an inline box, its width read with
//! `getBoundingClientRect`) gives the widths each test names. Chrome's 11.890625
//! at 20px is opsz 20 (593.75 units) to its 1/64px layout unit; parley's shaper
//! rounds the same advance to 594 units, 11.88px.

use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::text_query::dom_cursor_to_ifc_offset;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");

/// A document with the axis face registered as "AxisFace", and a block
/// styled `style` holding `html`, laid out.
fn mount(style: &str, html: &str) -> (RinchDocument, NodeId) {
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
        &format!("font: 20px/30px AxisFace; width: 600px; {style}"),
    );
    d.append_child(body, c);
    d.set_inner_html(c, html);
    d.resolve_layout(800.0, 600.0);
    (d, c)
}

/// The caret x after the first `chars` characters of the block's text,
/// which starts in its first child.
fn caret_x(d: &RinchDocument, c: NodeId, chars: usize) -> f32 {
    let text = d.tree.get(c.0).unwrap().children[0];
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let flat = dom_cursor_to_ifc_offset(&il.text_ranges, text, chars).unwrap();
    d.query_caret_position(c.0, flat).unwrap().0
}

/// The advance of one `a` in a block styled `style`.
fn a_width(style: &str) -> f32 {
    let (d, c) = mount(style, "a");
    caret_x(&d, c, 1)
}

#[track_caller]
fn assert_near(got: f32, chrome: f32) {
    assert!(
        (got - chrome).abs() <= 0.05,
        "got {got}, Chrome 159 {chrome}"
    );
}

#[test]
fn auto_sets_the_optical_size_to_the_font_size() {
    assert_near(a_width(""), 11.890625);
    assert_near(a_width("font-size: 40px"), 30.0);
}

#[test]
fn none_keeps_the_faces_default_optical_size() {
    assert_near(a_width("font-optical-sizing: none"), 10.0);
}

#[test]
fn a_size_past_the_axis_is_clamped_to_it() {
    assert_near(a_width("font-size: 4px"), 2.0);
    assert_near(a_width("font-size: 100px"), 100.0);
}

#[test]
fn font_variation_settings_naming_opsz_wins() {
    assert_near(a_width("font-variation-settings: \"opsz\" 72"), 20.0);
    // Under `none` too.
    assert_near(
        a_width("font-optical-sizing: none; font-variation-settings: \"opsz\" 72"),
        20.0,
    );
}

#[test]
fn a_glyph_without_the_axis_does_not_move() {
    let (d, c) = mount("", "x");
    assert_near(caret_x(&d, c, 1), 10.0);
}

#[test]
fn an_inline_span_takes_its_own_value() {
    // The face has no kerning, so the two advances add: Chrome's 11.890625
    // for the paragraph's `a`, then 10 for the span's.
    let (d, c) = mount("", "a<span style=\"font-optical-sizing: none\">a</span>a");
    assert_near(caret_x(&d, c, 1), 11.890625);
    let span = d.tree.get(c.0).unwrap().children[1];
    let span_text = d.tree.get(span).unwrap().children[0];
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let after_span = dom_cursor_to_ifc_offset(&il.text_ranges, span_text, 1).unwrap();
    assert_near(
        d.query_caret_position(c.0, after_span).unwrap().0,
        21.890625,
    );
}

#[test]
fn a_shrink_to_fit_box_is_measured_at_the_optical_size() {
    // A float's width is its text's max-content width, from the text leaf's
    // own measure rather than the IFC's. rinch rounds a box to whole pixels
    // (Taffy's rounding), so the text is eight `a`s: Chrome 159's 95.125
    // (8 × 11.890625) is 95, and 80 under `none`; at the default optical
    // size the auto box would be 80 too.
    let (d, c) = mount("float: left; width: auto", "aaaaaaaa");
    assert_eq!(d.tree.get(c.0).unwrap().layout.width, 95.0);
    let (d, c) = mount(
        "float: left; width: auto; font-optical-sizing: none",
        "aaaaaaaa",
    );
    assert_eq!(d.tree.get(c.0).unwrap().layout.width, 80.0);
}

#[test]
fn a_restyle_between_auto_and_none_reshapes() {
    let (mut d, c) = mount("", "a");
    assert_near(caret_x(&d, c, 1), 11.890625);
    d.set_attribute(
        c,
        "style",
        "font: 20px/30px AxisFace; width: 600px; font-optical-sizing: none",
    );
    d.resolve_layout(800.0, 600.0);
    assert_near(caret_x(&d, c, 1), 10.0);
    d.set_attribute(c, "style", "font: 20px/30px AxisFace; width: 600px");
    d.resolve_layout(800.0, 600.0);
    assert_near(caret_x(&d, c, 1), 11.890625);
}

#[test]
fn an_auto_span_inside_a_none_block() {
    let (d, c) = mount(
        "font-optical-sizing: none",
        "a<span style=\"font-optical-sizing: auto\">a</span>",
    );
    assert_near(caret_x(&d, c, 1), 10.0);
    let span = d.tree.get(c.0).unwrap().children[1];
    let span_text = d.tree.get(span).unwrap().children[0];
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let after_span = dom_cursor_to_ifc_offset(&il.text_ranges, span_text, 1).unwrap();
    assert_near(
        d.query_caret_position(c.0, after_span).unwrap().0,
        21.890625,
    );
}

#[test]
fn a_layout_built_at_a_device_scale_keeps_the_css_optical_size() {
    // `ComputedStyle::build_parley_layout`, which shapes a form control's
    // value and a `<select>`'s label, at scale 2: the `a` is twice its CSS
    // advance at opsz 20 (2 × 11.88), not the opsz-40 one (2 × 15).
    let (mut d, c) = mount("", "a");
    let style = d.tree.get(c.0).unwrap().computed_style.clone();
    let mut layout_cx = parley::LayoutContext::new();
    let layout = style.build_parley_layout("a", 2.0, &mut d.font_cx, &mut layout_cx, None);
    assert_near(layout.width(), 2.0 * 11.88);
}

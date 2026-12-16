//! #3700: `font-size-adjust` sets the size an element's text is drawn at, for
//! each font on its own, fallback fonts included. Before the fix only the
//! `ex`/`ch` units read the adjusted size (#3687); the text was shaped at the
//! computed size.
//!
//! The faces are the generated "Rinch Axis Test" (`assets/fonts/axis-test`:
//! its `x` and `0`... see `font_metric_units_opsz_3449_tests.rs`; it has no
//! `b`) and the bundled Inter. Expected values are Chrome 159.0.8154.58's
//! (Linux, headless), the faces loaded with `@font-face`, each case a block
//! styled `font-size: 20px; white-space: pre; <style>` holding a span of a
//! thousand `x`s, whose width is read with `getBoundingClientRect` (divided
//! by 100 here, for ten), and the block's height:
//!
//! | family | style | 1000 `x` | height |
//! |---|---|---|---|
//! | AxisFace | | 9999.984375 | 20 |
//! | AxisFace | `font-size-adjust: 0.6` | 11023.421875 | 22 |
//! | AxisFace | the same, `font-optical-sizing: none` | 11999.984375 | 24 |
//! | AxisFace | the same, `font-variation-settings: "opsz" 72` | 8562.453125 | |
//! | AxisFace | the same, `line-height: 1.5` | | 30 |
//! | InterT | | 10917.96875 | 24 |
//! | InterT | `font-size-adjust: 0.6` | 11992.71875 | 26 |
//! | InterT | `font-size-adjust: cap-height 0.6` | 8998.796875 | |
//! | InterT | `font-size-adjust: ic-height 0.9` | 9826.171875 | |
//! | AxisFace | `font-size-adjust: ch-width 0.5` | 10414.015625 | |
//! | AxisFace | the same, `font-weight: 900` | 7726.5625 | |
//! | AxisFace | the same, `font-variation-settings: "wght" 900` | 7726.5625 | |
//! | AxisFace | `font-size-adjust: ic-width 0.9` | 8999.953125 | |
//!
//! Text in `font-family: AxisFace, InterT` that the axis face has no glyph
//! for is Inter's, adjusted on Inter's own x-height: four `b`s are 53.8125px
//! wide at `0.6`, as in `InterT` alone (48.984375 unadjusted), and `xxbb`
//! 48.953125; a line of one `b` is 26px tall, Inter's adjusted line.
//!
//! The opsz-72 row is drawn at 17.140625px, the x-height at that optical size
//! being 700 units: Chrome draws the same thousand `x`s at `font-size:
//! 17.140625px` itself, its advances rounded at that size, which rinch's are
//! not (0.08px over ten `x`s).

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::text_query::dom_cursor_to_ifc_offset;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

/// A document holding a block styled `font-size: 20px; white-space: pre;
/// {style}` with `text` in it, laid out.
fn mount(style: &str, text: &str) -> (RinchDocument, NodeId) {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT")] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
    }
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    let c: NodeId = d.create_element("div");
    d.set_attribute(
        c,
        "style",
        &format!("font-size: 20px; white-space: pre; {style}"),
    );
    d.append_child(body, c);
    let t = d.create_text(text);
    d.append_child(c, t);
    d.resolve_layout(800.0, 600.0);
    (d, c)
}

/// The width of `text` in a block styled `style`: the caret x after it.
fn width(style: &str, text: &str) -> f32 {
    let (d, c) = mount(style, text);
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let node = d.tree.get(c.0).unwrap().children[0];
    let flat = dom_cursor_to_ifc_offset(&il.text_ranges, node, text.chars().count()).unwrap();
    d.query_caret_position(c.0, flat).unwrap().0
}

/// The height of a block styled `style` holding `text`.
fn height(style: &str, text: &str) -> f32 {
    let (d, c) = mount(style, text);
    d.query_node_layout(c.0).unwrap().3
}

/// Ten `x`s in `font-family: {family}; {style}` against Chrome's thousand.
#[track_caller]
fn assert_ten_x(family: &str, style: &str, chrome_thousand: f64) {
    let got = width(&format!("font-family: {family}; {style}"), "xxxxxxxxxx");
    let chrome = (chrome_thousand / 100.0) as f32;
    assert!(
        (got - chrome).abs() <= 0.1,
        "{family} `{style}`: got {got}, Chrome 159 {chrome}"
    );
}

#[track_caller]
fn assert_near(got: f32, chrome: f32) {
    assert!(
        (got - chrome).abs() <= 0.05,
        "got {got}, Chrome 159 {chrome}"
    );
}

#[test]
fn text_is_drawn_at_the_adjusted_size() {
    assert_ten_x("AxisFace", "", 9999.984375);
    assert_ten_x("AxisFace", "font-size-adjust: 0.6", 11023.421875);
    assert_ten_x("InterT", "", 10917.96875);
    assert_ten_x("InterT", "font-size-adjust: 0.6", 11992.71875);
}

#[test]
fn the_aspect_is_read_where_the_font_is_drawn() {
    let adjusted = "font-size-adjust: 0.6";
    assert_ten_x(
        "AxisFace",
        &format!("{adjusted}; font-optical-sizing: none"),
        11999.984375,
    );
    assert_ten_x(
        "AxisFace",
        &format!(r#"{adjusted}; font-variation-settings: "opsz" 72"#),
        8562.453125,
    );
    let ch = "font-size-adjust: ch-width 0.5";
    assert_ten_x("AxisFace", ch, 10414.015625);
    assert_ten_x("AxisFace", &format!("{ch}; font-weight: 900"), 7726.5625);
    assert_ten_x(
        "AxisFace",
        &format!(r#"{ch}; font-variation-settings: "wght" 900"#),
        7726.5625,
    );
}

#[test]
fn each_basis_sizes_the_text() {
    assert_ten_x("InterT", "font-size-adjust: cap-height 0.6", 8998.796875);
    assert_ten_x("InterT", "font-size-adjust: ic-height 0.9", 9826.171875);
    assert_ten_x("AxisFace", "font-size-adjust: ic-width 0.9", 8999.953125);
}

#[test]
fn a_fallback_font_is_adjusted_on_its_own_aspect() {
    let stack = "font-family: AxisFace, InterT";
    assert_near(width(stack, "bbbb"), 48.984375);
    assert_near(
        width(&format!("{stack}; font-size-adjust: 0.6"), "bbbb"),
        53.8125,
    );
    assert_near(
        width("font-family: InterT; font-size-adjust: 0.6", "bbbb"),
        53.8125,
    );
    assert_near(
        width(&format!("{stack}; font-size-adjust: 0.6"), "xxbb"),
        48.953125,
    );
}

#[test]
fn a_normal_line_grows_with_the_used_size() {
    assert_eq!(height("font-family: AxisFace", "x"), 20.0);
    assert_eq!(
        height("font-family: AxisFace; font-size-adjust: 0.6", "x"),
        22.0
    );
    assert_eq!(height("font-family: InterT", "x"), 24.0);
    assert_eq!(
        height("font-family: InterT; font-size-adjust: 0.6", "x"),
        26.0
    );
    assert_eq!(
        height("font-family: AxisFace, InterT; font-size-adjust: 0.6", "b"),
        26.0
    );
}

#[test]
fn a_line_height_number_keeps_the_computed_size() {
    assert_eq!(
        height(
            "font-family: AxisFace; font-size-adjust: 0.6; line-height: 1.5",
            "x"
        ),
        30.0
    );
}

#[test]
fn a_span_takes_its_own_adjustment() {
    // Two `x`s at 20px, then two at the adjusted 22.046875px (Chrome's
    // thousand: 9999.984375 and 11023.421875).
    let (mut d, c) = mount("font-family: AxisFace", "xx");
    let span: NodeId = d.create_element("span");
    d.set_attribute(span, "style", "font-size-adjust: 0.6");
    let t = d.create_text("xx");
    d.append_child(span, t);
    d.append_child(c, span);
    d.resolve_layout(800.0, 600.0);
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let flat = dom_cursor_to_ifc_offset(&il.text_ranges, t.0, 2).unwrap();
    assert_near(d.query_caret_position(c.0, flat).unwrap().0, 42.046875);
}

#[test]
fn a_spans_rect_is_its_fonts_adjusted_box() {
    // A flowed span's rect is its font's ascent and descent at the used size:
    // Chrome 159's span of an `x` in a `20px/50px` block is 20px high in the
    // axis face, 22px at `font-size-adjust: 0.6`; Inter's 24 and 26.
    // Restyled in one document, so a font box cached unadjusted cannot answer
    // for the adjusted one.
    for (family, plain, adjusted) in [("AxisFace", 20.0, 22.0), ("InterT", 24.0, 26.0)] {
        let (mut d, c) = mount("line-height: 50px", "a");
        let span: NodeId = d.create_element("span");
        d.set_attribute(span, "style", &format!("font-family: {family}"));
        let t = d.create_text("x");
        d.append_child(span, t);
        d.append_child(c, span);
        d.resolve_layout(800.0, 600.0);
        assert_near(d.bounding_rect(span).unwrap().height, plain);
        d.set_attribute(
            span,
            "style",
            &format!("font-family: {family}; font-size-adjust: 0.6"),
        );
        d.resolve_layout(800.0, 600.0);
        assert_near(d.bounding_rect(span).unwrap().height, adjusted);
    }
}

#[test]
fn a_text_field_is_sized_in_its_fonts_adjusted_size() {
    // `<input size=10>` at `font-size: 20px; padding: 0; border: 0`: Chrome
    // 159's is 183px wide in Inter and 200 at `font-size-adjust: 0.6`, the
    // axis face's 90 (rinch: 89, with or without #3700) and 95. Restyled in
    // one document, so metrics cached unadjusted cannot answer for the
    // adjusted field. (Its height, a `line-height: normal` line, is #3720.)
    for (family, plain, adjusted) in [("InterT", 183.0, 200.0), ("AxisFace", 89.0, 95.0)] {
        let (mut d, c) = mount("", "");
        let input: NodeId = d.create_element("input");
        d.set_attribute(input, "size", "10");
        let field = |adjust: &str| {
            format!("font-family: {family}; font-size: 20px; padding: 0; border: 0; {adjust}")
        };
        d.set_attribute(input, "style", &field(""));
        d.append_child(c, input);
        d.resolve_layout(800.0, 600.0);
        let width = |d: &RinchDocument| d.tree.get(input.0).unwrap().layout.width;
        assert_eq!(width(&d), plain, "{family}");
        d.set_attribute(input, "style", &field("font-size-adjust: 0.6"));
        d.resolve_layout(800.0, 600.0);
        assert_eq!(width(&d), adjusted, "{family} at 0.6");
    }
}

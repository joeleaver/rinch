//! #3687: `font-width` (`font-stretch`) chooses the face that `ex`, `ch` and
//! an element's text use, and `font-size-adjust` sets the size the units read
//! the first available font at. Before the fix the metrics were keyed on the
//! family, weight and style only and read at the computed size, and no text
//! was shaped with a width, so a family's condensed face was never chosen.
//!
//! The faces are the generated "Rinch Axis Test" (`assets/fonts/axis-test`,
//! see `font_metric_units_opsz_3449_tests.rs`: its `x` is 500 units on every
//! axis, its x-height 500 to 700 units and its `0` 400 to 800 along `opsz`
//! 8-72) and the bundled Inter (x-height 0.545898 em). "Wide" is a family of
//! the axis face at `100%` and Inter at `75%`. Expected widths are Chrome
//! 159.0.8154.58's (Linux, headless): the faces loaded with `@font-face`
//! (Wide's with `font-stretch` descriptors), one block per case styled
//! `font-size: 20px; <style>; width: 10ex` (or `10ch`), its width read with
//! `getBoundingClientRect`:
//!
//! | family | style | `10ex` | `10ch` |
//! |---|---|---|---|
//! | AxisFace | | 107.59375 | 94.984375 |
//! | InterT | | 109.171875 | 126.171875 |
//! | Wide | | 107.59375 | 94.984375 |
//! | Wide | `font-stretch: 75%` | 109.171875 | 126.171875 |
//! | Wide | `font-stretch: condensed` (`75%`), `87.5%` | 109.171875 | 126.171875 |
//! | Wide | `font-stretch: 150%` | 107.59375 | 94.984375 |
//! | AxisFace | `font-size-adjust: 0.6` | 119.9375 | 107.578125 |
//! | InterT | `font-size-adjust: 0.6` | 119.984375 | 138.578125 |
//! | AxisFace | the same, `font-optical-sizing: none` | 120 | 95.984375 |
//! | AxisFace | the same, `font-variation-settings: "opsz" 72` | 119.96875 | 136.984375 |
//! | InterT | `font-size-adjust: from-font` | 109.171875 | 126.171875 |
//! | InterT | `font-size-adjust: ch-width 0.6` | 103.828125 | 119.953125 |
//! | InterT | `font-size-adjust: cap-height 0.6` | 90.015625 | 103.984375 |
//! | AxisFace | `font-size-adjust: ch-width 0.5` | 112.46875 | 99.96875 |
//! | AxisFace | `font-size-adjust: ch-width 0.659` | 144.28125 | 132.796875 |
//! | AxisFace | `font-size-adjust: ch-width 0.659375` | 144.65625 | 133.453125 |
//! | AxisFace | the same, `font-weight: 900` | 80.84375 | 99.96875 |
//! | AxisFace | the same, `font-variation-settings: "wght" 900` | 80.84375 | 99.96875 |
//! | AxisFace | `font-size-adjust: ic-width 0.9` | 95.578125 | 83.328125 |
//! | AxisFace | `font-size-adjust: cap-height 0.9` | 118.859375 | 106.515625 |
//!
//! `10em` is 200 in every row: the adjustment changes the used size, not the
//! computed one. A thousand `x`s in a `white-space: pre` span give the used
//! size Chrome adjusted to (the `x` is half an em): 22.046875px for the axis
//! face at `0.6` (whole 1/64 px; the x-height is read at the optical size of
//! the used size itself, 544 units), 21.96875 for Inter, 24 under
//! `font-optical-sizing: none` (the x-height at the default optical size is
//! 500 units). Text in `Wide` at `font-stretch: 75%` is Inter's: four `x`s are
//! 43.671875px wide, the axis face's 40.
//!
//! Under an adjustment rinch's units are within 1/64px of Chrome's
//! ([`assert_adjusted`]), as Chrome reads them (#3833): the heights at the
//! effective size, whole hundredths of a px, and the advances as FreeType's
//! linear advances at that size in whole 1/64 px, where the text is drawn.
//! Inter's `10ex` at `0.6` is 119.984375, 10 x-heights at the effective
//! 21.98px, while its `10ch` and its text are at 21.96875px. Reading every
//! unit at the drawn size left Inter's `10ex` 0.06px short.

use parley::fontique::{Blob, FontInfoOverride, FontWidth};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;
use rinch_dom::text_query::dom_cursor_to_ifc_offset;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    for (bytes, family, width) in [
        (AXIS, "AxisFace", None),
        (INTER, "InterT", None),
        (AXIS, "Wide", Some(FontWidth::NORMAL)),
        (INTER, "Wide", Some(FontWidth::CONDENSED)),
    ] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                width,
                ..Default::default()
            }),
        );
    }
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

fn block(d: &mut RinchDocument, parent: NodeId, style: &str) -> NodeId {
    let b: NodeId = d.create_element("div");
    d.set_attribute(b, "style", &format!("height: 1px; {style}"));
    d.append_child(parent, b);
    b
}

fn width(d: &RinchDocument, b: NodeId) -> f32 {
    match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

/// `10<unit>` for each unit, in blocks styled `font-size: 20px; {style}`, in a
/// parent styled `parent`.
fn units_in(parent: &str, style: &str, units: &[&str]) -> Vec<f32> {
    let mut d = doc();
    let body = d.body();
    let parent = block(&mut d, body, &format!("height: auto; {parent}"));
    let blocks: Vec<NodeId> = units
        .iter()
        .map(|unit| {
            let style = format!("font-size: 20px; {style}; width: 10{unit}");
            block(&mut d, parent, &style)
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    blocks.iter().map(|&b| width(&d, b)).collect()
}

/// `10ex` and `10ch` in blocks styled `font-size: 20px; {style}`.
fn ex_ch(style: &str) -> (f32, f32) {
    let w = units_in("", style, &["ex", "ch"]);
    (w[0], w[1])
}

/// Exactly Chrome's: the width rounded down to its 1/64px layout unit, the
/// units read at Chrome's sizes (#3847; before, the axis face's `10ch` was
/// 95, the hmtx fraction of 20px, where Chrome's is 94.984375). Chrome's
/// widths are written as it reports them, which an `f32` holds exactly but
/// clippy reads as too precise.
#[track_caller]
fn assert_chrome(got: (f32, f32), chrome: (f64, f64)) {
    let near = |g: f32, c: f64| (f64::from(g) * 64.0).floor() == c * 64.0;
    assert!(
        near(got.0, chrome.0) && near(got.1, chrome.1),
        "(10ex, 10ch): got {got:?}, Chrome 159 {chrome:?}"
    );
}

/// Within 1/64px, the layout unit Chrome's lengths are rounded down to: the
/// units under a `font-size-adjust` (module docs).
#[track_caller]
fn assert_adjusted(got: (f32, f32), chrome: (f64, f64)) {
    let near = |g: f32, c: f64| (f64::from(g) - c).abs() <= 1.0 / 64.0;
    assert!(
        near(got.0, chrome.0) && near(got.1, chrome.1),
        "(10ex, 10ch): got {got:?}, Chrome 159 {chrome:?}"
    );
}

#[test]
fn font_width_chooses_the_face_the_units_read() {
    assert_chrome(ex_ch("font-family: Wide"), (107.59375, 94.984375));
    assert_chrome(
        ex_ch("font-family: Wide; font-stretch: 75%"),
        (109.171875, 126.171875),
    );
    // The `font-width` spelling, and widths matched to the narrower face.
    assert_chrome(
        ex_ch("font-family: Wide; font-width: 75%"),
        (109.171875, 126.171875),
    );
    assert_chrome(
        ex_ch("font-family: Wide; font-stretch: condensed"),
        (109.171875, 126.171875),
    );
    assert_chrome(
        ex_ch("font-family: Wide; font-stretch: 87.5%"),
        (109.171875, 126.171875),
    );
    // Wider than every face: the widest.
    assert_chrome(
        ex_ch("font-family: Wide; font-stretch: 150%"),
        (107.59375, 94.984375),
    );
}

#[test]
fn an_inherited_font_width_chooses_the_face_too() {
    let w = units_in("font-family: Wide; font-stretch: 75%", "", &["ex", "ch"]);
    assert_chrome((w[0], w[1]), (109.171875, 126.171875));
}

/// A document holding a block styled `font: 20px Wide; {style}` with `html`
/// in it, laid out.
fn mount(style: &str, html: &str) -> (RinchDocument, NodeId) {
    let mut d = doc();
    let body = d.body();
    let c = block(
        &mut d,
        body,
        &format!("height: auto; font: 20px/30px Wide; {style}"),
    );
    d.set_inner_html(c, html);
    d.resolve_layout(800.0, 600.0);
    (d, c)
}

/// The caret x after the first `chars` characters of `text`, a text node of
/// the block `c`.
fn caret_x(d: &RinchDocument, c: NodeId, text: u64, chars: usize) -> f32 {
    let il = d.tree.get(c.0).unwrap().text_layout.as_ref().unwrap();
    let flat = dom_cursor_to_ifc_offset(&il.text_ranges, text, chars).unwrap();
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
fn text_is_shaped_in_the_face_its_width_chooses() {
    let (d, c) = mount("", "xxxx");
    let text = d.tree.get(c.0).unwrap().children[0];
    assert_near(caret_x(&d, c, text, 4), 40.0);
    let (d, c) = mount("font-stretch: 75%", "xxxx");
    let text = d.tree.get(c.0).unwrap().children[0];
    assert_near(caret_x(&d, c, text, 4), 43.671875);
}

#[test]
fn a_span_takes_its_own_width() {
    // The axis face's `x` (10px), then Inter's (10.917969).
    let (d, c) = mount("", "x<span style=\"font-stretch: 75%\">x</span>");
    let span = d.tree.get(c.0).unwrap().children[1];
    let span_text = d.tree.get(span).unwrap().children[0];
    assert_near(caret_x(&d, c, span_text, 1), 20.917969);
}

#[test]
fn a_shrink_to_fit_box_is_measured_in_that_face() {
    // A float's width is its text's max-content width, from the text leaf's
    // own measure; rinch rounds a box to whole pixels, so Chrome's 43.671875
    // is 44, and the axis face's four `x`s 40.
    let (d, c) = mount("float: left; font-stretch: 75%", "xxxx");
    assert_eq!(d.tree.get(c.0).unwrap().layout.width, 44.0);
    let (d, c) = mount("float: left", "xxxx");
    assert_eq!(d.tree.get(c.0).unwrap().layout.width, 40.0);
}

#[test]
fn font_size_adjust_scales_the_first_available_font() {
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: 0.6"),
        (119.9375, 107.578125),
    );
    assert_adjusted(
        ex_ch("font-family: InterT; font-size-adjust: 0.6"),
        (119.984375, 138.578125),
    );
    // The `em` is the computed size's.
    let em = units_in("", "font-family: InterT; font-size-adjust: 0.6", &["em"]);
    assert_eq!(em, [200.0]);
}

/// Under `font-optical-sizing: auto` the used size is Chrome 159's three
/// steps from the computed size, not the fixed point (#3782). The axis face's
/// `0` grows from 400 to 800 units along `opsz` 8-72, so its aspect moves fast
/// with the size: `ch-width 0.659` steps 27.73, 25.17, 25.94, and Chrome's
/// text and `ch` are at 25.9375px (a hundred `0`s 1328.015625px wide, the `0`
/// 512 units), where the fixed point is 25.78125px and `10ch` 131.75.
#[test]
fn an_adjusted_size_is_chromes_three_steps() {
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: ch-width 0.659"),
        (144.28125, 132.796875),
    );
    let ch = |factor: &str| {
        ex_ch(&format!(
            "font-family: AxisFace; font-size-adjust: ch-width {factor}"
        ))
        .1
    };
    for (factor, chrome) in [
        ("0.659", 132.796875),
        ("0.659375", 133.453125),
        ("0.5", 99.96875),
    ] {
        let got = f64::from(ch(factor));
        assert!(
            (got - chrome).abs() <= 0.02,
            "ch-width {factor}: 10ch {got}, Chrome 159 {chrome}"
        );
    }
}

#[test]
fn the_aspect_is_read_at_the_used_optical_size() {
    // At the default optical size the x-height is half an em: 24px.
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: 0.6; font-optical-sizing: none"),
        (120.0, 95.984375),
    );
}

/// The author's variations move the used size and the units as they move
/// the text (`font_size_adjust_text_3700_tests.rs`): `"opsz" 72` reads the
/// x-height at 700 units (the text is drawn at 17.125px), `"wght" 900`
/// the `0` at 675 (#3719). Re-measured in Chrome 159 for #3719; the rows
/// first recorded for #3687 were the face without the setting.
#[test]
fn font_variation_settings_move_an_adjusted_size() {
    // The text is drawn at 17.125px, the effective size 17.14px: Chrome's
    // 10ex is 7 x-heights at 17.14px, its 10ch FreeType's linear advance at
    // 17.125px (module docs). Both read at 17.125px gave 119.875 and 137.
    let (ex, ch) = ex_ch(
        "font-family: AxisFace; font-size-adjust: 0.6; \
         font-variation-settings: \"opsz\" 72",
    );
    assert!((f64::from(ex) - 119.96875).abs() <= 1.0 / 64.0, "10ex {ex}");
    assert!((f64::from(ch) - 136.984375).abs() <= 0.02, "10ch {ch}");
    assert_adjusted(
        ex_ch(
            "font-family: AxisFace; font-size-adjust: ch-width 0.5; \
             font-variation-settings: \"wght\" 900",
        ),
        (80.84375, 99.96875),
    );
    // As the weight's synthesis does.
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: ch-width 0.5; font-weight: 900"),
        (80.84375, 99.96875),
    );
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: ch-width 0.5"),
        (112.46875, 99.96875),
    );
}

#[test]
fn each_basis_holds_its_own_metric() {
    assert_adjusted(
        ex_ch("font-family: InterT; font-size-adjust: ch-width 0.6"),
        (103.828125, 119.953125),
    );
    assert_adjusted(
        ex_ch("font-family: InterT; font-size-adjust: cap-height 0.6"),
        (90.015625, 103.984375),
    );
    // No `水` in the axis face: its ideographic advance is taken as 1em, so
    // the used size is 18px.
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: ic-width 0.9"),
        (95.578125, 83.328125),
    );
    // No cap height either: its ascent, which `MVAR` moves along `opsz`.
    assert_adjusted(
        ex_ch("font-family: AxisFace; font-size-adjust: cap-height 0.9"),
        (118.859375, 106.515625),
    );
    let cap = units_in(
        "",
        "font-family: AxisFace; font-size-adjust: cap-height 0.9",
        &["cap"],
    );
    // The ascent (822 units) at the effective size, 21.89px: 179.936, which
    // Chrome rounds down to the layout unit. At the drawn 21.875px it was
    // 179.8125, 0.11px short (#3833).
    let chrome: f64 = 179.921875;
    assert!(
        (f64::from(cap[0]) - chrome).abs() <= 1.0 / 64.0,
        "10cap {}, Chrome 159 {chrome}",
        cap[0]
    );
}

#[test]
fn an_inherited_adjustment_reads_the_childs_face() {
    // The parent's Inter is adjusted to 21.97px; the child's axis face is
    // adjusted on its own aspect, as `font-size-adjust: 0.6` on it is.
    let w = units_in(
        "font-family: InterT; font-size-adjust: 0.6",
        "font-family: AxisFace",
        &["ex", "ch"],
    );
    assert_adjusted((w[0], w[1]), (119.9375, 107.578125));
}

#[test]
fn from_font_keeps_the_faces_own_size() {
    assert_adjusted(
        ex_ch("font-family: InterT; font-size-adjust: from-font"),
        (109.171875, 126.171875),
    );
}

/// Under an adjusted parent too (#3701): `from-font` is the child's first
/// available font's own aspect, not the inherited adjustment it is computed
/// beside. Chrome 159, in a parent of Inter at 20px with
/// `font-size-adjust: 0.6`: the axis face's (10ex, 10ch) are its own, as
/// without the property, and Inter's are `from_font_keeps_the_faces_own_size`'s.
/// The fork's provider query read the parent's 0.6 back: 10ex was 119.94.
#[test]
fn from_font_under_an_adjusted_parent_reads_the_faces_own_aspect() {
    let parent = "font-family: InterT; font-size: 20px; font-size-adjust: 0.6";
    for (style, chrome) in [
        ("font-family: AxisFace", (107.59375, 94.984375)),
        ("font-family: InterT", (109.171875, 126.171875)),
    ] {
        let w = units_in(
            parent,
            &format!("{style}; font-size-adjust: from-font"),
            &["ex", "ch"],
        );
        assert_adjusted((w[0], w[1]), chrome);
    }
}

#[test]
fn a_spans_rect_is_its_widths_faces_box() {
    // A flowed span's rect is its font's ascent and descent around the
    // baseline: Chrome 159's span in `font: 20px/40px Wide` is 20px high, and
    // 24px (Inter's) at `font-stretch: 75%`. Restyled in one document, so a
    // font box cached for the first width cannot answer for the second.
    let (mut d, c) = mount("font: 20px/40px Wide", "a<span>xx</span>");
    let span = NodeId(d.tree.get(c.0).unwrap().children[1]);
    assert_near(d.bounding_rect(span).unwrap().height, 20.0);
    d.set_attribute(c, "style", "font: 20px/40px Wide; font-stretch: 75%");
    d.resolve_layout(800.0, 600.0);
    assert_near(d.bounding_rect(span).unwrap().height, 24.0);
}

#[test]
fn a_text_fields_size_is_counted_in_its_widths_face() {
    // `<input size=10>`'s width is ten average characters of its face:
    // Chrome 159's is 183px at 20px in Inter, with no padding or border, and
    // so is `Wide`'s at `font-stretch: 75%` (90px at `100%`, the axis face,
    // which rinch makes 89 with or without this fix). Restyled in one
    // document, so metrics cached for the first width cannot answer for the
    // second.
    let (mut d, c) = mount("", "");
    let input: NodeId = d.create_element("input");
    d.set_attribute(input, "size", "10");
    let field = |stretch: &str| format!("font: 20px Wide; padding: 0; border: 0; {stretch}");
    d.set_attribute(input, "style", &field(""));
    d.append_child(c, input);
    d.resolve_layout(800.0, 600.0);
    let normal = d.tree.get(input.0).unwrap().layout.width;
    assert!(
        (normal - 90.0).abs() <= 1.0,
        "100%: {normal}, Chrome 159 90"
    );
    d.set_attribute(input, "style", &field("font-stretch: 75%"));
    d.resolve_layout(800.0, 600.0);
    let condensed = d.tree.get(input.0).unwrap().layout.width;
    assert!(
        (condensed - 183.0).abs() <= 0.5,
        "75%: {condensed}, Chrome 159 183"
    );
}

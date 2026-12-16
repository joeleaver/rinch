//! The caret and line of a text field against its **primary** font, after
//! #3731 and #3755:
//!
//! - #3779: a single-line text `<input>` whose `line-height` is no taller
//!   than its font size lays its value out at `line-height: normal`, as
//!   Blink's inner editor does.
//! - #3780: an editor's caret beside a glyph from a fallback face stands the
//!   primary font's ascent above the baseline, as tall as that font's
//!   content area.
//!
//! The same caret painted at device scale 2 and 1.5 (#3784) is
//! `caret_device_scale_tests`.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), the bundled faces loaded with `@font-face` under the same
//! family names. An `<input>`'s caret is read off a screenshot
//! (`caret-color`, the value transparent); a contenteditable's is a
//! collapsed `Range`'s client rect. The Rinch Axis Test face has no `y`, so
//! in `"AxisFace", InterT` the `y` of `xy` is Inter's.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{CaretAffinity, DomContent, DomFocus, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

pub(super) fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT"), (GROTESK, "Grotesk")] {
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
    d
}

pub(super) fn element(d: &mut RinchDocument, parent: NodeId, tag: &str, style: &str) -> NodeId {
    let e = d.create_element(tag);
    d.set_attribute(e, "style", style);
    d.append_child(parent, e);
    e
}

pub(super) const FIELD: &str = "display: block; padding: 0; border: 0";

/// A focused `<input>` (of `kind`, or text) holding `xy` with the caret at
/// 1, styled `style`, laid out.
pub(super) fn field(kind: Option<&str>, style: &str) -> (RinchDocument, NodeId) {
    let mut d = doc();
    let body = d.body();
    let input = element(&mut d, body, "input", &format!("{style}; {FIELD}"));
    if let Some(kind) = kind {
        d.set_attribute(input, "type", kind);
    }
    d.set_attribute(input, "value", "xy");
    d.set_attribute(input, "data-focused", "true");
    d.set_attribute(input, "data-cursor-pos", "1");
    d.resolve_layout(800.0, 600.0);
    (d, input)
}

/// #3779. Blink's inner editor sets its `line-height` back to `normal` when
/// the field's rounded font size is at least its line height cut to whole
/// pixels (`ComputedPixelSize() >= ComputedLineHeight()`), so the field is
/// its font's normal line tall. Chrome 159's heights, `display: block;
/// padding: 0; border: 0`:
///
/// - 20px Inter (a 24px line): `10px`, `20px`, `20.99px`, `1.049` and
///   `101%` give 24; `21px` and `1.05` keep 21.
/// - 13.4px (13 rounded) at `13.9px` is 16, at `14px` 14; 12.5px (13) at
///   `13.9px` 15, at `14px` 14; 37.5px (38) at `38.99px` 45, at `39px` 39.
/// - The comparison is with the computed size, not the adjusted one: under
///   `font-size-adjust: 0.3`, `20px` gives Inter's adjusted line, 14.
/// - The axis face (a 20px line) and Space Grotesk (26) at `10px`: 20, 26.
/// - Only the types with an inner editor: a `search`, `password` or
///   `number` field is 24 at `10px`, a `button` 10. A `<textarea>` keeps
///   its `line-height` (two rows of `10px`: 20).
#[test]
fn a_fields_line_is_normal_when_its_line_height_is_no_taller_than_its_font() {
    let cases: &[(Option<&str>, &str, &str, f32)] = &[
        (None, "InterT", "font-size: 20px; line-height: 10px", 24.0),
        (None, "InterT", "font-size: 20px; line-height: 20px", 24.0),
        (
            None,
            "InterT",
            "font-size: 20px; line-height: 20.99px",
            24.0,
        ),
        (None, "InterT", "font-size: 20px; line-height: 21px", 21.0),
        (None, "InterT", "font-size: 20px; line-height: 1.049", 24.0),
        (None, "InterT", "font-size: 20px; line-height: 1.05", 21.0),
        (None, "InterT", "font-size: 20px; line-height: 101%", 24.0),
        (
            None,
            "InterT",
            "font-size: 13.4px; line-height: 13.9px",
            16.0,
        ),
        (None, "InterT", "font-size: 13.4px; line-height: 14px", 14.0),
        (
            None,
            "InterT",
            "font-size: 12.5px; line-height: 13.9px",
            15.0,
        ),
        (None, "InterT", "font-size: 12.5px; line-height: 14px", 14.0),
        (
            None,
            "InterT",
            "font-size: 37.5px; line-height: 38.99px",
            45.0,
        ),
        (None, "InterT", "font-size: 37.5px; line-height: 39px", 39.0),
        (
            None,
            "InterT",
            "font-size: 20px; line-height: 20px; font-size-adjust: 0.3",
            14.0,
        ),
        (
            None,
            "InterT",
            "font-size: 20px; line-height: 21px; font-size-adjust: 0.3",
            21.0,
        ),
        (None, "AxisFace", "font-size: 20px; line-height: 10px", 20.0),
        (None, "Grotesk", "font-size: 20px; line-height: 10px", 26.0),
        (
            Some("search"),
            "InterT",
            "font-size: 20px; line-height: 10px",
            24.0,
        ),
        (
            Some("password"),
            "InterT",
            "font-size: 20px; line-height: 10px",
            24.0,
        ),
        (
            Some("number"),
            "InterT",
            "font-size: 20px; line-height: 10px",
            24.0,
        ),
        (
            Some("button"),
            "InterT",
            "font-size: 20px; line-height: 10px",
            10.0,
        ),
    ];
    let mut failures = Vec::new();
    for &(kind, family, style, chrome) in cases {
        let style = format!("font-family: {family}; {style}");
        let (d, input) = field(kind, &style);
        let got = d.tree.get(input.0).unwrap().layout.height;
        if got != chrome {
            failures.push(format!("{kind:?} {style}: {got}, Chrome {chrome}"));
        }
    }
    let mut d = doc();
    let body = d.body();
    let area = element(
        &mut d,
        body,
        "textarea",
        &format!("font-family: InterT; font-size: 20px; line-height: 10px; {FIELD}"),
    );
    d.resolve_layout(800.0, 600.0);
    let got = d.tree.get(area.0).unwrap().layout.height;
    if got != 20.0 {
        failures.push(format!("a textarea at 10px: {got}, Chrome 20"));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// #3779: the caret of a field whose line is held at `normal` is where it
/// is at `normal` — at the field's top, the font's line tall — and in a
/// taller field the line is centred: Chrome 159 at 20px and `line-height:
/// 10px` draws it 0px below the field's top in Inter (24 tall), 1 in
/// `"AxisFace", InterT` (the axis face's ascent above the baseline Inter's
/// line sets), 0 in Space Grotesk (26), and 18 in a 60px-tall Inter field.
#[test]
fn a_held_fields_caret_is_where_it_is_at_normal() {
    let cases = [
        ("InterT", "", 0.0, 24.0),
        ("AxisFace, InterT", "", 1.0, 20.0),
        ("Grotesk", "", 0.0, 26.0),
        ("InterT", "height: 60px", 18.0, 24.0),
    ];
    for (family, extra, top, height) in cases {
        let style = format!("font-family: {family}; font-size: 20px; line-height: 10px; {extra}");
        let (mut d, input) = field(None, &style);
        let caret = d.text_caret_rect(input, Some(1)).expect("a caret rect");
        let y = d.tree.get(input.0).unwrap().layout.y;
        assert_eq!((caret.y - y, caret.height), (top, height), "{style}");
    }
}

/// The caret box an editor draws at each byte of a contenteditable `<div>`
/// holding `html`, `(top, height)` from the `<div>`'s top.
fn editor_carets(style: &str, html: &[(&str, &str)]) -> Vec<(f32, f32)> {
    let mut d = doc();
    let body = d.body();
    let div = element(&mut d, body, "div", &format!("margin: 0; {style}"));
    d.set_attribute(div, "contenteditable", "true");
    let mut bytes = 0;
    for &(span_style, text) in html {
        let t = d.create_text(text);
        if span_style.is_empty() {
            d.append_child(div, t);
        } else {
            let span = element(&mut d, div, "span", span_style);
            d.append_child(span, t);
        }
        bytes += text.len();
    }
    d.resolve_layout(800.0, 600.0);
    let top = d.tree.get(div.0).unwrap().layout.y;
    (0..=bytes)
        .map(|byte| {
            let (_, y, h) = d
                .query_caret_box_with_affinity(div.0, byte, CaretAffinity::Downstream)
                .expect("a caret box");
            (y - top, h)
        })
        .collect()
}

/// #3780: Chrome 159 draws an editor's caret from its text's baseline up by
/// the ascent of the **primary** font of the element the text is in, as
/// tall as that font's content area, even beside a glyph a fallback face
/// drew. In `"AxisFace", InterT` at 20px, `xy` is 3/20 at every offset at
/// `line-height: normal` (the line is Inter's 24, its baseline 19 down),
/// 10/20 at `40px` and -5/20 at `10px`. Beside the `y` the run's own font
/// (Inter, 19 + 5) put it at 0/24.
///
/// Per element: in a 20px Space Grotesk `<div>` holding `a`, then `b` in a
/// span of Inter, then `c`, the line is Space Grotesk's 26 (its ascent sets
/// the baseline at 20) and the carets are 0/26 beside `a` and `c` and 1/24
/// beside `b`: each text's own element's font, not the root's.
#[test]
fn an_editors_caret_is_its_elements_primary_font() {
    let font = "font-size: 20px; font-family: AxisFace, InterT";
    for (line_height, chrome) in [
        ("normal", (3.0, 20.0)),
        ("40px", (10.0, 20.0)),
        ("10px", (-5.0, 20.0)),
    ] {
        let style = format!("{font}; line-height: {line_height}");
        let carets = editor_carets(&style, &[("", "xy")]);
        assert_eq!(carets, vec![chrome; 3], "{style}");
    }
    let carets = editor_carets(
        "font-size: 20px; font-family: Grotesk",
        &[("", "a"), ("font-family: InterT", "b"), ("", "c")],
    );
    // The caret at a text's end is drawn against the text before it, at
    // its start (byte 0) against the text after it.
    assert_eq!(
        carets,
        vec![(0.0, 26.0), (0.0, 26.0), (1.0, 24.0), (0.0, 26.0)],
        "the carets beside a, b and c"
    );
}

//! #3731: `line-height: normal` outside a control is the primary font's
//! normal line, not `1.2em`: the font's ascent, descent and line gap, each
//! rounded to a whole pixel, at the size the font is drawn at
//! (`font-size-adjust`) and at its optical size. #3720 made a form
//! control's line that; this is everything else that resolves `normal`:
//! an empty line box (`DomLayout::line_box_height`), a `vertical-align`
//! percentage, an outside list marker beside a flex item's text and a text
//! control's caret, which Chrome draws as tall as its font's normal line
//! whatever the `line-height`.
//!
//! Every expected value is Chrome 159.0.8154.58's (Linux, headless), the
//! faces loaded with `@font-face` under the same family names, positions
//! read with `getBoundingClientRect` and a collapsed `Range`'s client rect
//! (the caret). The faces are the bundled Inter, the generated Rinch Axis
//! Test (an `opsz` axis whose MVAR moves its ascent and descent) and Space
//! Grotesk (a line gap of its own).

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomFocus, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

const FACES: [(&[u8], &str); 3] = [(AXIS, "AxisFace"), (INTER, "InterT"), (GROTESK, "Grotesk")];

fn register(d: &mut RinchDocument, faces: &[(&'static [u8], &'static str)]) {
    for &(bytes, family) in faces {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
    }
}

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    register(&mut d, &FACES);
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

fn element(d: &mut RinchDocument, parent: NodeId, tag: &str, style: &str) -> NodeId {
    let e = d.create_element(tag);
    d.set_attribute(e, "style", style);
    d.append_child(parent, e);
    e
}

fn text(d: &mut RinchDocument, parent: NodeId, s: &str) {
    let t = d.create_text(s);
    d.append_child(parent, t);
}

/// Chrome 159's line at `line-height: normal`: a `<div>` holding an `x`,
/// per (family, size, extra style). The same number is the height of a
/// `<span>` of it, of an empty contenteditable `<p>`, and of the caret.
const LINES: &[(&str, f32, &str, f32)] = &[
    ("InterT", 13.0, "", 16.0),
    ("InterT", 13.0, "font-size-adjust: 0.6", 17.0),
    ("InterT", 20.0, "", 24.0),
    ("InterT", 20.0, "font-size-adjust: 0.6", 26.0),
    ("InterT", 37.5, "", 45.0),
    ("InterT", 37.5, "font-size-adjust: 0.6", 50.0),
    ("AxisFace", 13.0, "", 14.0),
    ("AxisFace", 13.0, "font-size-adjust: 0.6", 15.0),
    ("AxisFace", 13.0, "font-optical-sizing: none", 13.0),
    ("AxisFace", 20.0, "", 20.0),
    ("AxisFace", 20.0, "font-size-adjust: 0.6", 22.0),
    ("AxisFace", 37.5, "", 40.0),
    ("AxisFace", 37.5, "font-size-adjust: 0.6", 40.0),
    ("AxisFace", 37.5, "font-optical-sizing: none", 38.0),
    ("Grotesk", 13.0, "", 17.0),
    ("Grotesk", 13.0, "font-size-adjust: 0.6", 21.0),
    ("Grotesk", 20.0, "", 26.0),
    ("Grotesk", 20.0, "font-size-adjust: 0.6", 31.0),
    ("Grotesk", 37.5, "", 48.0),
    ("Grotesk", 37.5, "font-size-adjust: 0.6", 60.0),
    // A first family with no face: the next one's line.
    ("NoSuchFont, InterT", 20.0, "", 24.0),
    ("NoSuchFont, InterT", 37.5, "font-size-adjust: 0.6", 50.0),
];

fn font(family: &str, size: f32, extra: &str) -> String {
    format!("font-family: {family}; font-size: {size}px; {extra}")
}

/// An empty block's line box is its font's normal line, and so is a line of
/// its text: the `DomLayout::line_box_height` the editor draws an empty
/// paragraph's caret in. It was `1.2em` (24px at 20px) in every font.
#[test]
fn an_empty_line_box_is_the_fonts_normal_line() {
    let mut failures = Vec::new();
    for &(family, size, extra, chrome) in LINES {
        let mut d = doc();
        let body = d.body();
        let style = font(family, size, extra);
        let empty = element(&mut d, body, "p", &format!("margin: 0; {style}"));
        let line = element(&mut d, body, "div", &style);
        text(&mut d, line, "x");
        d.resolve_layout(800.0, 600.0);
        let got = d.line_box_height(empty.0);
        let text_line = d.tree.get(line.0).unwrap().layout.height;
        if got != Some(chrome) || text_line != chrome {
            failures.push(format!(
                "{style}: line_box_height {got:?}, a line of text {text_line}, Chrome {chrome}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `1lh` is the line `normal` is everywhere else (#3695 read the same
/// metrics; now both read one function), so a `height: 1lh` box is as tall
/// as the empty line box.
#[test]
fn one_lh_is_the_normal_line() {
    for &(family, size, extra, chrome) in LINES {
        let mut d = doc();
        let body = d.body();
        let style = font(family, size, extra);
        let b = element(&mut d, body, "div", &format!("height: 1lh; {style}"));
        d.resolve_layout(800.0, 600.0);
        assert_eq!(d.tree.get(b.0).unwrap().layout.height, chrome, "{style}");
        assert_eq!(d.line_box_height(b.0), Some(chrome), "{style}");
    }
}

/// A `vertical-align` percentage is of the box's own line height, `normal`
/// included: an `inline-block` at `50%` stands half the font's normal line
/// above its `baseline` twin. Chrome 159 at 20px: 12 in Inter, 10 in the
/// axis face, 13 in Space Grotesk; at 37.5px 20 in the axis face and 24 in
/// Space Grotesk. At `1.2em` it was 12 and 22.5 in all of them. (Inter's
/// 22.5 at 37.5px is left out: parley places an inline box on whole
/// pixels, so rinch's shift is 23 there whatever the line.)
#[test]
fn a_vertical_align_percentage_is_of_the_normal_line() {
    let cases = [
        ("InterT", 20.0, 12.0),
        ("AxisFace", 20.0, 10.0),
        ("Grotesk", 20.0, 13.0),
        ("AxisFace", 37.5, 20.0),
        ("Grotesk", 37.5, 24.0),
    ];
    for (family, size, chrome) in cases {
        let mut d = doc();
        let body = d.body();
        let style = font(family, size, "");
        let line = element(&mut d, body, "div", &style);
        text(&mut d, line, "x");
        let boxed = "display: inline-block; width: 5px; height: 5px";
        let raised = element(
            &mut d,
            line,
            "span",
            &format!("{boxed}; vertical-align: 50%"),
        );
        let plain = element(&mut d, line, "span", boxed);
        d.resolve_layout(800.0, 600.0);
        let y = |id: NodeId| d.tree.get(id.0).unwrap().layout.y;
        assert_eq!(y(plain) - y(raised), chrome, "{style}");
    }
}

/// An outside marker beside a flex item's text sits on the text's
/// baseline, placed by the marker's font half-leaded in the text's line
/// (`list_marker::first_line`'s strut): in Space Grotesk that line is 26px
/// at 20px, not 24, and the marker stood a pixel above the text. Beside a
/// block's own line it is read from the laid-out line, which is the
/// reference: in Chrome the two markers are level.
#[test]
fn a_marker_beside_a_flex_items_text_is_level_with_a_blocks() {
    for (family, size) in [("Grotesk", 20.0), ("Grotesk", 37.5), ("InterT", 20.0)] {
        let mut d = doc();
        let style = font(family, size, "");
        let marker_y = |d: &mut RinchDocument, flex: bool| {
            let body = d.body();
            let ul = element(d, body, "ul", &format!("margin: 0; {style}"));
            let li = element(d, ul, "li", "");
            let item = element(d, li, "div", if flex { "display: flex" } else { "" });
            text(d, item, "Ab");
            d.resolve_layout(800.0, 600.0);
            let node = d.tree.get(li.0).unwrap();
            let marker = node
                .children
                .iter()
                .copied()
                .find(|&c| d.tree.get(c).unwrap().is_pseudo_element)
                .expect("a marker");
            let y = d.tree.get(marker).unwrap().layout.y;
            d.remove_child(body, ul);
            y
        };
        let block = marker_y(&mut d, false);
        let flex = marker_y(&mut d, true);
        assert_eq!(
            flex, block,
            "{style}: the flex item's marker against the block's"
        );
    }
}

/// A text control's caret is its font's normal line tall whatever its
/// `line-height`: Chrome 159 draws it 24px in 20px Inter, 20 in the axis
/// face and 26 in Space Grotesk at `line-height: 40px` and at `10px`. It
/// was `1.2em`, 24px, in every font. Its top is the content area's, centred
/// in the line: in Inter 0, 8 and -7px from the field's top at `normal`,
/// `40px` and `10px`, in Space Grotesk 0, 7 and -8 (its line gap is in the
/// content area).
///
/// The axis face has no `y`, so the value's `y` is Inter's, and Inter's
/// taller ascent makes the line 24px at `normal` (19 + 5) in a field 20px
/// tall (the axis face's line): the line is centred 2px above the field's
/// top. The caret still stands the **primary** font's ascent (16px) above
/// the baseline (#3755), 1px below the field's top, and 10px at `40px`,
/// where it stood Inter's ascent above it (-2 and 7). An `<input>`'s caret
/// in Chrome 159 is read off a screenshot (`caret-color`, the text
/// transparent): 1 and 10. At `10px` Chrome's `<input>` keeps a line as
/// tall as its font's (#3779), so -5 there is Chrome's caret in a
/// contenteditable `<div>` of the same style, as the other faces' `10px`
/// tops are: the same half-leading and the same primary ascent.
#[test]
fn a_controls_caret_is_the_fonts_normal_line() {
    let cases = [
        ("InterT", 24.0, [0.0, 8.0, -7.0]),
        ("AxisFace, InterT", 20.0, [1.0, 10.0, -5.0]),
        ("Grotesk", 26.0, [0.0, 7.0, -8.0]),
    ];
    for (family, chrome, tops) in cases {
        for (line_height, top) in ["normal", "40px", "10px"].into_iter().zip(tops) {
            let mut d = doc();
            let body = d.body();
            let style = format!(
                "{}; line-height: {line_height}; display: block; padding: 0; border: 0",
                font(family, 20.0, "")
            );
            let input = element(&mut d, body, "input", &style);
            d.set_attribute(input, "value", "xy");
            d.set_attribute(input, "data-focused", "true");
            d.set_attribute(input, "data-cursor-pos", "1");
            d.resolve_layout(800.0, 600.0);
            let caret = d.text_caret_rect(input, Some(1)).expect("a caret rect");
            assert_eq!(caret.height, chrome, "{style}");
            let field = d.tree.get(input.0).unwrap().layout.y;
            assert_eq!(caret.y - field, top, "{style}: the caret's top");
        }
    }
}

/// A face registered after the first layout gives the elements naming it
/// its line: `font-family` is the same string, so nothing restyles them,
/// and `note_fonts_registered` reads every element's normal line again.
/// Without that the empty line stays the fallback face's height.
#[test]
fn a_font_registered_later_gives_its_line() {
    let mut d = RinchDocument::new();
    register(&mut d, &[(INTER, "InterT")]);
    let body = d.body();
    let style = "margin: 0; font-family: Grotesk, InterT; font-size: 20px";
    let empty = element(&mut d, body, "p", style);
    let raised_line = element(&mut d, body, "div", style);
    text(&mut d, raised_line, "x");
    let boxed = "display: inline-block; width: 5px; height: 5px";
    let raised = element(
        &mut d,
        raised_line,
        "span",
        &format!("{boxed}; vertical-align: 50%"),
    );
    let plain = element(&mut d, raised_line, "span", boxed);
    let input = element(
        &mut d,
        body,
        "input",
        &format!("{style}; padding: 0; border: 0"),
    );
    d.set_attribute(input, "value", "xy");
    d.set_attribute(input, "data-focused", "true");
    d.set_attribute(input, "data-cursor-pos", "1");
    // Text beside a block: its run is an anonymous block box, whose style is
    // a copy of the container's, not a cascade.
    let mixed = element(&mut d, body, "div", style);
    text(&mut d, mixed, "run");
    element(&mut d, mixed, "p", "margin: 0");
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.line_box_height(empty.0), Some(24.0), "Inter's line first");
    let caret = |d: &mut RinchDocument| d.text_caret_rect(input, Some(1)).unwrap().height;
    assert_eq!(caret(&mut d), 24.0, "Inter's caret first");
    let anonymous = |d: &RinchDocument| {
        let n = d.tree.get(mixed.0).unwrap();
        let first = d.tree.get(n.run_boxes[0]).unwrap();
        assert!(first.is_anonymous_block_box, "the run is boxed");
        (
            first.computed_style.normal_line,
            n.computed_style.normal_line,
        )
    };
    let (run, container) = anonymous(&d);
    assert_eq!(run, container);
    let before = container.expect("Inter's line");
    register(&mut d, &[(GROTESK, "Grotesk")]);
    d.note_fonts_registered();
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.line_box_height(empty.0), Some(26.0), "Space Grotesk's");
    assert_eq!(caret(&mut d), 26.0, "Space Grotesk's caret");
    let (run, container) = anonymous(&d);
    assert_ne!(container, Some(before), "the container's line moved");
    assert_eq!(run, container, "and the run's box with it");
    let y = |id: NodeId| d.tree.get(id.0).unwrap().layout.y;
    assert_eq!(y(plain) - y(raised), 13.0, "half of Space Grotesk's line");
}

/// An `<input>` whose width is not counted in characters (a button, a date)
/// still stands on its font's baseline beside text, level with a text
/// `<input>` of the same style: its line is the cascade's, but its baseline
/// is read from the metrics of the face it draws in, read for every
/// single-line `<input>`. Read only for the character-width ones, a button
/// sat on its bottom edge, 5px lower in 20px Inter.
#[test]
fn a_button_input_stands_on_the_texts_baseline() {
    for kind in ["submit", "date", "button"] {
        let mut d = doc();
        let body = d.body();
        let line = element(&mut d, body, "div", &font("InterT", 20.0, ""));
        // Big text, so the line's baseline is far below a control's top.
        let big = element(&mut d, line, "span", "font-size: 80px");
        text(&mut d, big, "X");
        let control = "font: inherit; padding: 0; border: 0; height: 40px";
        let field = element(&mut d, line, "input", control);
        d.set_attribute(field, "value", "Go");
        let other = d.create_element("input");
        d.set_attribute(other, "type", kind);
        d.set_attribute(other, "style", control);
        d.set_attribute(other, "value", "Go");
        d.append_child(line, other);
        d.resolve_layout(800.0, 600.0);
        let y = |id: NodeId| d.tree.get(id.0).unwrap().layout.y;
        assert_eq!(y(other), y(field), "type={kind}: level with a text input");
    }
}

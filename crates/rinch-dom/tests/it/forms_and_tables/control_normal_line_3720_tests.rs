//! #3720: at `line-height: normal` a line-sized control's line is its primary
//! font's normal line, not `1.2em`: the font's ascent, descent and line gap,
//! each rounded to a whole pixel, at the size the font is drawn at
//! (`font-size-adjust`, #3700) and at the optical size and variations it is
//! drawn with. Before the fix every control at `normal` was `1.2 ×
//! font-size` tall whatever its font (24px at 20px).
//!
//! Every expected value is Chrome 159.0.8154.58's (Linux, headless), the
//! faces loaded with `@font-face` under the same family names, each control
//! `display: block; padding: 0; border: 0; margin: 0` plus the case's
//! style, its height read with `getBoundingClientRect`. The faces are the
//! bundled Inter, the generated Rinch Axis Test (`assets/fonts/axis-test`, a
//! variable face whose MVAR moves its ascent and descent with `opsz`) and
//! Space Grotesk (a line gap of its own).

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

fn doc() -> RinchDocument {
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

/// The controls of the table: what each is and how it is built.
#[derive(Clone, Copy, Debug)]
enum Control {
    /// `<input size=10>`.
    Input,
    /// `<select>` holding one option, `Ab`: one line plus 2.
    Select,
    /// `<textarea rows=1>`.
    Textarea1,
    /// `<textarea rows=3>`: three lines.
    Textarea3,
}

fn build(d: &mut RinchDocument, control: Control) -> NodeId {
    match control {
        Control::Input => {
            let e = d.create_element("input");
            d.set_attribute(e, "size", "10");
            e
        }
        Control::Select => {
            let e = d.create_element("select");
            let o = d.create_element("option");
            let t = d.create_text("Ab");
            d.append_child(o, t);
            d.append_child(e, o);
            e
        }
        Control::Textarea1 | Control::Textarea3 => {
            let e = d.create_element("textarea");
            let rows = if matches!(control, Control::Textarea1) {
                "1"
            } else {
                "3"
            };
            d.set_attribute(e, "rows", rows);
            e
        }
    }
}

/// The height of `control` styled `style` (after the bare block style),
/// holding `text` as a child when given (a textarea's default value).
fn height_with(control: Control, style: &str, text: Option<&str>) -> f32 {
    let mut d = doc();
    let body = d.body();
    let e = build(&mut d, control);
    if let Some(text) = text {
        let t = d.create_text(text);
        d.append_child(e, t);
    }
    d.set_attribute(
        e,
        "style",
        &format!("display: block; padding: 0; border: 0; margin: 0; {style}"),
    );
    d.append_child(body, e);
    d.resolve_layout(800.0, 600.0);
    d.tree.get(e.0).unwrap().layout.height
}

fn height(control: Control, style: &str) -> f32 {
    height_with(control, style, None)
}

/// Chrome 159's one-line `<input>` height per (family, size, adjusted?).
/// The `<select>` is that plus 2, a `<textarea rows=1>` that, and a
/// `<textarea rows=3>` three times it, in every row.
const LINES: &[(&str, f32, bool, f32)] = &[
    ("InterT", 13.0, false, 16.0),
    ("InterT", 13.0, true, 17.0),
    ("InterT", 20.0, false, 24.0),
    ("InterT", 20.0, true, 26.0),
    ("InterT", 37.5, false, 45.0),
    ("InterT", 37.5, true, 50.0),
    ("AxisFace", 13.0, false, 14.0),
    ("AxisFace", 13.0, true, 15.0),
    ("AxisFace", 20.0, false, 20.0),
    ("AxisFace", 20.0, true, 22.0),
    ("AxisFace", 37.5, false, 40.0),
    ("AxisFace", 37.5, true, 40.0),
    ("Grotesk", 13.0, false, 17.0),
    ("Grotesk", 13.0, true, 21.0),
    ("Grotesk", 20.0, false, 26.0),
    ("Grotesk", 20.0, true, 31.0),
    ("Grotesk", 37.5, false, 48.0),
    ("Grotesk", 37.5, true, 60.0),
    // The primary font is the first of the stack that loads: the axis face
    // here, whose line it is even though Inter follows it.
    ("AxisFace, InterT", 13.0, false, 14.0),
    ("AxisFace, InterT", 20.0, true, 22.0),
    ("AxisFace, InterT", 37.5, false, 40.0),
    // A missing family is passed over: Inter's line.
    ("NoSuchFont, InterT", 13.0, false, 16.0),
    ("NoSuchFont, InterT", 20.0, true, 26.0),
    ("NoSuchFont, InterT", 37.5, false, 45.0),
];

/// Every control in the table at its Chrome height. Before the fix each was
/// `1.2em` lines: 24 at 20px whatever the font (the axis face's 20, Space
/// Grotesk's 26, Inter adjusted 26), and the adjusted rows panicked in a
/// debug build (the text builder's drift check took the adjusted run size
/// for an error).
#[test]
fn a_control_at_normal_line_height_is_its_fonts_lines_tall() {
    let mut wrong = Vec::new();
    for &(family, size, adjusted, line) in LINES {
        let adjust = if adjusted {
            "font-size-adjust: 0.6"
        } else {
            ""
        };
        let style = format!("font-family: {family}; font-size: {size}px; {adjust}");
        for (control, want) in [
            (Control::Input, line),
            (Control::Select, line + 2.0),
            (Control::Textarea1, line),
            (Control::Textarea3, 3.0 * line),
        ] {
            let got = height(control, &style);
            if got != want {
                wrong.push(format!("{control:?} `{style}`: {got}, Chrome {want}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The line is the font's at the optical size and variations it is drawn
/// with: the axis face's MVAR moves its ascent and descent with `opsz`, so
/// in Chrome 159 an `<input>` (as a `<div>` of its text) at `font-size:
/// 37.5px` is 40 under `font-optical-sizing: auto`, 38 at `none` and 42 at
/// `"opsz" 72`. rinch read the font at 16px with no variations and scaled
/// it, which gave 38 for all three (and 1.2em, 45, before that).
#[test]
fn the_line_is_read_at_the_optical_size_and_variations() {
    let mut wrong = Vec::new();
    for (size, style, want) in [
        (13.0, "", 14.0),
        (13.0, "font-optical-sizing: none", 13.0),
        (13.0, "font-variation-settings: \"opsz\" 72", 15.0),
        (37.5, "", 40.0),
        (37.5, "font-optical-sizing: none", 38.0),
        (37.5, "font-variation-settings: \"opsz\" 72", 42.0),
        (60.0, "", 65.0),
        (60.0, "font-optical-sizing: none", 60.0),
        (60.0, "font-variation-settings: \"opsz\" 72", 66.0),
    ] {
        let style = format!("font-family: AxisFace; font-size: {size}px; {style}");
        let got = height(Control::Input, &style);
        if got != want {
            wrong.push(format!("`{style}`: {got}, Chrome {want}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A `field-sizing: content` `<textarea>` is at least one of its font's
/// lines (Chrome 159: 20 in the axis face at 20px whether empty or holding
/// `x`, 40 for two lines; Inter 24 and 48). An empty one was `1.2em`, 24,
/// in any font.
#[test]
fn a_content_sized_textarea_is_at_least_one_of_its_fonts_lines() {
    let ta = |family: &str, text: Option<&str>| {
        height_with(
            Control::Textarea1,
            &format!("field-sizing: content; font-family: {family}; font-size: 20px"),
            text,
        )
    };
    assert_eq!(ta("AxisFace", None), 20.0);
    assert_eq!(ta("AxisFace", Some("x")), 20.0);
    assert_eq!(ta("AxisFace", Some("x\nx")), 40.0);
    assert_eq!(ta("InterT", None), 24.0);
    assert_eq!(ta("InterT", Some("x\nx")), 48.0);
}

/// A `<textarea>`'s line bounds (#3264) count its own lines: at `normal`,
/// its font's. Three lines of the axis face at 20px are 60px, so the floor
/// under an author `height: 10px` is 60 (the `min-height` it folds in, as
/// rinch-web writes `calc(3 * 1lh)`); it was 72, three lines of 1.2em.
#[test]
fn a_textareas_line_bounds_count_its_fonts_lines() {
    let mut d = doc();
    let body = d.body();
    let e = build(&mut d, Control::Textarea1);
    d.set_attribute(e, rinch_core::dom::line_bounds::MIN_LINES_ATTR, "3");
    d.set_attribute(
        e,
        "style",
        "display: block; padding: 0; border: 0; margin: 0; height: 10px; \
         font-family: AxisFace; font-size: 20px",
    );
    d.append_child(body, e);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.tree.get(e.0).unwrap().layout.height, 60.0);
}

/// A declared line height is the control's line whatever its font: the
/// font's metrics enter only at `normal`. Passes before and after the fix;
/// it guards the fix from reaching past `normal`.
#[test]
fn a_declared_line_height_still_sizes_the_control() {
    for family in ["InterT", "AxisFace", "Grotesk"] {
        for (lh, want) in [("30px", 30.0), ("1.5", 30.0)] {
            let style = format!(
                "font-family: {family}; font-size: 20px; font-size-adjust: 0.6; line-height: {lh}"
            );
            assert_eq!(height(Control::Input, &style), want, "{style}");
            assert_eq!(height(Control::Textarea3, &style), 3.0 * want, "{style}");
        }
    }
}

/// A font-size change re-reads an `opsz` face's metrics: they hold at one
/// size only, where most faces' scale with it and are kept
/// (`CharMetrics::read_at`). Restyled from 37.5px to 60px, the axis-face
/// `<input>` is 65 as a fresh one is (Chrome 159); kept from 37.5px and
/// scaled, its metrics would give the wrong line.
#[test]
fn a_font_size_change_re_reads_an_optical_size_faces_line() {
    let mut d = doc();
    let body = d.body();
    let e = build(&mut d, Control::Input);
    d.set_attribute(
        e,
        "style",
        "display: block; padding: 0; border: 0; margin: 0; font-family: AxisFace; \
         font-size: 37.5px",
    );
    d.append_child(body, e);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.tree.get(e.0).unwrap().layout.height, 40.0);
    d.set_style(e, "font-size", "60px");
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.tree.get(e.0).unwrap().layout.height, 65.0);
    d.set_style(e, "font-size", "13px");
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.tree.get(e.0).unwrap().layout.height, 14.0);
}

/// A font registered after the controls were laid out gives them its line:
/// the `<select>`'s measure is re-read as an `<input>`'s is, and a
/// `<textarea>`'s line bounds, written into its style by the cascade, are
/// written again. `Late` falls back to InterT (24px at 20px) until the axis
/// face is registered under that name (20px).
#[test]
fn a_font_registered_later_gives_the_controls_its_line() {
    let mut d = doc();
    let body = d.body();
    let style = "display: block; padding: 0; border: 0; margin: 0; \
                 font-family: Late, InterT; font-size: 20px";
    let input = build(&mut d, Control::Input);
    let select = build(&mut d, Control::Select);
    let bounded = build(&mut d, Control::Textarea1);
    d.set_attribute(bounded, rinch_core::dom::line_bounds::MIN_LINES_ATTR, "3");
    for e in [input, select, bounded] {
        d.set_attribute(e, "style", style);
        d.append_child(body, e);
    }
    d.set_style(bounded, "height", "10px");
    d.resolve_layout(800.0, 600.0);
    let heights = |d: &RinchDocument| {
        [input, select, bounded].map(|e| d.tree.get(e.0).unwrap().layout.height)
    };
    assert_eq!(heights(&d), [24.0, 26.0, 72.0]);

    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(AXIS)),
        Some(FontInfoOverride {
            family_name: Some("Late"),
            ..Default::default()
        }),
    );
    d.note_fonts_registered();
    d.resolve_layout(800.0, 600.0);
    assert_eq!(heights(&d), [20.0, 22.0, 60.0]);
}

/// Under `font-size-adjust` the metrics are read at the adjusted size, which
/// is the computed size times a ratio of the font's, so they scale with the
/// font size and are kept across a font-size change (`CharMetrics::read_at`
/// is `None`): Inter adjusted to 0.6 is still 17, 26 and 50px at 13, 20 and
/// 37.5px (Chrome 159), restyled as fresh, with no face shaped for them.
#[test]
fn a_font_size_change_keeps_an_adjusted_faces_metrics() {
    let mut d = doc();
    let body = d.body();
    let e = build(&mut d, Control::Input);
    d.set_attribute(
        e,
        "style",
        "display: block; padding: 0; border: 0; margin: 0; font-family: InterT; \
         font-size-adjust: 0.6; font-size: 13px",
    );
    d.append_child(body, e);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(d.tree.get(e.0).unwrap().layout.height, 17.0);
    for (size, want) in [("37.5px", 50.0), ("20px", 26.0), ("13px", 17.0)] {
        d.set_style(e, "font-size", size);
        d.tree.perf.reset();
        d.resolve_layout(800.0, 600.0);
        assert_eq!(d.tree.get(e.0).unwrap().layout.height, want, "{size}");
        assert_eq!(
            d.tree
                .perf
                .end_frame()
                .get(rinch_dom::perf::Counter::ShapeFormControlMetrics),
            0,
            "{size}: the metrics were read again"
        );
    }
}

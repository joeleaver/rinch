//! #3791: the height of a closed `<select>` and of a date/time `<input>`
//! whatever its `line-height`.
//!
//! - A closed `<select>` is its primary font's normal line plus 2 at every
//!   `line-height`: the UA sheet holds it at `normal !important`.
//! - A date/time `<input>` has no inner editor, so #3779's rule (a text
//!   field's line held at `normal`) is not what applies to it. Its
//!   date-time edit box stands 1px inside its content box above and below
//!   its line, and its picker indicator keeps the box from getting shorter
//!   than `1em + 4px` (`date`, `month`, `week`, `datetime-local`) or
//!   `1.05em + 6px` (`time`), whatever the font.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright), the bundled faces loaded with `@font-face` under the same
//! family names, each control `display: block; padding: 0; border: 0` plus
//! the case's `font` and `line-height`, its height read with
//! `getBoundingClientRect`.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");

/// The height of a control `(tag, type)` in `family` at `size` px and
/// `line_height`.
fn height(tag: &str, kind: Option<&str>, family: &str, size: f32, line_height: &str) -> f32 {
    styled_height(tag, kind, family, size, line_height, "")
}

/// [`height`] with `extra` declarations after the case's.
fn styled_height(
    tag: &str,
    kind: Option<&str>,
    family: &str,
    size: f32,
    line_height: &str,
    extra: &str,
) -> f32 {
    let mut d = RinchDocument::new();
    for (bytes, name) in [(INTER, "InterT"), (GROTESK, "Grotesk")] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(name),
                ..Default::default()
            }),
        );
    }
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    let e = d.create_element(tag);
    if let Some(kind) = kind {
        d.set_attribute(e, "type", kind);
    }
    d.set_attribute(
        e,
        "style",
        &format!(
            "display: block; padding: 0; border: 0; font: {size}px {family}; \
             line-height: {line_height}; {extra}"
        ),
    );
    if tag == "select" {
        let option = d.create_element("option");
        let label = d.create_text("xy");
        d.append_child(option, label);
        d.append_child(e, option);
    }
    d.append_child(body, e);
    d.resolve_layout(800.0, 600.0);
    d.tree.get(e.0).unwrap().layout.height
}

fn check(tag: &str, kind: Option<&str>, cases: &[(&str, f32, &str, f32)]) {
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(family, size, lh, want)| {
            let got = height(tag, kind, family, size, lh);
            (got != want)
                .then(|| format!("{tag} {kind:?} {size}px {family} at {lh}: {got}, Chrome {want}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// A closed `<select>` is its font's normal line plus 2 at any
/// `line-height`: 20px Inter 26 and Space Grotesk 28 at `10px`, `normal`,
/// `40px`, `1` and `0`; 16px Inter 22.
#[test]
fn a_select_ignores_its_line_height() {
    let mut cases = Vec::new();
    for lh in ["10px", "normal", "40px", "1", "0", "3"] {
        cases.push(("InterT", 20.0, lh, 26.0));
        cases.push(("Grotesk", 20.0, lh, 28.0));
        cases.push(("InterT", 16.0, lh, 22.0));
    }
    check("select", None, &cases);
}

/// A date input is its line plus 2, and never shorter than `1em + 4px`.
/// Chrome 159 at 20px Inter: `10px`, `20px`, `21px`, `1` and `0` give 24,
/// `24px` 26, `25px` 27, `40px` 42, `normal` (a 24px line) 26; in Space
/// Grotesk (a 26px line) `normal` is 28 and `0` 24. At 10px Inter `0` and
/// `normal` give 14 and `3` 32; at 16px `0` 20 and `normal` 22; at 40px
/// `0` 44.
#[test]
fn a_date_input_is_its_line_plus_two_and_at_least_its_indicator() {
    let cases = [
        ("InterT", 20.0, "10px", 24.0),
        ("InterT", 20.0, "20px", 24.0),
        ("InterT", 20.0, "21px", 24.0),
        ("InterT", 20.0, "1", 24.0),
        ("InterT", 20.0, "0", 24.0),
        ("InterT", 20.0, "24px", 26.0),
        ("InterT", 20.0, "25px", 27.0),
        ("InterT", 20.0, "40px", 42.0),
        ("InterT", 20.0, "normal", 26.0),
        ("Grotesk", 20.0, "normal", 28.0),
        ("Grotesk", 20.0, "0", 24.0),
        ("InterT", 10.0, "0", 14.0),
        ("InterT", 10.0, "normal", 14.0),
        ("InterT", 10.0, "3", 32.0),
        ("InterT", 16.0, "0", 20.0),
        ("InterT", 16.0, "normal", 22.0),
        ("InterT", 40.0, "0", 44.0),
    ];
    for kind in ["date", "month", "week", "datetime-local", "DATE"] {
        check("input", Some(kind), &cases);
    }
}

/// A time input's floor is `1.05em + 6px`: Chrome 159 at 20px Inter gives
/// 27 at `10px`, `normal`, `25px` and `0`, 28 at `26px`, 42 at `40px`; in
/// Space Grotesk 28 at `normal`; at 10px Inter 16.5, which rinch's whole
/// pixel layout rounds to 17; at 40px 48.
#[test]
fn a_time_input_is_its_line_plus_two_and_at_least_its_indicator() {
    check(
        "input",
        Some("time"),
        &[
            ("InterT", 20.0, "10px", 27.0),
            ("InterT", 20.0, "normal", 27.0),
            ("InterT", 20.0, "25px", 27.0),
            ("InterT", 20.0, "0", 27.0),
            ("InterT", 20.0, "26px", 28.0),
            ("InterT", 20.0, "40px", 42.0),
            ("Grotesk", 20.0, "normal", 28.0),
            ("InterT", 10.0, "0", 17.0),
            ("InterT", 40.0, "0", 48.0),
        ],
    );
}

/// The controls around them keep their own rules: a text `<input>` at
/// `10px` is held at its normal line (#3779, 24), a `button` input keeps
/// its `line-height` (10).
#[test]
fn text_and_button_inputs_keep_their_rules() {
    check("input", None, &[("InterT", 20.0, "10px", 24.0)]);
    check("input", Some("button"), &[("InterT", 20.0, "10px", 10.0)]);
}

/// #3830: `field-sizing: content` leaves a date/time input's height as it
/// is: Chrome 159 at 20px Inter gives a date 24 at `10px` and `0`, 26 at
/// `normal`, 42 at `40px`, and a time 27 at `10px`, `normal` and `0`, 42 at
/// `40px`, with it and without it. (A text input's width is what it
/// changes, not its line.)
#[test]
fn field_sizing_content_keeps_a_pickers_height() {
    let cases: &[(&str, &str, f32)] = &[
        ("date", "10px", 24.0),
        ("date", "0", 24.0),
        ("date", "normal", 26.0),
        ("date", "40px", 42.0),
        ("month", "10px", 24.0),
        ("datetime-local", "normal", 26.0),
        ("time", "10px", 27.0),
        ("time", "normal", 27.0),
        ("time", "0", 27.0),
        ("time", "40px", 42.0),
    ];
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|&(kind, lh, want)| {
            let got = styled_height(
                "input",
                Some(kind),
                "InterT",
                20.0,
                lh,
                "field-sizing: content",
            );
            (got != want).then(|| format!("{kind} at {lh}: {got}, Chrome {want}"))
        })
        .collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

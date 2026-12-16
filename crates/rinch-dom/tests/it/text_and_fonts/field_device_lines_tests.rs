//! A text control's lines painted off device scale 1, against Chrome 159:
//!
//! - #3800: each of a `<textarea>`'s lines stands on its 1x baseline times
//!   the scale, and a glyph whose baseline falls on a half device px is
//!   drawn on the row below, as Chrome draws both.
//! - #3792: an `<input>`'s caret (and text) is cut at the field's padding
//!   box when its line is taller than the field.
//!
//! Every expected value is Chrome 159's (Linux, headless, through
//! Playwright with `deviceScaleFactor` 1, 1.5 and 2), the bundled faces
//! loaded with `@font-face` under the same family names, the control
//! `display: block; margin: 10px 0 0; padding: 0; border: 0`, the rows
//! counted from the field's top. Ink is read with the text black and the
//! caret hidden; the caret as the rows that differ with it shown
//! (`caret-color: black`, the text transparent).

use super::caret_device_scale_tests::{TOP, paint_doc};
use super::caret_primary_font_tests::{doc, element, field};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// A focused `<textarea>` of five `E` lines in 15px Inter at
/// `line-height`, its caret at byte `caret` and shown or not.
fn textarea(line_height: &str, caret: usize, shown: bool) -> (RinchDocument, NodeId) {
    let mut d = doc();
    let body = d.body();
    let ta = element(
        &mut d,
        body,
        "textarea",
        &format!(
            "display: block; margin: {TOP}px 0 0 0; padding: 0; border: 0; width: 60px; \
             height: 120px; font: 15px InterT; line-height: {line_height}; color: black; \
             background: white"
        ),
    );
    d.set_attribute(ta, "value", "E\nE\nE\nE\nE");
    d.set_attribute(ta, "data-focused", "true");
    d.set_attribute(ta, "data-cursor-pos", &caret.to_string());
    d.set_attribute(
        ta,
        "data-cursor-visible",
        if shown { "true" } else { "false" },
    );
    (d, ta)
}

/// The rows below the field's top where columns `0..12` (CSS px) hold any
/// ink, in `d` painted at `scale`.
fn ink_rows(d: &mut RinchDocument, scale: f64) -> Vec<i64> {
    let (lum, w) = paint_doc(d, scale);
    lum.chunks(w)
        .enumerate()
        .filter(|(_, row)| row[..(12.0 * scale) as usize].iter().any(|&l| l < 250))
        .map(|(row, _)| row as i64 - (TOP * scale) as i64)
        .collect()
}

/// The last ink row of each run of inked rows, exclusive: each `E`'s
/// baseline row (an `E`'s foot is flat on the baseline).
fn baselines(rows: &[i64]) -> Vec<i64> {
    rows.iter()
        .enumerate()
        .filter(|&(i, &r)| rows.get(i + 1) != Some(&(r + 1)))
        .map(|(_, &r)| r + 1)
        .collect()
}

/// The caret's rows, `(top, bottom)` below the field's top in device px,
/// each edge row counted by how much of it the caret covers: the rows that
/// differ between the painting with the caret shown and without.
fn caret_rows(build: impl Fn(bool) -> RinchDocument, scale: f64) -> (f64, f64) {
    let (on, w) = paint_doc(&mut build(true), scale);
    let (off, _) = paint_doc(&mut build(false), scale);
    let cover: Vec<(usize, f64)> = on
        .chunks(w)
        .zip(off.chunks(w))
        .enumerate()
        .filter_map(|(row, (a, b))| {
            let c = a.iter().zip(b).map(|(a, b)| b.abs_diff(*a)).max()?;
            (c > 0).then_some((row, c as f64 / 255.0))
        })
        .collect();
    let (first, top_cover) = *cover.first().expect("a caret is painted");
    let (last, bottom_cover) = *cover.last().expect("a caret is painted");
    let field_top = TOP * scale;
    (
        first as f64 + 1.0 - top_cover - field_top,
        last as f64 + bottom_cover - field_top,
    )
}

/// #3800. A textarea's lines stand on their 1x baselines times the scale,
/// half up. Chrome 159 at `line-height: 22.5px` (1x baselines 16 39 61 84
/// 106): 24 59 92 126 159 at 1.5 and 32 78 122 168 212 at 2; at `normal`, a
/// 19px line (15 34 53 72 91): 23 51 80 108 137 and 30 68 106 144 182. The
/// device-scale layout's own lines, which parley rounds at the device
/// scale, stood on 25 59 93 126 160 and 33 78 123 168 213, and at `normal`
/// on 22 49 76 103 130 (a 27px device line, not 19 × 1.5).
#[test]
fn a_textareas_lines_stand_on_their_1x_baselines_scaled() {
    let cases: [(&str, f64, [i64; 5]); 6] = [
        ("22.5px", 1.0, [16, 39, 61, 84, 106]),
        ("22.5px", 1.5, [24, 59, 92, 126, 159]),
        ("22.5px", 2.0, [32, 78, 122, 168, 212]),
        ("normal", 1.0, [15, 34, 53, 72, 91]),
        ("normal", 1.5, [23, 51, 80, 108, 137]),
        ("normal", 2.0, [30, 68, 106, 144, 182]),
    ];
    for (line_height, scale, chrome) in cases {
        let (mut d, _) = textarea(line_height, 0, false);
        let rows = ink_rows(&mut d, scale);
        assert_eq!(
            baselines(&rows),
            chrome,
            "line-height {line_height} @{scale}"
        );
    }
}

/// #3800, #3784. A textarea's caret on a later line is that line's 1x
/// caret rect scaled: Chrome 159 at `line-height: 22.5px` draws the caret
/// after the second line's `E` over 24..43 at 1x, 36..64.5 at 1.5 and 48..86
/// at 2, and after the third's over 46..65, 69..97.5 and 92..130.
#[test]
fn a_textareas_caret_on_a_later_line_is_its_1x_rect_scaled() {
    let cases: [(usize, f64, (f64, f64)); 6] = [
        (3, 1.0, (24.0, 43.0)),
        (3, 1.5, (36.0, 64.5)),
        (3, 2.0, (48.0, 86.0)),
        (5, 1.0, (46.0, 65.0)),
        (5, 1.5, (69.0, 97.5)),
        (5, 2.0, (92.0, 130.0)),
    ];
    for (caret, scale, chrome) in cases {
        let (top, bottom) = caret_rows(|shown| textarea("22.5px", caret, shown).0, scale);
        assert!(
            (top - chrome.0).abs() < 0.02 && (bottom - chrome.1).abs() < 0.02,
            "caret {caret} @{scale}: {top}..{bottom}, Chrome {chrome:?}"
        );
    }
}

/// An `<input>` holding `xy`, styled `style`, its caret after the `x`.
fn input(style: &str, shown: bool) -> RinchDocument {
    let (mut d, input) = field(
        None,
        &format!("{style}; margin: {TOP}px 0 0 0; color: black; background: white; width: 100px"),
    );
    d.set_attribute(
        input,
        "data-cursor-visible",
        if shown { "true" } else { "false" },
    );
    d
}

/// #3800. A glyph whose baseline falls on a half device px is drawn on the
/// row below, half up, as Chrome does: at 1.5 the `x`'s foot is on 26 for a
/// 20px `"Rinch Axis Test", Inter` field (baseline 17 × 1.5 = 25.5), 23 for
/// 15px Inter (22.5) and 38 for 15px Inter at `line-height: 40px` (37.5).
/// rinch drew them on 25, 22 and 37: the line's place, worked out in `f32`
/// through the 1x layout, came to 25.4999.
#[test]
fn a_baseline_on_a_half_device_px_is_drawn_on_the_row_below() {
    for (style, chrome) in [
        ("font-family: AxisFace, InterT; font-size: 20px", 26),
        ("font-family: InterT; font-size: 15px", 23),
        (
            "font-family: InterT; font-size: 15px; line-height: 40px",
            38,
        ),
    ] {
        let mut d = input(style, false);
        let (lum, w) = paint_doc(&mut d, 1.5);
        // Device columns 1..10 (CSS 0.67..6.67) hold the `x` alone.
        let last = lum
            .chunks(w)
            .enumerate()
            .rfind(|(_, row)| row[1..10].iter().any(|&l| l < 128))
            .map(|(row, _)| row as i64 + 1 - (TOP * 1.5) as i64);
        assert_eq!(last, Some(chrome), "{style}");
    }
}

/// #3792. An `<input>`'s caret is cut at the field when its line is taller
/// than the field: a 20px `"Rinch Axis Test", Inter` field holding `xy` is
/// 20 tall (the face's line) and its line 24 (Inter's `y`), the caret 1px
/// below its top and 20 tall. Chrome 159 draws it over 1..20 at 1x, 1.5..30
/// at 1.5 and 2..40 at 2; rinch painted it to 21, 31.5 and 42, past the
/// field's bottom.
#[test]
fn an_inputs_caret_is_cut_at_the_field() {
    const AXIS: &str = "font-family: AxisFace, InterT; font-size: 20px";
    for (scale, chrome) in [(1.0, (1.0, 20.0)), (1.5, (1.5, 30.0)), (2.0, (2.0, 40.0))] {
        let (top, bottom) = caret_rows(|shown| input(AXIS, shown), scale);
        assert!(
            (top - chrome.0).abs() < 0.02 && (bottom - chrome.1).abs() < 0.02,
            "@{scale}: {top}..{bottom}, Chrome {chrome:?}"
        );
    }
}

/// #3816. A textarea exactly as wide as its first line's text breaks where
/// it does at 1x at every device scale. Chrome 159, 15px Inter under
/// `font-size-adjust: 0.55` at `line-height: 22.5px`, the width the span
/// width of `Wxe hEn mno` (98.28125px) or `Wxe hEn` (62.8125px): three lines
/// on 24 59 92 at 1.5 and 32 78 122 at 2, or four on 24 59 92 126 and 32 78
/// 122 168, as at 1x. The widths here are rinch's own widths of that text
/// (98.26996, 62.79834), where the device-scale layout broke a word early
/// at 1.5: its first two lines then stood on the 1x first line, drawn over
/// each other, and the last line was empty (`[24, 59]` and `[24, 59, 92]`).
#[test]
fn a_textarea_breaks_its_device_lines_where_its_1x_lines_break() {
    let cases: [(&str, f64, &[i64]); 4] = [
        ("98.26996px", 1.5, &[24, 59, 92]),
        ("98.26996px", 2.0, &[32, 78, 122]),
        ("62.79834px", 1.5, &[24, 59, 92, 126]),
        ("62.79834px", 2.0, &[32, 78, 122, 168]),
    ];
    for (width, scale, chrome) in cases {
        let mut d = doc();
        let body = d.body();
        let ta = element(
            &mut d,
            body,
            "textarea",
            &format!(
                "display: block; margin: {TOP}px 0 0 0; padding: 0; border: 0; width: {width}; \
                 height: 120px; font: 15px InterT; font-size-adjust: 0.55; \
                 line-height: 22.5px; color: black; background: white"
            ),
        );
        d.set_attribute(ta, "value", "Wxe hEn mno Eat rst uvz AB HRS");
        let rows = ink_rows_across(&mut d, scale);
        assert_eq!(baselines(&rows), chrome, "width {width} @{scale}");
    }
}

/// [`ink_rows`] across the field's whole width (CSS px `0..100`).
fn ink_rows_across(d: &mut RinchDocument, scale: f64) -> Vec<i64> {
    let (lum, w) = paint_doc(d, scale);
    lum.chunks(w)
        .enumerate()
        .filter(|(_, row)| row[..(100.0 * scale) as usize].iter().any(|&l| l < 250))
        .map(|(row, _)| row as i64 - (TOP * scale) as i64)
        .collect()
}

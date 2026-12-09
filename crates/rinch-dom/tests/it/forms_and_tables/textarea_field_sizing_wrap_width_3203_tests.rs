//! #3203 (review): a `field-sizing: content` `<textarea>` is measured with
//! its text broken at Taffy's **unrounded** content width, so paint, the
//! caret and the scroll extent must break it at that width too. They broke
//! it at the rounded `layout.width`, and where a line fit within that
//! rounding of the column's edge, paint wrapped one more line than the
//! measure had counted: the box was a line short and scrolled by it.
//!
//! The sweep lays the paragraph out at every quarter pixel of width behind
//! every quarter pixel of left margin, so the rounding meets each line end
//! from both sides. The measured line count is the content box over the
//! line height; the painted one is the lines of the one text builder paint
//! shapes with (`form_control::field_text_layout`).

use super::textarea_field_sizing_3203_tests::{PARAGRAPH, el, height, holder, new_doc, textarea};
use rinch_core::dom::{DomScroll, NodeId};
use rinch_dom::RinchDocument;

/// The line height `TEXT` declares, and the padding and border `BOX` adds
/// above and below the content box.
const LINE: f32 = 20.0;
const PAD_Y: f32 = 12.0;

/// The lines the box was sized for, and the lines paint draws in it.
fn measured_and_painted_lines(doc: &mut RinchDocument, ta: NodeId) -> (usize, usize) {
    let measured = ((height(doc, ta) - PAD_Y) / LINE).round() as usize;
    let node = doc.tree.get(ta.0).unwrap();
    let painted = rinch_dom::form_control::field_text_layout(
        node,
        PARAGRAPH,
        1.0,
        None,
        &mut doc.font_cx,
        &mut doc.layout_cx,
    )
    .len();
    (measured, painted)
}

/// The widths 300..=340px in quarter pixels.
fn widths() -> impl Iterator<Item = f32> {
    (0..=160).map(|i| 300.0 + i as f32 * 0.25)
}

const MARGINS: [f32; 4] = [0.0, 0.25, 0.5, 0.75];

/// Every `(margin, width, textarea)` of the sweep that disagrees, with its
/// measured and painted line counts and its scroll and client heights.
fn disagreements(
    doc: &mut RinchDocument,
    tas: &[(f32, f32, NodeId)],
) -> Vec<(f32, f32, usize, usize, f64, f64)> {
    let mut bad = Vec::new();
    for &(margin, width, ta) in tas {
        let (measured, painted) = measured_and_painted_lines(doc, ta);
        let (scroll, client) = (doc.scroll_height(ta), doc.client_height(ta));
        if measured != painted || scroll != client {
            bad.push((margin, width, measured, painted, scroll, client));
        }
    }
    bad
}

/// A block-level textarea at each width behind each margin: its lines are
/// the lines it was measured with, and nothing is left to scroll.
#[test]
fn block_textareas_paint_the_lines_they_were_measured_with() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let mut tas = Vec::new();
    for margin in MARGINS {
        for width in widths() {
            let style = format!("display: block; margin-left: {margin}px; width: {width}px");
            tas.push((margin, width, textarea(&mut doc, h, PARAGRAPH, &style)));
        }
    }
    doc.resolve_layout(800.0, 600.0);
    let bad = disagreements(&mut doc, &tas);
    assert!(
        bad.is_empty(),
        "{} of {} disagree (margin, width, measured, painted, scroll, client): {:?}",
        bad.len(),
        tas.len(),
        &bad[..bad.len().min(8)]
    );
}

/// The same for an inline-block textarea (the default display), whose box
/// is laid out through its line's atomic-inline measure: the unrounded
/// width it is painted at is the one it was finally laid out at.
#[test]
fn inline_block_textareas_paint_the_lines_they_were_measured_with() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let mut tas = Vec::new();
    for margin in MARGINS {
        for width in widths() {
            let line = el(&mut doc, h, "div", &format!("padding-left: {margin}px"));
            let style = format!("width: {width}px");
            tas.push((margin, width, textarea(&mut doc, line, PARAGRAPH, &style)));
        }
    }
    doc.resolve_layout(800.0, 600.0);
    let bad = disagreements(&mut doc, &tas);
    assert!(
        bad.is_empty(),
        "{} of {} disagree (margin, width, measured, painted, scroll, client): {:?}",
        bad.len(),
        tas.len(),
        &bad[..bad.len().min(8)]
    );
}

/// Two cases the sweep found before the fix, pinned: behind a 0.5px margin
/// a 321.5px column was measured at 4 lines and painted 5 (the rounded
/// column, 321px, broke a line again: scroll 100 over a client 80), and
/// behind 0.25px a 321.25px one was measured at 5 and painted 4 (the rounded
/// column, 322px, held a word the measure had wrapped: the box a line taller
/// than its text).
#[test]
fn the_rounded_column_breaks_no_line_the_measure_did_not() {
    for (margin, width, lines) in [(0.5, 321.5, 4), (0.25, 321.25, 5)] {
        let mut doc = new_doc();
        let h = holder(&mut doc);
        let style = format!("display: block; margin-left: {margin}px; width: {width}px");
        let ta = textarea(&mut doc, h, PARAGRAPH, &style);
        doc.resolve_layout(800.0, 600.0);
        let case = format!("margin {margin}, width {width}");
        assert_eq!(
            measured_and_painted_lines(&mut doc, ta),
            (lines, lines),
            "{case}"
        );
        assert_eq!(height(&doc, ta), lines as f32 * LINE + PAD_Y, "{case}");
        assert_eq!(doc.scroll_height(ta), doc.client_height(ta), "{case}");
    }
}

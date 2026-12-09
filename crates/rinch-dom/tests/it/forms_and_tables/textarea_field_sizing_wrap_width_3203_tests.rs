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
use rinch_core::dom::{DomContent, DomScroll, NodeId};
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
///
/// Taffy lays an atomic inline out at its own origin and the inline
/// formatting context places it, so its rounded width is its border-box
/// width rounded to the nearest pixel whatever margin, padding or inline
/// content precedes it: a fractional offset cannot move the rounding, and
/// a quarter-pixel sweep never put a break inside it (this paragraph breaks
/// between 321.4375px and 321.453125px of column, which rounds down to 321).
/// So the widths are swept in 1/32 px: before the fix, 321.46875px was
/// measured at 4 lines and painted 5.
#[test]
fn inline_block_textareas_paint_the_lines_they_were_measured_with() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let mut tas = Vec::new();
    for i in 0..=40 * 32 {
        let width = 300.0 + i as f32 / 32.0;
        let line = el(&mut doc, h, "div", "");
        let style = format!("width: {width}px");
        tas.push((0.0, width, textarea(&mut doc, line, PARAGRAPH, &style)));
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

/// A fixed-height block textarea filling a `width`px column: its rounded box
/// is the same at every width this test gives it, its lines are not. It
/// hides its overflow, so no scrollbar narrows the column.
fn fixed_textarea_in(doc: &mut RinchDocument, width: f32) -> (NodeId, NodeId) {
    let h = holder(doc);
    let column = el(doc, h, "div", &format!("width: {width}px"));
    let style = "display: block; box-sizing: border-box; width: 100%; field-sizing: fixed; \
                 height: 74px; overflow: hidden";
    (column, textarea(doc, column, PARAGRAPH, style))
}

/// The painted lines and scroll height of a fresh document's textarea in a
/// `width`px column.
fn fresh(width: f32) -> (usize, f64) {
    let mut doc = new_doc();
    let (_, ta) = fixed_textarea_in(&mut doc, width);
    doc.resolve_layout(800.0, 600.0);
    (
        measured_and_painted_lines(&mut doc, ta).1,
        doc.scroll_height(ta),
    )
}

/// A later layout that moves only a textarea's unrounded width: its column
/// goes from 337.25px to 337.46875px, so its content box from 321.25px
/// (5 lines) to 321.46875px (4 lines; the break is at about 321.45px) while
/// its rounded box stays 337px wide and 74px tall. Nothing in layout's
/// rounded results moved, so only `clamp_scroll_offsets` noticing the new
/// width repaints it, and the text it paints and scrolls through must be a
/// fresh document's at the new width, not the old one's. Before the fix it
/// painted 5 lines at both widths; with the width recorded only once it
/// keeps the old width's 5; with the repaint dropped the textarea is not in
/// the frame's dirty nodes.
#[test]
fn a_layout_that_moves_only_the_unrounded_width_repaints_the_new_lines() {
    let (before, after) = (337.25, 337.46875);
    let (old_lines, old_scroll) = fresh(before);
    let (new_lines, new_scroll) = fresh(after);
    assert_eq!(
        (old_lines, new_lines),
        (5, 4),
        "the widths straddle a break"
    );

    let mut doc = new_doc();
    let (column, ta) = fixed_textarea_in(&mut doc, before);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(measured_and_painted_lines(&mut doc, ta).1, old_lines);
    assert_eq!(doc.scroll_height(ta), old_scroll);
    let rounded = doc.tree.get(ta.0).unwrap().layout;
    doc.tree.consume_paint_dirty();

    doc.set_attribute(column, "style", &format!("width: {after}px"));
    doc.resolve_layout(800.0, 600.0);
    let moved = doc.tree.get(ta.0).unwrap().layout;
    assert_eq!(
        (moved.x, moved.y, moved.width, moved.height),
        (rounded.x, rounded.y, rounded.width, rounded.height),
        "the rounded box did not move"
    );
    assert!(
        doc.tree.damage.paint_dirty_nodes.contains(&ta.0),
        "the textarea is repainted"
    );
    assert_eq!(measured_and_painted_lines(&mut doc, ta).1, new_lines);
    assert_eq!(doc.scroll_height(ta), new_scroll);
}

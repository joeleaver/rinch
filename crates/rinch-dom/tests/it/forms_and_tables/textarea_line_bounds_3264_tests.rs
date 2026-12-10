//! #3264: a `<textarea>`'s line bounds (`data-rinch-min-lines` and
//! `data-rinch-max-lines`, which `Textarea`'s `min_rows`/`max_rows` write)
//! clamp its **content** height, so the box around the lines is its own
//! padding and border under its own `box-sizing`, and an author's
//! `min-height`/`max-height` clamp the result as they clamp any box's.
//!
//! Before, the component wrote the bounds as an inline `min-height`/
//! `max-height` in the stylesheet's default padding: a field restyled to
//! `padding: 2px 0 6px; border: none` got a one-line floor 18px too tall, and
//! the inline floor beat the app's own `min-height`. Every number here is
//! lines × 20px plus the box's own padding and border.

use rinch_core::dom::line_bounds::{MAX_LINES_ATTR, MIN_LINES_ATTR};
use rinch_core::dom::{DomContent, DomScroll, NodeId};
use rinch_dom::RinchDocument;

use super::textarea_field_sizing_3203_tests::{TEXT, el, height, holder, new_doc};

/// Postrinch's composer box (#3264): no border, 2px above and 6px below.
const RESTYLED: &str = "padding: 2px 0 6px; border: none; margin: 0; width: 300px";

/// A textarea in `parent` with `style`, `value` and line bounds `min`/`max`.
fn bounded(
    doc: &mut RinchDocument,
    parent: NodeId,
    style: &str,
    value: &str,
    min: Option<u32>,
    max: Option<u32>,
) -> NodeId {
    let ta = el(doc, parent, "textarea", &format!("{TEXT}; {style}"));
    doc.set_attribute(ta, "value", value);
    if let Some(n) = min {
        doc.set_attribute(ta, MIN_LINES_ATTR, &n.to_string());
    }
    if let Some(n) = max {
        doc.set_attribute(ta, MAX_LINES_ATTR, &n.to_string());
    }
    ta
}

fn lines(n: usize) -> String {
    vec!["x"; n].join("\n")
}

/// The floor is lines in the field's own padding and border: one line in
/// the restyled box is 20 + 8, three are 60 + 8, under either `box-sizing`.
#[test]
fn the_floor_follows_the_real_padding_and_border_under_both_box_sizings() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let mut ids = Vec::new();
    for sizing in ["content-box", "border-box"] {
        let style = format!("{RESTYLED}; box-sizing: {sizing}; field-sizing: content");
        ids.push((
            bounded(&mut doc, h, &style, "", Some(1), Some(10)),
            bounded(&mut doc, h, &style, "", Some(3), Some(10)),
            bounded(&mut doc, h, &style, &lines(2), Some(3), Some(10)),
        ));
    }
    // And a thick border and padding: 3 lines, 10 + 10 padding, 4 + 4 border.
    let thick = "padding: 10px; border: 4px solid black; margin: 0; width: 300px; \
                 field-sizing: content; box-sizing: border-box";
    let thick = bounded(&mut doc, h, thick, "", Some(3), None);
    doc.resolve_layout(800.0, 900.0);
    for (one, three, two_typed) in ids {
        assert_eq!(height(&doc, one), 28.0, "one line and 8px of padding");
        assert_eq!(height(&doc, three), 68.0, "three lines and 8px");
        assert_eq!(height(&doc, two_typed), 68.0, "two typed lines: the floor");
    }
    assert_eq!(height(&doc, thick), 60.0 + 20.0 + 8.0);
}

/// The cap is lines in the field's own terms too: ten lines and 8px of
/// padding, the rest scrolling inside, under either `box-sizing`.
#[test]
fn the_cap_follows_the_real_padding_and_border_under_both_box_sizings() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let mut ids = Vec::new();
    for sizing in ["content-box", "border-box"] {
        let style = format!("{RESTYLED}; box-sizing: {sizing}; field-sizing: content");
        ids.push(bounded(&mut doc, h, &style, &lines(14), Some(1), Some(10)));
    }
    doc.resolve_layout(800.0, 900.0);
    for ta in ids {
        assert_eq!(height(&doc, ta), 208.0, "ten lines and 8px of padding");
        assert_eq!(doc.client_height(ta), 208.0, "the padding box");
        assert_eq!(doc.scroll_height(ta), 14.0 * 20.0 + 8.0, "the rest scrolls");
    }
}

/// An author's `min-height` applies on top of the floor: above it, it wins
/// (12px of content box is under one line, 40px is over it); below
/// it, the floor stays. Under `border-box` the author's value is the border
/// box, as it is for any box.
#[test]
fn an_author_min_height_clamps_on_top_of_the_floor() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let base = format!("{RESTYLED}; field-sizing: content");
    let below = bounded(
        &mut doc,
        h,
        &format!("{base}; min-height: 12px"),
        "",
        Some(1),
        Some(10),
    );
    let above = bounded(
        &mut doc,
        h,
        &format!("{base}; min-height: 40px"),
        "",
        Some(1),
        Some(10),
    );
    let above_bb = bounded(
        &mut doc,
        h,
        &format!("{base}; box-sizing: border-box; min-height: 90px"),
        "",
        Some(3),
        Some(10),
    );
    let below_bb = bounded(
        &mut doc,
        h,
        &format!("{base}; box-sizing: border-box; min-height: 30px"),
        "",
        Some(3),
        Some(10),
    );
    doc.resolve_layout(800.0, 900.0);
    assert_eq!(height(&doc, below), 28.0, "the one-line floor: 20 + 8");
    assert_eq!(
        height(&doc, above),
        48.0,
        "40px of content-box min-height + 8"
    );
    assert_eq!(height(&doc, above_bb), 90.0, "the author's border box");
    assert_eq!(height(&doc, below_bb), 68.0, "the three-line floor");
}

/// An author's `max-height` under the cap wins, as it does on any box.
#[test]
fn an_author_max_height_under_the_cap_wins() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let style = format!("{RESTYLED}; field-sizing: content; max-height: 100px");
    let ta = bounded(&mut doc, h, &style, &lines(14), Some(1), Some(10));
    doc.resolve_layout(800.0, 900.0);
    assert_eq!(height(&doc, ta), 108.0, "100px of content box + 8");
}

/// `rows` still means nothing under `field-sizing: content` (Chrome), and
/// without it the bounds clamp the `rows` lines: `rows` above the cap is cut
/// to the cap, and under the floor is raised to it.
#[test]
fn rows_with_and_without_field_sizing() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let content = bounded(
        &mut doc,
        h,
        &format!("{RESTYLED}; field-sizing: content"),
        "a",
        Some(2),
        Some(4),
    );
    doc.set_attribute(content, "rows", "9");
    let fixed = bounded(&mut doc, h, RESTYLED, "a", None, Some(4));
    doc.set_attribute(fixed, "rows", "9");
    let floored = bounded(&mut doc, h, RESTYLED, "a", Some(3), None);
    doc.set_attribute(floored, "rows", "1");
    doc.resolve_layout(800.0, 900.0);
    assert_eq!(height(&doc, content), 48.0, "the two-line floor, not rows");
    assert_eq!(height(&doc, fixed), 88.0, "rows 9 cut to four lines");
    assert_eq!(height(&doc, floored), 68.0, "rows 1 floored at three lines");
}

/// Writing or removing a bound re-measures the field.
#[test]
fn a_bound_write_re_measures() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let style = format!("{RESTYLED}; field-sizing: content");
    let ta = bounded(&mut doc, h, &style, "", Some(1), None);
    doc.resolve_layout(800.0, 900.0);
    assert_eq!(height(&doc, ta), 28.0);
    doc.set_attribute(ta, MIN_LINES_ATTR, "4");
    doc.resolve_layout(800.0, 900.0);
    assert_eq!(height(&doc, ta), 88.0, "four lines");
    doc.remove_attribute(ta, MIN_LINES_ATTR);
    doc.resolve_layout(800.0, 900.0);
    assert_eq!(height(&doc, ta), 28.0, "Chrome's own one line");
}

/// An author `height` is bounded too, as the inline `min-height`/
/// `max-height` bound it in a browser: the measure is never asked for a
/// definite height, so the bounds are the box's own (review of #3286).
#[test]
fn an_author_height_is_bounded_under_both_box_sizings() {
    for sizing in ["content-box", "border-box"] {
        let mut doc = new_doc();
        let h = holder(&mut doc);
        let tall = format!("{RESTYLED}; box-sizing: {sizing}; height: 300px");
        let capped = bounded(&mut doc, h, &tall, "x", None, Some(3));
        let short = format!("{RESTYLED}; box-sizing: {sizing}; height: 10px");
        let floored = bounded(&mut doc, h, &short, "x", Some(2), None);
        let both = format!("{RESTYLED}; box-sizing: {sizing}; height: 300px; max-height: 50px");
        let author_cap = bounded(&mut doc, h, &both, "x", None, Some(3));
        doc.resolve_layout(800.0, 900.0);
        assert_eq!(height(&doc, capped), 68.0, "{sizing}: 3 lines + 8");
        assert_eq!(height(&doc, floored), 48.0, "{sizing}: 2 lines + 8");
        let want = if sizing == "border-box" { 50.0 } else { 58.0 };
        assert_eq!(
            height(&doc, author_cap),
            want,
            "{sizing}: the author's smaller cap"
        );
    }
}

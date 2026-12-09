//! #3203: a `<textarea>` under `field-sizing: content` is sized by its text —
//! wrapped lines included — not by `rows` and `cols`.
//!
//! Chrome 158 numbers, measured on this markup (16px font, `line-height:
//! 20px`, `padding: 5px 7px`, 1px border, `box-sizing: content-box`, so the
//! border box is the content box plus 12px down and 16px across): an empty
//! textarea is 32px tall (one line) and, at `width: auto`, 17px wide (a 1px
//! caret); `"a\nb\nc"` is 72 and `"a\n"` 52 (the trailing newline is a
//! line); `rows` is ignored; `min-height: 50px` on an empty one gives 62;
//! `max-height` caps it and the rest scrolls; `field-sizing` is not inherited,
//! though `field-sizing: inherit` takes the parent's; and it cascades as any
//! property (`!important`, then order).
//!
//! Where the number depends on how the text wraps, the oracle is a `<div>`
//! twin with the textarea's text style and `white-space: pre-wrap`: the same
//! text builder shapes both, so the textarea's content box must be exactly
//! the div's lines. Widths are off the round numbers (337px) so a wrap that
//! ignored the width could not agree by accident.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;

const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

/// The text style the textarea and its `<div>` twin share.
pub(super) const TEXT: &str = "font-family: ProbeFace; font-size: 16px; line-height: 20px";
/// The control's box: Chrome 158's numbers above are for this.
pub(super) const BOX: &str = "box-sizing: content-box; padding: 5px 7px; border: 1px solid black; \
                   margin: 0; field-sizing: content";
/// About four lines at 337px in Inter 16px; words, so it wraps between them.
pub(super) const PARAGRAPH: &str = "The quick brown fox jumps over the lazy dog while the \
                         patient cat watches from a sunny windowsill and counts \
                         every leaf that falls in the quiet autumn garden below";

pub(super) fn new_doc() -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    let registered = doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    assert_eq!(registered.len(), 1, "one file, one family");
    doc
}

pub(super) fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, style: &str) -> NodeId {
    let e = doc.create_element(tag);
    doc.set_attribute(e, "style", style);
    doc.append_child(parent, e);
    e
}

/// A 600px block to hold the controls, as Chrome's numbers were taken in.
pub(super) fn holder(doc: &mut RinchDocument) -> NodeId {
    let body = doc.body();
    el(doc, body, "div", "width: 600px")
}

/// A content-sized textarea in `parent` with `value` and the extra `style`.
pub(super) fn textarea(
    doc: &mut RinchDocument,
    parent: NodeId,
    value: &str,
    style: &str,
) -> NodeId {
    let ta = el(doc, parent, "textarea", &format!("{TEXT}; {BOX}; {style}"));
    doc.set_attribute(ta, "value", value);
    ta
}

/// The `<div>` twin of a textarea holding `text` in a `width`px column.
fn twin(doc: &mut RinchDocument, parent: NodeId, text: &str, width: f32) -> NodeId {
    let d = el(
        doc,
        parent,
        "div",
        &format!(
            "{TEXT}; white-space: pre-wrap; overflow-wrap: break-word; \
             width: {width}px"
        ),
    );
    let t = doc.create_text(text);
    doc.append_child(d, t);
    d
}

pub(super) fn size(doc: &RinchDocument, id: NodeId) -> (f32, f32) {
    let l = &doc.tree.get(id.0).unwrap().layout;
    (l.width, l.height)
}

pub(super) fn height(doc: &RinchDocument, id: NodeId) -> f32 {
    size(doc, id).1
}

/// The issue's case: a paragraph that wraps grows the box by its wrapped
/// lines. Before, it stayed at `rows` (2 lines, 52px) and the rest was cut.
#[test]
fn wrapped_lines_grow_the_box() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let ta = textarea(&mut doc, h, PARAGRAPH, "width: 337px");
    let d = twin(&mut doc, h, PARAGRAPH, 337.0);
    doc.resolve_layout(800.0, 600.0);
    let lines = height(&doc, d);
    assert!(
        lines >= 60.0,
        "the paragraph wraps to 3+ lines at 337px: {lines}"
    );
    assert_eq!(
        height(&doc, ta),
        lines + 12.0,
        "its lines plus padding and border"
    );
    assert_eq!(size(&doc, ta).0, 337.0 + 16.0, "a declared width is kept");
    // Nothing is left to scroll: every line is inside the box.
    assert_eq!(doc.scroll_height(ta), doc.client_height(ta));
}

/// Chrome 158: `""` 32, `"a\nb\nc"` 72, `"a\n"` 52 at `width: 400px`, and
/// `rows` does not count.
#[test]
fn hard_lines_and_the_empty_line_count_and_rows_does_not() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let empty = textarea(&mut doc, h, "", "width: 400px");
    let three = textarea(&mut doc, h, "a\nb\nc", "width: 400px");
    let trailing = textarea(&mut doc, h, "a\n", "width: 400px");
    let rows = textarea(&mut doc, h, "a", "width: 400px");
    doc.set_attribute(rows, "rows", "7");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, empty), 32.0, "Chrome 158: 32");
    assert_eq!(height(&doc, three), 72.0, "Chrome 158: 72");
    assert_eq!(height(&doc, trailing), 52.0, "Chrome 158: 52");
    assert_eq!(height(&doc, rows), 32.0, "Chrome 158: rows is ignored");
}

/// The text is measured at the width the box is given, so a narrower box
/// wraps more lines and grows; a wider one shrinks back.
#[test]
fn a_width_change_re_wraps_and_resizes() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let ta = textarea(&mut doc, h, PARAGRAPH, "width: 337px");
    let wide = twin(&mut doc, h, PARAGRAPH, 337.0);
    let narrow = twin(&mut doc, h, PARAGRAPH, 213.0);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), height(&doc, wide) + 12.0);
    doc.set_attribute(ta, "style", &format!("{TEXT}; {BOX}; width: 213px"));
    doc.resolve_layout(800.0, 600.0);
    assert!(
        height(&doc, narrow) > height(&doc, wide),
        "the fixture wraps more"
    );
    assert_eq!(height(&doc, ta), height(&doc, narrow) + 12.0, "at 213px");
    doc.set_attribute(ta, "style", &format!("{TEXT}; {BOX}; width: 337px"));
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), height(&doc, wide) + 12.0, "back at 337px");
}

/// A box whose width its container gives it — a block stretched across a
/// 337px column, a flex item stretched across one — breaks its text in its
/// content column, the width less its padding and border (here 80 + 2), as
/// paint draws it. Taffy hands a measure the border-box width, so breaking
/// at that wrapped too few lines and cut the last off.
#[test]
fn a_stretched_box_wraps_in_its_content_column() {
    let mut doc = new_doc();
    let body = doc.body();
    let column = el(&mut doc, body, "div", "width: 337px");
    let wide_pad = "display: block; padding: 5px 40px";
    let block = textarea(&mut doc, column, PARAGRAPH, wide_pad);
    let flex = el(
        &mut doc,
        body,
        "div",
        "width: 337px; display: flex; flex-direction: column",
    );
    let item = textarea(&mut doc, flex, PARAGRAPH, "padding: 5px 40px");
    let d = twin(&mut doc, body, PARAGRAPH, 337.0 - 82.0);
    let border_box = twin(&mut doc, body, PARAGRAPH, 337.0);
    doc.resolve_layout(800.0, 900.0);
    assert!(
        height(&doc, d) > height(&doc, border_box),
        "the fixture wraps more in the content column"
    );
    for ta in [block, item] {
        assert_eq!(size(&doc, ta), (337.0, height(&doc, d) + 12.0));
        assert_eq!(doc.scroll_height(ta), doc.client_height(ta));
    }
}

/// A value write restyles nothing, but the box follows the text: set by the
/// `value` attribute, or by the text child (its default value).
#[test]
fn a_value_or_text_child_change_re_measures() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let ta = textarea(&mut doc, h, "one line", "width: 337px");
    let d = twin(&mut doc, h, PARAGRAPH, 337.0);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), 32.0);
    doc.set_attribute(ta, "value", PARAGRAPH);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), height(&doc, d) + 12.0, "the value grew");
    doc.set_attribute(ta, "value", "a\nb");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), 52.0, "and shrank");

    let child = el(
        &mut doc,
        h,
        "textarea",
        &format!("{TEXT}; {BOX}; width: 337px"),
    );
    let t = doc.create_text("a");
    doc.append_child(child, t);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, child), 32.0);
    doc.set_text_content(t, "a\nb\nc\nd");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, child), 92.0, "four lines from the text child");
}

/// An empty value is sized by its placeholder (Chrome 158: a placeholder that
/// wraps to three lines at 337px gives 72, as the value would).
#[test]
fn an_empty_value_is_sized_by_its_placeholder() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let ta = textarea(&mut doc, h, "", "width: 337px");
    doc.set_attribute(ta, "placeholder", PARAGRAPH);
    let d = twin(&mut doc, h, PARAGRAPH, 337.0);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), height(&doc, d) + 12.0);
    // A typed value replaces it.
    doc.set_attribute(ta, "value", "x");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), 32.0);
    // Emptied, a placeholder written after layout sizes it again.
    doc.set_attribute(ta, "value", "");
    doc.resolve_layout(800.0, 600.0);
    doc.set_attribute(ta, "placeholder", "a\nb\nc");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, ta), 72.0);
}

/// `min-height` and `max-height` clamp it; past `max-height` the text
/// scrolls inside (Chrome 158: `max-height: 63px` → 75, and the scroll
/// extent is the whole text inside the 5px top and bottom padding, #3212).
#[test]
fn min_and_max_height_clamp_and_the_rest_scrolls() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let floor = textarea(&mut doc, h, "", "width: 337px; min-height: 50px");
    let capped = textarea(&mut doc, h, PARAGRAPH, "width: 337px; max-height: 43px");
    let d = twin(&mut doc, h, PARAGRAPH, 337.0);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, floor), 62.0, "Chrome 158: 62");
    assert_eq!(height(&doc, capped), 55.0, "max-height 43 + 12");
    let lines = height(&doc, d) as f64;
    assert!(
        doc.client_height(capped) < doc.scroll_height(capped),
        "the text overflows the capped box and scrolls"
    );
    assert!(
        doc.scroll_height(capped) == lines + 10.0,
        "the scroll extent is the text and its padding: {} vs {lines} + 10",
        doc.scroll_height(capped)
    );
}

/// `width: auto` is the text's own width (Chrome 158: `"abc"` is its text
/// width plus 16), 1px for nothing (17), and the room it is given for a
/// paragraph, which then wraps there.
#[test]
fn an_auto_width_is_the_text_width_up_to_the_room() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let empty = textarea(&mut doc, h, "", "");
    let abc = textarea(&mut doc, h, "abc", "");
    let long = textarea(&mut doc, h, PARAGRAPH, "display: block");
    let span_holder = el(&mut doc, h, "div", "");
    let span = el(
        &mut doc,
        span_holder,
        "span",
        &format!("{TEXT}; white-space: pre; display: inline-block"),
    );
    let t = doc.create_text("abc");
    doc.append_child(span, t);
    let d = twin(&mut doc, h, PARAGRAPH, 600.0 - 16.0);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(size(&doc, empty), (17.0, 32.0), "Chrome 158: 17 x 32");
    let text_w = size(&doc, span).0;
    let (w, ht) = size(&doc, abc);
    assert!(
        w >= text_w + 16.0 && w <= text_w + 17.0,
        "the text's width (rounded up) plus 16: {w} for {text_w}"
    );
    assert_eq!(ht, 32.0);
    // A block fills its line; the paragraph wraps in that column.
    assert_eq!(size(&doc, long), (600.0, height(&doc, d) + 12.0));
}

/// Inside a shrink-to-fit container (an inline-block, a float), the auto
/// width is the text's, and every line is drawn inside the box: the column
/// it is laid out at does not break the text again.
#[test]
fn a_shrink_to_fit_column_holds_every_line() {
    // Texts whose widths have every kind of fraction, each behind a left
    // margin with a fraction, so layout's pixel rounding meets them all.
    const TEXTS: [&str; 8] = [
        "Wave hi to AV",
        "illicit lilies",
        "a quick fix",
        "Mmm, wow",
        "jolly good",
        "tiny",
        "Rinch field sizing",
        "x y z",
    ];
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let mut tas = Vec::new();
    for (i, text) in TEXTS.iter().enumerate() {
        let ib = el(
            &mut doc,
            h,
            "div",
            &format!("display: inline-block; margin-left: {i}.3px"),
        );
        tas.push(textarea(&mut doc, ib, &format!("{text}\n{text}"), ""));
    }
    doc.resolve_layout(800.0, 600.0);
    for (ta, text) in tas.into_iter().zip(TEXTS) {
        assert_eq!(height(&doc, ta), 52.0, "{text:?}: two lines, not more");
        assert_eq!(doc.scroll_height(ta), doc.client_height(ta), "{text:?}");
    }
}

/// `field-sizing` is not inherited: a textarea under a content-sized parent
/// is `rows` tall (2 lines: 52). `inherit` takes the parent's.
#[test]
fn field_sizing_is_not_inherited() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let parent = el(&mut doc, h, "div", "field-sizing: content");
    let plain = el(
        &mut doc,
        parent,
        "textarea",
        &format!(
            "{TEXT}; box-sizing: content-box; padding: 5px 7px; border: 1px solid; \
                  width: 337px"
        ),
    );
    doc.set_attribute(plain, "value", "a");
    let inherits = el(
        &mut doc,
        parent,
        "textarea",
        &format!(
            "{TEXT}; box-sizing: content-box; padding: 5px 7px; border: 1px solid; \
                  width: 337px; field-sizing: inherit"
        ),
    );
    doc.set_attribute(inherits, "value", "a");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, plain), 52.0, "Chrome 158: fixed, rows tall");
    assert_eq!(
        height(&doc, inherits),
        32.0,
        "Chrome 158: inherit → content"
    );
}

/// It cascades as a property does: `!important` beats specificity, a later
/// rule beats an earlier one of the same weight, and an `@supports
/// (field-sizing: content)` block holds.
#[test]
fn field_sizing_cascades() {
    let mut doc = new_doc();
    doc.load_css(
        ".imp { field-sizing: fixed !important } #b { field-sizing: content } \
         .late { field-sizing: content } .late { field-sizing: fixed } \
         @supports (field-sizing: content) { .sup { field-sizing: content } }",
    );
    let h = holder(&mut doc);
    let base = format!(
        "{TEXT}; box-sizing: content-box; padding: 5px 7px; border: 1px solid; width: 337px"
    );
    let imp = el(&mut doc, h, "textarea", &base);
    doc.set_attribute(imp, "class", "imp");
    doc.set_attribute(imp, "id", "b");
    let late = el(&mut doc, h, "textarea", &base);
    doc.set_attribute(late, "class", "late");
    let sup = el(&mut doc, h, "textarea", &base);
    doc.set_attribute(sup, "class", "sup");
    for ta in [imp, late, sup] {
        doc.set_attribute(ta, "value", "a");
    }
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(height(&doc, imp), 52.0, "Chrome 158: !important fixed wins");
    assert_eq!(height(&doc, late), 52.0, "Chrome 158: the later fixed wins");
    assert_eq!(
        height(&doc, sup),
        32.0,
        "@supports (field-sizing: content) holds"
    );
}

/// What sizing by content costs (`shape_content_sized_field`): a layout with
/// nothing changed shapes nothing, and a value write shapes the text once
/// for its widths and once per width it is then measured at.
#[test]
fn a_value_write_shapes_a_bounded_number_of_layouts() {
    use rinch_dom::perf::Counter::ShapeContentSizedField;
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let ta = textarea(&mut doc, h, "one line", "width: 337px");
    doc.resolve_layout(800.0, 600.0);
    doc.resolve_layout(800.0, 600.0);
    doc.tree.perf.reset();
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.tree.perf.get(ShapeContentSizedField), 0, "settled");
    doc.set_attribute(ta, "value", PARAGRAPH);
    doc.resolve_layout(800.0, 600.0);
    // One for its min- and max-content widths, one for its lines at the
    // 337px it is laid out at.
    assert_eq!(
        doc.tree.perf.get(ShapeContentSizedField),
        2,
        "a value write"
    );
}

/// Cascade cases (review of #3203): `var()` resolves to `content`; `initial`
/// is `fixed` whatever the parent says; an undefined `var()` with no fallback
/// makes the declaration invalid at computed-value time, so the property is
/// unset — `fixed`, as it is not inherited.
#[test]
fn field_sizing_through_var_initial_and_an_undefined_var() {
    let mut doc = new_doc();
    let h = holder(&mut doc);
    let parent = el(&mut doc, h, "div", "field-sizing: content; --x: content");
    let base = format!(
        "{TEXT}; box-sizing: content-box; padding: 5px 7px; border: 1px solid; width: 337px"
    );
    let cases = [
        (
            "field-sizing: var(--x)",
            32.0,
            "var(--x) = content → content",
        ),
        ("field-sizing: initial", 52.0, "initial → fixed"),
        (
            "field-sizing: var(--undefined)",
            52.0,
            "undefined var() → unset → fixed",
        ),
    ];
    let tas: Vec<_> = cases
        .iter()
        .map(|(decl, _, _)| {
            let ta = el(&mut doc, parent, "textarea", &format!("{base}; {decl}"));
            doc.set_attribute(ta, "value", "a");
            ta
        })
        .collect();
    doc.resolve_layout(800.0, 600.0);
    for (ta, (_, want, why)) in tas.into_iter().zip(cases) {
        assert_eq!(height(&doc, ta), want, "{why}");
    }
}

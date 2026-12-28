//! A layout pass can run the root compute more than once: an absolute box
//! sized from a positioned ancestor that is not its parent has a size only
//! once the ancestor does, which asks for a second one. The later compute
//! measures only what the change reached, and every other text leaf keeps the
//! lines the first one built. Without them paint broke the text again, up to
//! 2% wider than its box.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

const TEXT: &str = "a paragraph of a good many short words that is laid out over \
    several lines of the narrow box it stands in and never past its end";

/// Lay out a 200px flex box of text with an absolute box of `abs_width`
/// below it: how many lines the text has kept for paint (none: `0`), and how
/// many computes the layout took.
fn lay_out(abs_width: &str) -> (usize, u64) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let page = doc.create_element("div");
    doc.set_attribute(page, "style", "position: relative; width: 200px");
    let para = doc.create_element("div");
    doc.set_attribute(para, "style", "display: flex");
    let text = doc.create_text(TEXT);
    doc.append_child(para, text);
    doc.append_child(page, para);
    // The containing block is `page`, two levels up.
    let between = doc.create_element("div");
    let abs = doc.create_element("div");
    let style = format!("position: absolute; height: 5px; width: {abs_width}");
    doc.set_attribute(abs, "style", &style);
    doc.append_child(between, abs);
    doc.append_child(page, between);
    doc.append_child(body, page);
    let before = doc.tree.taffy_computes;
    doc.resolve_layout(800.0, 600.0);
    let computes = doc.tree.taffy_computes - before;
    let lines = doc.tree.nodes[text.0]
        .cached_text_parley
        .as_ref()
        .map_or(0, |layout| layout.len());
    (lines, computes)
}

#[test]
fn a_second_compute_keeps_the_lines_of_the_text_it_did_not_measure() {
    let (lines, once) = lay_out("50px");
    assert!(lines > 1, "the control: the text wraps");
    assert_eq!(once, 1, "the control: a size of its own needs one compute");

    let (kept, computes) = lay_out("50%");
    assert!(computes > 1, "the box's size asks for another compute");
    assert_eq!(kept, lines, "the text keeps the lines its measure built");
}

/// The other side: a leaf the second compute does lay out again, at another
/// width, has the lines of that width and not the first compute's.
#[test]
fn a_leaf_resized_by_a_second_compute_has_its_new_lines() {
    let lines = |inner: &str| {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let page = doc.create_element("div");
        doc.set_attribute(page, "style", "position: relative; width: 400px");
        let between = doc.create_element("div");
        let abs = doc.create_element("div");
        let style = format!("position: absolute; display: flex; width: {inner}");
        doc.set_attribute(abs, "style", &style);
        let text = doc.create_text(TEXT);
        doc.append_child(abs, text);
        doc.append_child(between, abs);
        doc.append_child(page, between);
        doc.append_child(body, page);
        doc.resolve_layout(800.0, 600.0);
        doc.tree.nodes[text.0]
            .cached_text_parley
            .as_ref()
            .map_or(0, |layout| layout.len())
    };
    let own = lines("100px");
    assert!(own > 5, "the control: a narrow box of many lines");
    assert_eq!(lines("25%"), own);
}

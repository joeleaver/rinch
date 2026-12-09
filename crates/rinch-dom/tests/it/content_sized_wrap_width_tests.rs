//! The width a content-sized box's text is broken at for paint (#120, #691,
//! #3202).
//!
//! A shrink-to-fit box (`inline-block`, `width: max-content`) is as wide as
//! its text's max-content width, which is not a whole pixel; layout then
//! rounds the box. Paint breaks the box's lines again, and it must break them
//! at the width the measure used, or it re-wraps the text inside a box that
//! was sized for one line (the box unchanged, the glyphs on two).
//!
//! Until #3202 that was answered with a pixel of slack for every box whose
//! width was `auto` or a keyword, which also let a stretched block fit a word
//! its measure had wrapped, so the line ran past the box. Paint now breaks
//! each box at its **unrounded** content width: for a shrink-to-fit box that
//! is its text's own width. These tests are rinch against itself, so they pin
//! no font.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

const VW: f32 = 800.0;
const VH: f32 = 600.0;
const TEXT: &str = "the quick brown fox jumps over the lazy dog";

/// What paint made of the box: `(max_width, the box's rounded content width,
/// the widest line, the line count)`.
fn measure(width_decl: &str) -> (f32, f32, f32, usize) {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let cb = doc.create_element("div");
    doc.set_attribute(cb, "style", "width: 800px");
    doc.append_child(body, cb);
    let t = doc.create_element("span");
    doc.set_attribute(
        t,
        "style",
        &format!(
            "display: inline-block; line-height: 20px; font-size: 16px; \
             padding: 0; border: 0; width: {width_decl}"
        ),
    );
    doc.append_child(cb, t);
    let txt = doc.create_text(TEXT);
    doc.append_child(t, txt);
    doc.resolve_layout(VW, VH);

    // Which node owns the Parley layout depends on the anonymous-box
    // machinery (#592 made an inline-block a block container), so find it,
    // but only inside the box under test: the containing block is an IFC root
    // too, and its declared width would mask the one being measured.
    let mut stack = vec![t.0];
    let mut roots = Vec::new();
    while let Some(id) = stack.pop() {
        let n = &doc.tree.nodes[id];
        if let Some(tl) = n.text_layout.as_ref() {
            let lines = tl.layout.lines().count();
            roots.push((tl.max_width, n.layout.width, tl.layout.width(), lines));
        }
        stack.extend(n.children.iter().copied());
    }
    assert_eq!(
        roots.len(),
        1,
        "one IFC text root inside the inline-block: {roots:?}"
    );
    roots[0]
}

/// `auto` and `max-content` shrink-wrap to the same box and are broken at the
/// same width: the text's own, which fits it on one line. The broken pixel of
/// slack gave `auto` a width a pixel over its box; reading the specified value
/// (`is_auto()`, before #691) gave `max-content` the rounded box and two lines.
#[test]
fn a_content_sized_box_is_broken_at_its_texts_own_width() {
    for decl in ["auto", "max-content"] {
        let (max_width, box_width, widest, lines) = measure(decl);
        assert_eq!(
            lines, 1,
            "`width: {decl}`: the text re-wrapped in a box sized for one line"
        );
        assert!(
            (max_width - widest).abs() < 0.01,
            "`width: {decl}`: broken at {max_width}, not at the text's own width {widest}"
        );
        // Rounding moves the box by under a pixel either way; the slack put
        // the break a whole pixel past the rounded box.
        assert!(
            (max_width - box_width).abs() < 0.5 + 0.01,
            "`width: {decl}`: broken at {max_width} for a {box_width}px box"
        );
    }
    let (auto_mw, ..) = measure("auto");
    let (kw_mw, ..) = measure("max-content");
    assert!(
        (auto_mw - kw_mw).abs() < 0.01,
        "auto {auto_mw}, max-content {kw_mw}"
    );
}

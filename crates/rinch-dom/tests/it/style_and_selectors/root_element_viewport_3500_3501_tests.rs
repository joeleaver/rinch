//! What of `<html>`'s style belongs to the viewport, now that its
//! `computed_style` is its cascaded style (#3190, PR #3498).
//!
//! - #3501: `<html>`'s `overflow` goes to the viewport (CSS Overflow 3 §3.3),
//!   whose scroller in rinch is `<body>`. `<html>` itself is never a scroll
//!   container: it stored `overflow-y: auto`, so the wheel scrolled it and
//!   nothing on screen moved.
//! - #3500: `html { display: none }` hides the whole document. Set after the
//!   first layout, it laid nothing out again (`<html>`'s Taffy style never
//!   changes), so every box kept its place and was painted and hit.

#[cfg(feature = "software-renderer")]
use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::OverflowValue;
#[cfg(feature = "software-renderer")]
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const W: u32 = 200;
const H: u32 = 100;

/// A document with `css` and a 100x50 red box at the body's origin.
fn doc_with(css: &str) -> RinchDocument {
    doc_and_box(css).0
}

/// [`doc_with`], and the red box's id.
fn doc_and_box(css: &str) -> (RinchDocument, u64) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!(
        "body {{ margin: 0; }} #box {{ width: 100px; height: 50px; background: red; }} {css}"
    ));
    let body = doc.body();
    let boxed = doc.create_element("div");
    doc.set_attribute(boxed, "id", "box");
    doc.append_child(body, boxed);
    doc.resolve_layout(W as f32, H as f32);
    (doc, boxed.0)
}

fn overflow(doc: &RinchDocument, id: u64) -> (OverflowValue, OverflowValue) {
    let style = &doc.tree.get(id).unwrap().computed_style;
    (style.overflow_x, style.overflow_y)
}

fn set_html_class(doc: &mut RinchDocument, class: &str) {
    doc.set_attribute(NodeId(doc.tree.html_id), "class", class);
    doc.resolve_layout(W as f32, H as f32);
}

/// The red pixels a full paint of `doc` draws (the software painter).
#[cfg(feature = "software-renderer")]
fn red_pixels(doc: &mut RinchDocument) -> usize {
    let mut painter = TinySkiaPainter::new(W, H);
    let mut lcx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (W as f32, H as f32),
        &mut doc.font_cx,
        &mut lcx,
    );
    painter
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| **p == [255, 0, 0, 255])
        .count()
}

use OverflowValue::{Auto, Hidden, Visible};

/// The issue's case: `html { overflow-y: auto }` over a `visible` body. The
/// viewport takes `<html>`'s value, so the page scroller does, and `<html>`
/// uses `visible` (the element a value propagates from).
#[test]
fn htmls_overflow_goes_to_the_page_scroller() {
    let doc = doc_with("html { overflow-y: auto } body { overflow: visible }");
    assert_eq!(overflow(&doc, doc.tree.html_id), (Visible, Visible));
    assert_eq!(overflow(&doc, doc.tree.body_id), (Auto, Auto));
}

/// `html { overflow: hidden }` stops the page scrolling, as in Chrome: the UA
/// sheet's `overflow-y: auto` on `<body>` stands for the viewport's default,
/// and is not an author's.
#[test]
fn a_hidden_html_hides_the_page_scrollers_overflow() {
    let doc = doc_with("html { overflow: hidden }");
    assert_eq!(overflow(&doc, doc.tree.html_id), (Visible, Visible));
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Hidden));
}

/// The viewport reads `clip` as `hidden`, and `visible` as `auto`, per axis.
#[test]
fn the_viewport_reads_clip_as_hidden_and_visible_as_auto() {
    let doc = doc_with("html { overflow-x: clip }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Auto));
}

/// A body whose author makes it a scroll container with a bounded height
/// keeps its overflow: in Chrome it scrolls inside a `hidden` viewport, and
/// rinch's body is both boxes.
#[test]
fn an_authors_scrolling_body_with_a_height_keeps_its_overflow() {
    let doc = doc_with("html { overflow: hidden } body { overflow: auto; height: 100% }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Auto, Auto));
    let doc =
        doc_with("html { overflow: hidden } #x, body { overflow-y: scroll; max-height: 90px }");
    assert_eq!(
        overflow(&doc, doc.tree.body_id),
        (Auto, OverflowValue::Scroll)
    );
}

/// A body the author makes a scroll container with no height grows to its
/// content in Chrome, so only its horizontal overflow acts; its vertical one
/// is the viewport's, `<html>`'s. So a page locked with `html { overflow:
/// hidden }` does not scroll whatever the body says (Chrome: nothing
/// scrolls), and the UA sheet's `overflow-y` is not the author's.
#[test]
fn an_authors_scrolling_body_with_no_height_keeps_only_its_horizontal_overflow() {
    let doc = doc_with("html { overflow: hidden } body { overflow-x: hidden }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Hidden));
    let doc = doc_with("html { overflow: hidden } body { overflow-x: scroll }");
    assert_eq!(
        overflow(&doc, doc.tree.body_id),
        (OverflowValue::Scroll, Hidden)
    );
    let doc = doc_with("html { overflow: hidden } body { overflow-y: auto }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Auto, Hidden));
    // Per axis: an author's `visible` is not a scroll container, and the UA
    // sheet's `overflow-y` is not the author's.
    let doc = doc_with("html { overflow: hidden } body { overflow-x: visible }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Hidden));
    // A CSS-wide keyword is not a scroll container the author asked for.
    let doc = doc_with("html { overflow: hidden } body { overflow: revert }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Hidden));
    // The body's clip cuts nothing vertically, so the page scrolls (Chrome).
    let doc = doc_with("html { overflow: auto } body { overflow: hidden }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Auto));
}

/// With `<html>` visible, `<body>` keeps its own overflow, as before.
#[test]
fn a_visible_html_leaves_the_bodys_overflow_alone() {
    let doc = doc_with("body { overflow: visible }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Visible, Visible));
    let doc = doc_with("");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Auto, Auto));
}

/// A restyle of `<html>` alone reaches `<body>`, whose own style did not
/// change, and back.
#[test]
fn a_restyle_of_html_alone_moves_the_page_scrollers_overflow() {
    let mut doc = doc_with("html.lock { overflow: hidden }");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Auto, Auto));
    set_html_class(&mut doc, "lock");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Hidden, Hidden));
    set_html_class(&mut doc, "");
    assert_eq!(overflow(&doc, doc.tree.body_id), (Auto, Auto));
}

/// `html { display: none }` from the start paints nothing (positive control
/// for the restyle below).
#[test]
#[cfg(feature = "software-renderer")]
fn a_hidden_html_paints_nothing() {
    let mut doc = doc_with("");
    assert_eq!(red_pixels(&mut doc), 100 * 50, "positive control");
    let mut doc = doc_with("html { display: none }");
    assert_eq!(red_pixels(&mut doc), 0);
}

/// `<html>` hidden by a restyle after the first layout: every box is laid
/// out `0x0` and nothing is painted; shown again, the page comes back.
#[test]
#[cfg(feature = "software-renderer")]
fn html_hidden_by_a_restyle_hides_the_document_and_comes_back() {
    let (mut doc, boxed) = doc_and_box("html.gone { display: none }");
    assert_eq!(red_pixels(&mut doc), 100 * 50, "positive control");

    set_html_class(&mut doc, "gone");
    let layout = |doc: &RinchDocument, id| {
        let l = doc.tree.get(id).unwrap().layout;
        (l.width, l.height)
    };
    assert_eq!(layout(&doc, doc.tree.body_id), (0.0, 0.0));
    assert_eq!(layout(&doc, boxed), (0.0, 0.0));
    assert_eq!(red_pixels(&mut doc), 0);

    set_html_class(&mut doc, "");
    assert_eq!(layout(&doc, boxed), (100.0, 50.0));
    assert_eq!(red_pixels(&mut doc), 100 * 50);
}

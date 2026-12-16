//! The scroll properties Stylo 0.22's servo build dropped at parse
//! (`engine = "gecko"`): `scroll-snap-type`, `scroll-snap-align`,
//! `scroll-snap-stop`, `scroll-padding` and `scroll-margin` (css-scroll-snap-1)
//! and `scrollbar-gutter` (css-overflow-3), found in #3512. rinch's Stylo
//! fork parses them behind `layout.unimplemented`, which rinch turns on.
//!
//! What rinch does with each: a scroll into view reads `scroll-padding` and
//! `scroll-margin` (`rinch/src/app/tests/scroll_padding_tests.rs`); scroll
//! snapping reads all five (`tests/it/scroll_and_transforms/scroll_snap_tests.rs`,
//! #3630); and rinch's scrollbars are overlays, which take no room, so
//! `scrollbar-gutter` reserves none, as for overlay scrollbars in a browser
//! (css-overflow-3 §6.1). Each declaration below was dropped before the fork,
//! leaving the initial value.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{
    ComputedStyle, LengthPercentageAutoValue, ScrollMarginValue, ScrollPaddingValue,
};
use style_traits::ToCss;

/// A document with `css` and one `<div id=a>` in `<body>`.
fn doc_with(css: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.load_css(css);
    let body = doc.body();
    let a = doc.create_element("div");
    doc.set_attribute(a, "id", "a");
    doc.append_child(body, a);
    doc.resolve_layout(400.0, 300.0);
    (doc, a)
}

fn style(doc: &RinchDocument, id: u64) -> &ComputedStyle {
    &doc.tree.get(id).unwrap().computed_style
}

/// `#a`'s computed values of the snap properties and `scrollbar-gutter`,
/// serialized.
fn stylo_values(doc: &RinchDocument, a: NodeId) -> [String; 4] {
    let node = doc.tree.get(a.0).unwrap();
    let data = node.stylo_element_data.borrow().expect("styled");
    let cv = data.styles.primary();
    let b = cv.get_box();
    [
        b.scroll_snap_type.to_css_string(),
        b.scroll_snap_align.to_css_string(),
        b.scroll_snap_stop.to_css_string(),
        b.scrollbar_gutter.to_css_string(),
    ]
}

#[test]
fn the_snap_properties_and_scrollbar_gutter_are_computed() {
    let (doc, a) = doc_with(
        "#a { scroll-snap-type: y mandatory; scroll-snap-align: start end;
              scroll-snap-stop: always; scrollbar-gutter: stable both-edges }",
    );
    assert_eq!(
        stylo_values(&doc, a),
        ["y mandatory", "start end", "always", "stable both-edges"].map(String::from)
    );
    let (doc, a) = doc_with("");
    assert_eq!(
        stylo_values(&doc, a),
        ["none", "none", "normal", "auto"].map(String::from),
        "the initial values"
    );
}

#[test]
fn scroll_padding_and_scroll_margin_are_computed() {
    use LengthPercentageAutoValue::{Auto, Calc, Length, Percent};
    let (doc, a) = doc_with(
        "#a { scroll-padding: 1px 25% auto calc(50% + 4px); scroll-margin: 1px -2px 3em 4px;
              font-size: 10px }",
    );
    let s = style(&doc, a.0);
    assert_eq!(
        s.scroll_padding,
        ScrollPaddingValue {
            top: Length(1.0),
            right: Percent(0.25),
            bottom: Auto,
            left: Calc { px: 4.0, pct: 0.5 },
        }
    );
    // Percentages of the scrollport along each side's axis; `auto` is 0.
    assert_eq!(
        s.scroll_padding.resolve(200.0, 100.0),
        [1.0, 50.0, 0.0, 104.0]
    );
    assert_eq!(
        s.scroll_margin,
        ScrollMarginValue {
            top: 1.0,
            right: -2.0,
            bottom: 30.0,
            left: 4.0,
        }
    );
}

/// The logical longhands land on the physical sides the writing mode maps
/// them to: in `direction: rtl` the inline start is the right.
#[test]
fn the_logical_longhands_map_to_physical_sides() {
    let (doc, a) = doc_with(
        "#a { direction: rtl; scroll-padding-inline-start: 7px; scroll-padding-block-end: 9px;
              scroll-margin-inline: 1px 2px }",
    );
    let s = style(&doc, a.0);
    assert_eq!(
        s.scroll_padding.right,
        LengthPercentageAutoValue::Length(7.0)
    );
    assert_eq!(
        s.scroll_padding.bottom,
        LengthPercentageAutoValue::Length(9.0)
    );
    assert_eq!(s.scroll_padding.left, LengthPercentageAutoValue::Auto);
    assert_eq!((s.scroll_margin.right, s.scroll_margin.left), (1.0, 2.0));
}

/// `<body>`, the page scroller, stores `<html>`'s `scroll-padding` in place
/// of its own (css-scroll-snap-1 §5.1 applies the root's to the viewport),
/// and keeps its own when it is a scroll container of its own; a restyle of
/// `<html>` alone reaches it. `scroll-margin` is the box's own on both.
#[test]
fn the_page_scroller_takes_the_roots_scroll_padding() {
    let (mut doc, _) = doc_with(
        "html { scroll-padding-top: 11px } body { scroll-padding-top: 22px; scroll-margin-top: 3px }
         html.own { overflow: hidden } html.own body { overflow: auto; height: 100% }
         html.other { scroll-padding-top: 33px }",
    );
    let body = doc.tree.body_id;
    let top = |doc: &RinchDocument| style(doc, body).scroll_padding.top;
    assert_eq!(top(&doc), LengthPercentageAutoValue::Length(11.0));
    assert_eq!(style(&doc, body).scroll_margin.top, 3.0);
    let html = NodeId(doc.tree.html_id);
    doc.set_attribute(html, "class", "other");
    doc.resolve_layout(400.0, 300.0);
    assert_eq!(top(&doc), LengthPercentageAutoValue::Length(33.0));
    doc.set_attribute(html, "class", "own");
    doc.resolve_layout(400.0, 300.0);
    assert_eq!(top(&doc), LengthPercentageAutoValue::Length(22.0));
}

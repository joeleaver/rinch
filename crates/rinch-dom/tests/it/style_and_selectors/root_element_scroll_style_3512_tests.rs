//! What the viewport takes from `<html>` besides its overflow (#3512):
//! `scroll-behavior` (CSSOM View §12.1), `scrollbar-width` and
//! `scrollbar-color` (css-scrollbars-1 §2, §3). Each applies to the viewport
//! from the root element, never from `<body>`; rinch's viewport is the page
//! scroller, `<body>`, which takes `<html>`'s values unless it is a scroll
//! container of its own, as in Chrome.
//!
//! The real `scrollbar-width` and `scrollbar-color` were parsed since stylo
//! 0.21 and read by nothing (rinch read only its `--rinch-scrollbar-*` custom
//! properties), so `html { scrollbar-width: none }` left the page's bar up.
//!
//! `scroll-padding` reaches the page scroller the same way, since rinch's
//! Stylo fork parses it (`scroll_snap_properties_tests.rs`, with
//! `scroll-snap-type` and `scrollbar-gutter`, which rinch computes and does
//! not use). `overscroll-behavior` on the root acts only on overscroll
//! effects and navigation gestures, which rinch has none of, and is not
//! tested here.

#[cfg(feature = "software-renderer")]
use peniko::Brush;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{ComputedStyle, ScrollbarWidthValue};
#[cfg(feature = "software-renderer")]
use rinch_dom::paint::skia_painter::TinySkiaPainter;

const W: u32 = 200;
const H: u32 = 100;

/// A document with `css` and a 300px-tall child of the body, so the page
/// overflows a 200x100 viewport.
fn doc_with(css: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!(
        "body {{ margin: 0; }} #tall {{ height: 300px; }} {css}"
    ));
    let body = doc.body();
    let tall = doc.create_element("div");
    doc.set_attribute(tall, "id", "tall");
    doc.append_child(body, tall);
    doc.resolve_layout(W as f32, H as f32);
    doc
}

fn style(doc: &RinchDocument, id: u64) -> &ComputedStyle {
    &doc.tree.get(id).unwrap().computed_style
}

fn body(doc: &RinchDocument) -> &ComputedStyle {
    style(doc, doc.tree.body_id)
}

fn rgba(c: Option<peniko::Color>) -> Option<[u8; 4]> {
    c.map(|c| c.to_rgba8().to_u8_array())
}

fn set_html_class(doc: &mut RinchDocument, class: &str) {
    doc.set_attribute(NodeId(doc.tree.html_id), "class", class);
    doc.resolve_layout(W as f32, H as f32);
}

const RED: Option<[u8; 4]> = Some([255, 0, 0, 255]);
const BLUE: Option<[u8; 4]> = Some([0, 0, 255, 255]);
const LIME: Option<[u8; 4]> = Some([0, 255, 0, 255]);

/// The real properties are read on any element: `scrollbar-width` is not
/// inherited, `scrollbar-color` is, and a `currentcolor` in it is the
/// element's own `color`.
#[test]
fn the_real_scrollbar_properties_are_read() {
    let mut doc = RinchDocument::new();
    doc.load_css(
        "#a { scrollbar-width: thin; scrollbar-color: red blue; color: lime }
         #c { scrollbar-color: currentcolor blue; color: lime }",
    );
    let body_id = doc.body();
    let a = doc.create_element("div");
    doc.set_attribute(a, "id", "a");
    let b = doc.create_element("div");
    let c = doc.create_element("div");
    doc.set_attribute(c, "id", "c");
    doc.append_child(body_id, a);
    doc.append_child(a, b);
    doc.append_child(body_id, c);
    doc.resolve_layout(W as f32, H as f32);

    let a = style(&doc, a.0);
    assert_eq!(a.scrollbar_width, ScrollbarWidthValue::Thin);
    assert_eq!(rgba(a.scrollbar_color.thumb), RED);
    assert_eq!(rgba(a.scrollbar_color.track), BLUE);
    let b = style(&doc, b.0);
    assert_eq!(
        b.scrollbar_width,
        ScrollbarWidthValue::Auto,
        "not inherited"
    );
    assert_eq!(rgba(b.scrollbar_color.thumb), RED, "inherited");
    assert_eq!(rgba(style(&doc, c.0).scrollbar_color.thumb), LIME);
}

/// A real value that is not `auto` wins over the custom property; where the
/// real one is `auto`, the custom property still decides.
#[test]
fn a_real_value_wins_over_the_custom_property_and_auto_leaves_it() {
    let mut doc = RinchDocument::new();
    doc.load_css(
        ":root { --rinch-scrollbar-width: thin; --rinch-scrollbar-color: red }
         #a { scrollbar-width: none; scrollbar-color: lime blue }",
    );
    let body_id = doc.body();
    let a = doc.create_element("div");
    doc.set_attribute(a, "id", "a");
    let b = doc.create_element("div");
    doc.append_child(body_id, a);
    doc.append_child(body_id, b);
    doc.resolve_layout(W as f32, H as f32);

    let a = style(&doc, a.0);
    assert_eq!(a.scrollbar_width, ScrollbarWidthValue::None);
    assert_eq!(rgba(a.scrollbar_color.thumb), LIME);
    let b = style(&doc, b.0);
    assert_eq!(b.scrollbar_width, ScrollbarWidthValue::Thin);
    assert_eq!(rgba(b.scrollbar_color.thumb), RED);
    assert_eq!(b.scrollbar_color.track, None);
}

/// The issue's case: `<html>`'s scrollbar style is the viewport's, so the page
/// scroller takes it, overflow `visible` on `<html>` or not.
#[test]
fn htmls_scrollbar_style_goes_to_the_page_scroller() {
    for overflow in ["", "overflow: auto;"] {
        let doc = doc_with(&format!(
            "html {{ {overflow} scrollbar-width: none; scrollbar-color: red blue }}"
        ));
        assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::None);
        assert_eq!(rgba(body(&doc).scrollbar_color.thumb), RED);
        assert_eq!(rgba(body(&doc).scrollbar_color.track), BLUE);
    }
}

/// `<body>`'s own real values do not reach the viewport (Chrome draws the
/// page's bar with `<html>`'s), but its `--rinch-scrollbar-*` still do, as
/// before.
#[test]
fn bodys_own_real_values_do_not_reach_the_viewport() {
    let doc = doc_with("body { scrollbar-width: none; scrollbar-color: lime lime }");
    assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::Auto);
    assert_eq!(body(&doc).scrollbar_color.thumb, None);
    let doc = doc_with("html { scrollbar-color: red blue } body { scrollbar-color: lime lime }");
    assert_eq!(rgba(body(&doc).scrollbar_color.thumb), RED);
    let doc = doc_with("body { --rinch-scrollbar-width: thin }");
    assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::Thin);
    let doc = doc_with("html { --rinch-scrollbar-color: lime }");
    assert_eq!(rgba(body(&doc).scrollbar_color.thumb), LIME);
}

/// A body that is a scroll container of its own inside the viewport (an
/// author overflow and a bounded height, #3501) keeps its own values: its bar
/// and its programmatic scrolls are its own in Chrome.
#[test]
fn a_body_that_scrolls_itself_keeps_its_own_scroll_style() {
    let doc = doc_with(
        "html { overflow: hidden; scrollbar-width: none; scroll-behavior: smooth }
         body { overflow: auto; height: 100%; scrollbar-width: thin }",
    );
    assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::Thin);
    assert!(!doc.tree.scroll_behavior_smooth(doc.tree.body_id));
    let doc = doc_with(
        "html { overflow: hidden } body { overflow: auto; height: 100%; scroll-behavior: smooth }",
    );
    assert!(doc.tree.scroll_behavior_smooth(doc.tree.body_id));
}

/// `scroll-behavior` on `<html>` is the page scroller's, and `<body>`'s own
/// is not (positive control for the case above).
#[test]
fn htmls_scroll_behavior_is_the_page_scrollers() {
    let doc = doc_with("html { scroll-behavior: smooth }");
    assert!(doc.tree.scroll_behavior_smooth(doc.tree.body_id));
    let doc = doc_with("body { scroll-behavior: smooth }");
    assert!(!doc.tree.scroll_behavior_smooth(doc.tree.body_id));
}

/// A restyle of `<html>` alone reaches `<body>`, whose own style did not
/// change, and back.
#[test]
fn a_restyle_of_html_alone_moves_the_page_scrollers_scroll_style() {
    let mut doc = doc_with(
        "html.x { scrollbar-width: thin; scrollbar-color: red blue; scroll-behavior: smooth }",
    );
    assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::Auto);
    set_html_class(&mut doc, "x");
    assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::Thin);
    assert_eq!(rgba(body(&doc).scrollbar_color.thumb), RED);
    assert!(doc.tree.scroll_behavior_smooth(doc.tree.body_id));
    set_html_class(&mut doc, "");
    assert_eq!(body(&doc).scrollbar_width, ScrollbarWidthValue::Auto);
    assert_eq!(body(&doc).scrollbar_color.thumb, None);
    assert!(!doc.tree.scroll_behavior_smooth(doc.tree.body_id));
}

/// The pixels a full paint of `doc` draws in `color` (the software painter).
#[cfg(feature = "software-renderer")]
fn pixels_of(doc: &mut RinchDocument, color: [u8; 4]) -> usize {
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
        .filter(|p| **p == color)
        .count()
}

/// On screen: `<html>`'s `scrollbar-color` paints the page's bar, and its
/// `scrollbar-width: none` takes the bar away.
#[test]
#[cfg(feature = "software-renderer")]
fn htmls_scrollbar_style_paints_the_pages_bar() {
    let lime = [0, 255, 0, 255];
    let mut doc = doc_with("html { scrollbar-color: lime blue }");
    assert!(pixels_of(&mut doc, lime) > 0, "the thumb is lime");
    let mut doc = doc_with("html { scrollbar-color: lime blue; scrollbar-width: none }");
    assert_eq!(pixels_of(&mut doc, lime), 0, "no bar");
    assert_eq!(pixels_of(&mut doc, [0, 0, 255, 255]), 0, "no track");
}

/// The page's vertical track, as the painter draws it from `<body>`'s style
/// now: (x0, y0, x1, y1) in CSS px at scale 1.
#[cfg(feature = "software-renderer")]
fn page_track(doc: &RinchDocument) -> (f64, f64, f64, f64) {
    let bars = rinch_dom::paint::scrollbar::scrollbars(&doc.tree, doc.tree.body_id, 1.0);
    let track = bars.vertical.expect("the page overflows, so its bar is up");
    let x1 = bars.box_width - bars.margin;
    (
        x1 - bars.thickness,
        track.track_start,
        x1,
        track.track_start + track.track_len,
    )
}

/// A restyle of `<html>` alone repaints the page's bar (#3529): the frame's
/// damage covers the whole track, when its colour changes, when
/// `scrollbar-width: none` takes it away (where it was) and when it comes
/// back. `<body>`'s own style does not change, and `<html>` paints nothing of
/// its own, so nothing but this test holds the damage to the bar.
#[test]
#[cfg(feature = "software-renderer")]
fn a_restyle_of_html_alone_damages_the_pages_bar() {
    let mut doc =
        doc_with("html.x { scrollbar-color: red blue } html.none { scrollbar-width: none }");
    pixels_of(&mut doc, [0, 0, 0, 0]);
    // What the painted frame drew, recorded as a frame records it.
    doc.tree.consume_paint_dirty();
    let mut painted_track = page_track(&doc);
    for class in ["x", "none", ""] {
        set_html_class(&mut doc, class);
        let shown = body(&doc).scrollbar_width != ScrollbarWidthValue::None;
        // Where the bar is drawn now, or was drawn when it went away.
        let (x0, y0, x1, y1) = if shown {
            page_track(&doc)
        } else {
            painted_track
        };
        let region = rinch_dom::paint::compute_dirty_region(&doc.tree, 1.0, W as f64, H as f64)
            .unwrap_or_else(|| panic!("class {class:?}: no damage"));
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let p =
                peniko::kurbo::Point::new(x.clamp(x0 + 0.5, x1 - 0.5), y.clamp(y0 + 0.5, y1 - 0.5));
            assert!(
                region.contains(p),
                "class {class:?}: the damage {region:?} misses the bar at {p:?}"
            );
        }
        // The frame draws the blue track only while `html.x` holds.
        let blue = pixels_of(&mut doc, [0, 0, 255, 255]);
        assert_eq!(
            blue > 0,
            class == "x",
            "class {class:?}: {blue} blue pixels"
        );
        doc.tree.consume_paint_dirty();
        if shown {
            painted_track = page_track(&doc);
        }
    }
}

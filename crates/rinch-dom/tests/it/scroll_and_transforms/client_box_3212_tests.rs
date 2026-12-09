//! #3212: `client_*` and `scroll_*` answer what a browser's `clientHeight`,
//! `clientWidth`, `clientTop`, `clientLeft`, `scrollHeight` and `scrollWidth`
//! answer: the **padding box** (less a scrollbar that takes room, which a
//! desktop overlay bar never does) and the scrollable overflow measured from
//! the padding box's edge. Until #3212 the desktop answered the content box.
//!
//! Every side of the fixture's padding and border differs, so a getter that
//! leaves one out, counts one twice or takes the wrong side fails.
//! `rinch-web`'s `client_box_3212` holds the same fixture against Chrome and
//! Firefox.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::scrollbar::scrollbars;

const CSS: &str = "body { margin: 0; }";

/// The scroller: a 300x200 border box with padding 7 / 11 / 13 / 17 and
/// borders 2 / 3 / 5 / 4 (top / right / bottom / left), `overflow`
/// as given, holding one `child`-styled block.
fn scroller(overflow: &str, child: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.load_css(CSS);
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        &format!(
            "box-sizing: border-box; width: 300px; height: 200px; \
             padding: 7px 11px 13px 17px; border-style: solid; \
             border-color: black; border-width: 2px 3px 5px 4px; \
             overflow: {overflow}"
        ),
    );
    doc.append_child(body, s);
    let c = doc.create_element("div");
    doc.set_attribute(c, "style", child);
    doc.append_child(s, c);
    doc.resolve_layout(800.0, 600.0);
    (doc, s)
}

/// The padding box (300 - 3 - 4 by 200 - 2 - 5), the border's top and left
/// widths, and the overflow from the padding box's edge: 7 + 500 + 13 down,
/// 17 + 600 + 11 across. Both bars are up, and as overlays they take
/// nothing from the client box.
#[test]
fn an_overflowing_scroller_answers_the_padding_box() {
    let (doc, s) = scroller("auto", "width: 600px; height: 500px");
    let bars = scrollbars(&doc.tree, s.0, 1.0);
    assert!(bars.vertical.is_some() && bars.horizontal.is_some());
    assert_eq!(doc.client_width(s), 293.0);
    assert_eq!(doc.client_height(s), 193.0);
    assert_eq!(doc.client_top(s), 2.0);
    assert_eq!(doc.client_left(s), 4.0);
    assert_eq!(doc.scroll_width(s), 628.0);
    assert_eq!(doc.scroll_height(s), 520.0);
}

/// `scroll_* - client_*` is the range the bars (and the wheel, which
/// clamps to the same extent) travel: 520 - 193 down, 628 - 293 across.
#[test]
fn the_difference_is_the_scroll_range() {
    let (doc, s) = scroller("auto", "width: 600px; height: 500px");
    let bars = scrollbars(&doc.tree, s.0, 1.0);
    assert_eq!(bars.vertical.unwrap().max_scroll, 327.0);
    assert_eq!(bars.horizontal.unwrap().max_scroll, 335.0);
    assert_eq!(doc.scroll_height(s) - doc.client_height(s), 327.0);
    assert_eq!(doc.scroll_width(s) - doc.client_width(s), 335.0);
}

/// A scroller holding less than its box answers its client size, as a
/// browser does (`scrollHeight` is never below `clientHeight`).
#[test]
fn a_scroller_holding_less_answers_its_client_size() {
    let (doc, s) = scroller("auto", "width: 10px; height: 10px");
    let bars = scrollbars(&doc.tree, s.0, 1.0);
    assert!(bars.vertical.is_none() && bars.horizontal.is_none());
    assert_eq!(doc.scroll_width(s), 293.0);
    assert_eq!(doc.scroll_height(s), 193.0);
}

/// A box that does not scroll answers the same boxes: the padding box, and
/// its overflow from the padding box's edge.
#[test]
fn a_box_that_does_not_scroll_answers_the_padding_box() {
    let (doc, s) = scroller("visible", "width: 600px; height: 500px");
    assert_eq!(doc.client_width(s), 293.0);
    assert_eq!(doc.client_height(s), 193.0);
    assert_eq!(doc.client_top(s), 2.0);
    assert_eq!(doc.client_left(s), 4.0);
    assert_eq!(doc.scroll_width(s), 628.0);
    assert_eq!(doc.scroll_height(s), 520.0);
}

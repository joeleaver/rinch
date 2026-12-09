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
    scroller_styled(&format!("overflow: {overflow}"), child)
}

/// [`scroller`] with `extra` declarations in place of its `overflow`.
fn scroller_styled(extra: &str, child: &str) -> (RinchDocument, NodeId) {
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
             {extra}"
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

/// A box that does not scroll answers the padding box, and its overflow
/// from the padding box's edge gains only the **start** padding: the end
/// padding belongs to a scroll container's overflow alone (css-overflow-3;
/// Chrome 156 answers 617x507 here, and 628x520 for `overflow: hidden`).
#[test]
fn a_box_that_does_not_scroll_answers_the_padding_box() {
    let (doc, s) = scroller("visible", "width: 600px; height: 500px");
    assert_eq!(doc.client_width(s), 293.0);
    assert_eq!(doc.client_height(s), 193.0);
    assert_eq!(doc.client_top(s), 2.0);
    assert_eq!(doc.client_left(s), 4.0);
    assert_eq!(doc.scroll_width(s), 617.0);
    assert_eq!(doc.scroll_height(s), 507.0);
}

/// `overflow: hidden` is a scroll container: its overflow keeps the end
/// padding, as `auto`'s does.
#[test]
fn a_hidden_box_keeps_the_end_padding() {
    let (doc, s) = scroller("hidden", "width: 600px; height: 500px");
    assert_eq!(doc.scroll_width(s), 628.0);
    assert_eq!(doc.scroll_height(s), 520.0);
}

/// In `direction: rtl` the inline-start padding is the right one: 11 + 600
/// (Chrome 156: 611x507).
#[test]
fn a_right_to_left_box_that_does_not_scroll_gains_its_right_padding() {
    let (doc, s) = scroller_styled(
        "overflow: visible; direction: rtl",
        "width: 600px; height: 500px",
    );
    assert_eq!(doc.client_width(s), 293.0);
    assert_eq!(doc.scroll_width(s), 611.0);
    assert_eq!(doc.scroll_height(s), 507.0);
}

/// Every getter of a node with no CSS box answers 0, as CSSOM View says and
/// Chrome 156 does: the fixture's padding and border must not leak through.
fn assert_no_box(doc: &RinchDocument, n: NodeId, what: &str) {
    let all = [
        doc.client_width(n),
        doc.client_height(n),
        doc.client_top(n),
        doc.client_left(n),
        doc.scroll_width(n),
        doc.scroll_height(n),
    ];
    assert_eq!(all, [0.0; 6], "{what}");
}

#[test]
fn a_node_with_no_box_answers_zero() {
    let child = "width: 600px; height: 500px";
    let (doc, s) = scroller_styled("overflow: auto; display: none", child);
    assert_no_box(&doc, s, "display: none");
    let (doc, s) = scroller_styled("overflow: auto; display: contents", child);
    assert_no_box(&doc, s, "display: contents");
    let (doc, s) = scroller_styled("display: inline", "");
    assert_no_box(&doc, s, "an inline box");

    // Inside a hidden subtree, whose styles are still resolved.
    let (mut doc, s) = scroller("auto", child);
    let body = doc.body();
    doc.set_attribute(body, "style", "display: none");
    doc.resolve_layout(800.0, 600.0);
    assert_no_box(&doc, s, "under display: none");
    // The control: the same box shown answers its padding box.
    doc.set_attribute(body, "style", "");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.client_height(s), 193.0);

    // Detached.
    doc.remove_child(body, s);
    doc.resolve_layout(800.0, 600.0);
    assert_no_box(&doc, s, "detached");
}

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

/// The scroller: a `position: relative` 300x200 border box with padding
/// 7 / 11 / 13 / 17 and borders 2 / 3 / 5 / 4 (top / right / bottom /
/// left), `overflow` as given, holding one `child`-styled block. Relative,
/// so it is the containing block of an absolute child.
fn scroller(overflow: &str, child: &str) -> (RinchDocument, NodeId) {
    scroller_styled(&format!("overflow: {overflow}"), child)
}

/// [`scroller`] with `extra` declarations in place of its `overflow`.
fn scroller_styled(extra: &str, child: &str) -> (RinchDocument, NodeId) {
    scroller_nested(extra, child, None)
}

/// [`scroller_styled`] whose child holds one `grandchild`-styled block.
fn scroller_nested(extra: &str, child: &str, grandchild: Option<&str>) -> (RinchDocument, NodeId) {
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
             position: relative; {extra}"
        ),
    );
    doc.append_child(body, s);
    let c = doc.create_element("div");
    doc.set_attribute(c, "style", child);
    doc.append_child(s, c);
    if let Some(grandchild) = grandchild {
        let g = doc.create_element("div");
        doc.set_attribute(g, "style", grandchild);
        doc.append_child(c, g);
    }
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

const BIG: &str = "width: 600px; height: 500px";

/// `(scroll_width, scroll_height)` of the fixture with `extra`, `child` and
/// an optional `grandchild`.
fn scroll_size(extra: &str, child: &str, grandchild: Option<&str>) -> (f64, f64) {
    let (doc, s) = scroller_nested(extra, child, grandchild);
    (doc.scroll_width(s), doc.scroll_height(s))
}

/// A box measured where it is drawn — an absolute one, an in-flow one at
/// its `relative` offset or transformed — counts its border box from the
/// padding box's edge and nothing else: it is never extended by the
/// padding, the start padding of a box that does not scroll included
/// (css-overflow-3 §2.2 extends only the in-flow content by the end
/// padding). Chrome 156's answers.
#[test]
fn an_absolute_child_counts_its_border_box_alone() {
    let abs = "position: absolute; top: 0; left: 0; width: 600px; height: 500px";
    let got = ["visible", "hidden", "auto"]
        .map(|overflow| scroll_size(&format!("overflow: {overflow}"), abs, None));
    assert_eq!(got, [(600.0, 500.0); 3], "visible, hidden, auto");
}

/// In rtl an absolute child against the right edge reaches 600 leftward
/// from the padding box's right edge (Chrome 156: 600x500).
#[test]
fn a_right_to_left_absolute_child_counts_its_border_box_alone() {
    let abs = "position: absolute; top: 0; right: 0; width: 600px; height: 500px";
    assert_eq!(
        scroll_size("overflow: visible; direction: rtl", abs, None),
        (600.0, 500.0)
    );
}

/// A transformed child counts where it is drawn (17 + 50 + 600 across),
/// and, in flow, its untransformed box too: in a scroll container that one
/// keeps the end padding (7 + 500 + 13 down). Chrome 156: 667x507 and
/// 667x520.
#[test]
fn a_transformed_child_counts_where_it_is_drawn() {
    let moved = "width: 600px; height: 500px; transform: translateX(50px)";
    let got = ["visible", "auto"]
        .map(|overflow| scroll_size(&format!("overflow: {overflow}"), moved, None));
    assert_eq!(got, [(667.0, 507.0), (667.0, 520.0)], "visible, auto");
}

/// A `relative` child counts at its offset (17 + 30 + 600, 7 + 20 + 500),
/// and at its static position, which reaches less here. Chrome 156:
/// 647x527 both ways.
#[test]
fn a_relative_child_counts_at_its_offset() {
    let moved = "width: 600px; height: 500px; position: relative; left: 30px; top: 20px";
    let got = ["visible", "auto"]
        .map(|overflow| scroll_size(&format!("overflow: {overflow}"), moved, None));
    assert_eq!(got, [(647.0, 527.0); 2], "visible, auto");
}

/// A grandchild overflowing its 265x10 parent counts its border box from
/// the padding box's edge, with no end padding, whether the box scrolls or
/// not: the end padding extends only the box's own in-flow children (here
/// 17 + 265 + 11, inside the client box). Chrome 156: 617x507 for all three.
#[test]
fn a_grandchilds_overflow_gains_no_end_padding() {
    let got = ["visible", "hidden", "auto"].map(|overflow| {
        scroll_size(
            &format!("overflow: {overflow}"),
            "width: 265px; height: 10px",
            Some(BIG),
        )
    });
    assert_eq!(got, [(617.0, 507.0); 3], "visible, hidden, auto");
}

/// In rtl, `overflow: hidden`: the grandchild reaches leftward from the
/// padding box's right edge, 11 + 600, with no end (left) padding; an in-flow
/// child keeps both paddings. Chrome 156: 611x507 and 628x520.
#[test]
fn a_right_to_left_hidden_box_measures_a_grandchild_without_end_padding() {
    let rtl = "overflow: hidden; direction: rtl";
    assert_eq!(
        scroll_size(rtl, "width: 265px; height: 10px", Some(BIG)),
        (611.0, 507.0)
    );
    assert_eq!(scroll_size(rtl, BIG, None), (628.0, 520.0));
}

/// `overflow: clip` clips without being a scroll container: start padding
/// only (Chrome 156: 617x507).
#[test]
fn a_clip_box_gains_only_the_start_padding() {
    assert_eq!(scroll_size("overflow: clip", BIG, None), (617.0, 507.0));
}

/// An `inline-block` box that does not scroll measures as a block does
/// (Chrome 156: 617x507).
#[test]
fn an_inline_block_box_gains_only_the_start_padding() {
    assert_eq!(
        scroll_size("overflow: visible; display: inline-block", BIG, None),
        (617.0, 507.0)
    );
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

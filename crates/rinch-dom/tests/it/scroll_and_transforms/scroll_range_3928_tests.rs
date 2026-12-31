//! A scroll offset is never read or painted outside its range (#3928), on
//! either axis and at either end (#1368), and a write made with a layout owed
//! means the range that layout finds.
//!
//! The painted half needs no font: rows are boxes of a declared height, blue
//! but for the last, which is red. At the end of the range the last row fills
//! the scroller's bottom edge; past it, the white behind shows.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId, ScrollBehavior};
use rinch_dom::RinchDocument;
use rinch_dom::paint::skia_painter::TinySkiaPainter;
use rinch_dom::perf::Counter;

const VP: (f32, f32) = (400.0, 300.0);
const RED: [u8; 3] = [200, 0, 0];
const BLUE: [u8; 3] = [0, 0, 200];
/// The scroller is `W`x`H` at the window's corner.
const W: f64 = 200.0;
const H: f64 = 100.0;
const ROW: f64 = 20.0;

struct Case {
    doc: RinchDocument,
    scroller: NodeId,
    /// The rows' `display: contents` parent.
    rows: NodeId,
}

fn el(doc: &mut RinchDocument, parent: NodeId, tag: &str, style: &str) -> NodeId {
    let node = doc.create_element(tag);
    doc.set_attribute(node, "style", style);
    doc.append_child(parent, node);
    node
}

fn row_style(color: [u8; 3]) -> String {
    let [r, g, b] = color;
    format!(
        "display: flex; flex-shrink: 0; height: {ROW}px; white-space: pre; \
         color: rgb({r}, {g}, {b}); background: rgb({r}, {g}, {b})"
    )
}

impl Case {
    /// A column scroller of `rows` rows, not laid out yet.
    fn unlaid(style: &str, rows: usize) -> Self {
        let mut doc = RinchDocument::new();
        doc.load_css("* { box-sizing: border-box; } body { margin: 0; background: white; }");
        let body = doc.body();
        let scroller = el(
            &mut doc,
            body,
            "div",
            &format!("width: {W}px; height: {H}px; overflow: auto; {style}"),
        );
        let wrapper = el(&mut doc, scroller, "div", "display: contents");
        let mut case = Case {
            doc,
            scroller,
            rows: wrapper,
        };
        for i in 0..rows {
            case.push_row(if i + 1 == rows { RED } else { BLUE });
        }
        case
    }

    /// The same, laid out, with nothing owed.
    fn new(style: &str, rows: usize) -> Self {
        let mut case = Self::unlaid(style, rows);
        case.layout();
        case.events();
        case
    }

    /// A row as a keyed `for` makes one: its text in a `contents` wrapper.
    fn push_row(&mut self, color: [u8; 3]) -> NodeId {
        let row = el(&mut self.doc, self.rows, "div", &row_style(color));
        let holder = el(&mut self.doc, row, "span", "display: contents");
        let text = self.doc.create_text("0 1");
        self.doc.append_child(holder, text);
        text
    }

    fn layout(&mut self) {
        self.doc.resolve_layout(VP.0, VP.1);
    }

    fn top(&self) -> f64 {
        self.doc.scroll_top(self.scroller)
    }

    fn left(&self) -> f64 {
        self.doc.scroll_left(self.scroller)
    }

    /// `el.scrollTop = el.scrollHeight`.
    fn follow(&mut self) {
        let height = self.doc.scroll_height(self.scroller);
        self.doc.set_scroll_top(self.scroller, height);
    }

    /// How many `onscroll`s are owed since the last call.
    fn events(&mut self) -> usize {
        self.doc.drain_scroll_clamps().len()
    }

    fn pixel(&mut self, x: usize, y: usize) -> [u8; 3] {
        let mut painter = TinySkiaPainter::new(VP.0 as u32, VP.1 as u32);
        let mut cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        rinch_dom::paint::paint_document(
            &self.doc.tree,
            &mut painter,
            1.0,
            VP,
            &mut self.doc.font_cx,
            &mut cx,
        );
        let at = (y * VP.0 as usize + x) * 4;
        let px = &painter.pixels()[at..at + 3];
        [px[0], px[1], px[2]]
    }

    /// The scroller shows its end: the last row on its bottom edge, and the
    /// rows before it above.
    fn assert_shows_end(&mut self) {
        assert_eq!(self.pixel(150, H as usize - 3), RED, "at {}", self.top());
        assert_eq!(self.pixel(150, 3), BLUE, "at {}", self.top());
    }
}

#[test]
fn a_write_of_scroll_height_stops_at_the_end() {
    let mut c = Case::new("", 20);
    c.follow();
    assert_eq!(c.top(), 20.0 * ROW - H);
    c.assert_shows_end();
    assert_eq!(c.events(), 1);
    // There already: no event, now or from the layout after.
    c.follow();
    c.layout();
    assert_eq!(c.top(), 20.0 * ROW - H);
    c.assert_shows_end();
    assert_eq!(c.events(), 0);
}

#[test]
fn a_write_before_the_start_stops_at_it() {
    let mut c = Case::new("", 20);
    c.doc.set_scroll_top(c.scroller, 60.0);
    c.events();
    for value in [-40.0, f64::NAN, f64::NEG_INFINITY] {
        c.doc.set_scroll_top(c.scroller, 60.0);
        c.doc.set_scroll_top(c.scroller, value);
        assert_eq!(c.top(), 0.0, "{value}");
    }
    c.events();
    c.doc.set_scroll_top(c.scroller, -40.0);
    c.doc.set_scroll_left(c.scroller, -40.0);
    assert_eq!((c.left(), c.top()), (0.0, 0.0));
    assert_eq!(c.events(), 0);
    // With a layout owed, by that layout.
    c.push_row(BLUE);
    c.doc.set_scroll_left(c.scroller, -40.0);
    c.doc.set_scroll_top(c.scroller, -40.0);
    c.layout();
    assert_eq!((c.left(), c.top()), (0.0, 0.0));
    assert_eq!(c.events(), 0);
}

/// `contents` rows whose text changes each frame, at the same size (#3313's
/// cut-off: no layout pass runs), under a write of `scroll_height()`.
#[test]
fn following_text_that_changes_every_frame_keeps_the_end_in_view() {
    let mut c = Case::new("display: flex; flex-direction: column", 19);
    let last = c.push_row(RED);
    c.layout();
    // A text's first write lays out, and arms the cut-off for the rest.
    c.doc.set_text_content(last, "0 1");
    c.doc.set_text_content(last, "1 0");
    c.layout();
    c.events();
    for tick in 0..30 {
        let skipped = c.doc.tree.perf.get(Counter::LayoutSkippedPaintOnly)
            + c.doc.tree.perf.get(Counter::LayoutSkippedTextOnly);
        c.doc
            .set_text_content(last, if tick % 2 == 0 { "0 1" } else { "1 0" });
        c.follow();
        c.layout();
        let now = c.doc.tree.perf.get(Counter::LayoutSkippedPaintOnly)
            + c.doc.tree.perf.get(Counter::LayoutSkippedTextOnly);
        assert_eq!(now, skipped + 1, "tick {tick}: the text was cut off");
        assert_eq!(c.top(), 20.0 * ROW - H, "tick {tick}");
        assert_eq!(c.pixel(150, H as usize - 3), RED, "tick {tick}");
        // The first moved the box; the rest left it where it was.
        assert_eq!(c.events(), usize::from(tick == 0), "tick {tick}");
    }
}

/// The trap: the height a batch reads after adding rows is the old one, and
/// the end it asked for is the new one, however far on.
#[test]
fn a_batch_that_adds_rows_and_follows_ends_at_the_new_end() {
    let mut c = Case::new("", 10);
    let mut rows = 10;
    for added in [1, 1, 30] {
        for _ in 0..added {
            c.push_row(RED);
        }
        c.follow();
        // Until the layout, what was written: the height before it.
        assert_eq!(c.top(), f64::from(rows) * ROW);
        c.layout();
        rows += added;
        assert_eq!(c.top(), f64::from(rows) * ROW - H, "{rows} rows");
        assert_eq!(c.pixel(150, H as usize - 3), RED, "{rows} rows");
        assert_eq!(c.events(), 1, "{rows} rows");
    }
}

#[test]
fn the_end_less_the_client_height_is_the_end_too() {
    let mut c = Case::new("", 10);
    for _ in 0..30 {
        c.push_row(RED);
    }
    let end = c.doc.scroll_height(c.scroller) - c.doc.client_height(c.scroller);
    c.doc.set_scroll_top(c.scroller, end);
    c.layout();
    assert_eq!(c.top(), 40.0 * ROW - H);
}

/// Any other offset is itself, and the end of a box that had no range yet is
/// its start.
#[test]
fn an_offset_that_is_not_the_end_is_kept_by_the_layout_owed() {
    let mut c = Case::new("", 10);
    c.push_row(RED);
    let _ = c.doc.scroll_height(c.scroller);
    c.doc.set_scroll_top(c.scroller, 57.0);
    c.layout();
    assert_eq!(c.top(), 57.0);
    assert_eq!(c.events(), 1);

    let mut c = Case::new("", 5);
    for _ in 0..10 {
        c.push_row(RED);
    }
    let end = c.doc.scroll_height(c.scroller) - c.doc.client_height(c.scroller);
    c.doc.set_scroll_top(c.scroller, end);
    c.layout();
    assert_eq!(c.top(), 0.0);
}

#[test]
fn a_batch_that_removes_rows_and_writes_ends_at_the_new_end() {
    let mut c = Case::new("", 20);
    c.follow();
    c.events();
    let first = NodeId(c.doc.tree.get(c.rows.0).unwrap().children[0]);
    c.doc.remove_child(c.rows, first);
    c.doc.set_scroll_top(c.scroller, 5000.0);
    assert_eq!(c.top(), 5000.0);
    c.layout();
    assert_eq!(c.top(), 19.0 * ROW - H);
    c.assert_shows_end();
    assert_eq!(c.events(), 1);
}

/// A write to the end, then a gesture (which moves the offset itself), before
/// the layout: the gesture's offset stands.
#[test]
fn a_gesture_after_a_write_to_the_end_stands() {
    let mut c = Case::new("", 20);
    c.push_row(RED);
    c.follow();
    c.doc.tree.nodes[c.scroller.0].scroll_offset.1 = 40.0;
    c.doc.tree.mark_scrolled(c.scroller.0);
    c.layout();
    assert_eq!(c.top(), 40.0);
}

/// Items that gain their marker's line are laid out a second time in one
/// `resolve_layout`, further down than the first.
#[test]
fn a_list_laid_out_twice_ends_at_its_final_end() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let list = el(
        &mut doc,
        body,
        "ul",
        "width: 200px; height: 100px; overflow: auto; margin: 0; line-height: 20px",
    );
    for _ in 0..20 {
        el(&mut doc, list, "li", "height: 20px");
    }
    doc.resolve_layout(VP.0, VP.1);
    for _ in 0..5 {
        el(&mut doc, list, "li", "");
    }
    let height = doc.scroll_height(list);
    doc.set_scroll_top(list, height);
    doc.resolve_layout(VP.0, VP.1);
    assert_eq!(doc.scroll_height(list), 500.0, "each marker has a line");
    assert_eq!(doc.scroll_top(list), 400.0);
}

#[test]
fn a_later_write_replaces_an_earlier_one() {
    let mut c = Case::new("", 20);
    c.push_row(RED);
    c.follow();
    c.doc.set_scroll_top(c.scroller, 40.0);
    c.layout();
    assert_eq!(c.top(), 40.0);
    c.push_row(RED);
    c.follow();
    c.doc.set_scroll_top(c.scroller, 40.0);
    c.layout();
    assert_eq!(c.events(), 1, "the first batch's; the second went nowhere");
}

fn wide(style: &str) -> Case {
    let mut c = Case::unlaid(style, 0);
    for i in 0..10 {
        let [r, g, b] = if i == 9 { RED } else { BLUE };
        let rows = c.rows;
        el(
            &mut c.doc,
            rows,
            "div",
            &format!("flex: none; width: 60px; height: 40px; background: rgb({r}, {g}, {b})"),
        );
    }
    c.layout();
    c.events();
    c
}

#[test]
fn a_horizontal_write_stops_at_the_end() {
    let mut c = wide("display: flex");
    let width = c.doc.scroll_width(c.scroller);
    c.doc.set_scroll_left(c.scroller, width);
    assert_eq!(c.left(), 600.0 - W);
    assert_eq!(c.pixel(W as usize - 3, 10), RED);
    assert_eq!(c.pixel(3, 10), BLUE);
    assert_eq!(c.events(), 1);
    c.doc.set_scroll_left(c.scroller, width);
    c.layout();
    assert_eq!((c.left(), c.events()), (600.0 - W, 0));
}

#[test]
fn an_rtl_write_stops_at_both_ends() {
    let mut c = wide("display: flex; direction: rtl");
    let width = c.doc.scroll_width(c.scroller);
    c.doc.set_scroll_left(c.scroller, -width);
    assert_eq!(c.left(), W - 600.0);
    assert_eq!(c.pixel(3, 10), RED);
    c.doc.set_scroll_left(c.scroller, 50.0);
    assert_eq!(c.left(), 0.0);
    // To the new far end, in the batch that moves it.
    let rows = c.rows;
    el(
        &mut c.doc,
        rows,
        "div",
        "flex: none; width: 500px; height: 40px",
    );
    let width = c.doc.scroll_width(c.scroller);
    c.doc.set_scroll_left(c.scroller, -width);
    c.layout();
    assert_eq!(c.left(), W - 1100.0);
}

/// #1368: a layout that takes the range away takes the x offset with it.
#[test]
fn a_layout_clamps_the_horizontal_offset() {
    for (style, sign) in [
        ("display: flex", 1.0),
        ("display: flex; direction: rtl", -1.0),
    ] {
        let mut c = wide(style);
        c.doc.set_scroll_left(c.scroller, sign * 390.0);
        c.events();
        for _ in 0..5 {
            let first = NodeId(c.doc.tree.get(c.rows.0).unwrap().children[0]);
            c.doc.remove_child(c.rows, first);
        }
        c.layout();
        assert_eq!(c.left(), sign * (300.0 - W), "{style}");
        assert_eq!(c.events(), 1, "{style}");
        c.layout();
        assert_eq!(c.events(), 0, "{style}");
    }
}

/// `overflow: hidden` scrolls by writes, over the same range.
#[test]
fn a_hidden_scroller_has_a_range_too() {
    let mut c = Case::new("overflow: hidden", 20);
    c.follow();
    assert_eq!(c.top(), 20.0 * ROW - H);
    c.assert_shows_end();
    let first = NodeId(c.doc.tree.get(c.rows.0).unwrap().children[0]);
    c.doc.remove_child(c.rows, first);
    c.layout();
    assert_eq!(c.top(), 19.0 * ROW - H);
}

#[test]
fn a_write_before_the_first_layout_takes_effect() {
    for (value, lands) in [
        (50.0, 50.0),
        (9000.0, 20.0 * ROW - H),
        (f64::INFINITY, 20.0 * ROW - H),
    ] {
        let mut c = Case::unlaid("", 20);
        c.doc.set_scroll_top(c.scroller, value);
        c.layout();
        assert_eq!(c.top(), lands, "{value}");
        assert_eq!(c.events(), 1, "{value}");
    }
}

/// Written while it is being shown: the reset a shown box gets is not for it.
#[test]
fn a_write_in_the_batch_that_shows_the_box_takes_effect() {
    let shown = format!("width: {W}px; height: {H}px; overflow: auto");
    let mut c = Case::new("display: none", 20);
    c.doc.set_attribute(c.scroller, "style", &shown);
    c.doc.set_scroll_top(c.scroller, 60.0);
    c.layout();
    assert_eq!(c.top(), 60.0);
    c.doc
        .set_attribute(c.scroller, "style", &format!("{shown}; display: none"));
    c.layout();
    c.doc.set_attribute(c.scroller, "style", &shown);
    c.doc.set_scroll_top(c.scroller, f64::INFINITY);
    c.layout();
    assert_eq!(c.top(), 20.0 * ROW - H);
}

#[test]
fn a_smooth_write_is_aimed_inside_the_range() {
    let mut c = Case::new("", 20);
    let target = |c: &Case| c.doc.tree.scroll.smooth_scroll_requests[0].target;
    let height = c.doc.scroll_height(c.scroller);
    c.doc
        .scroll_to_with(c.scroller, None, Some(height), ScrollBehavior::Smooth);
    assert_eq!(target(&c), 20.0 * ROW - H);
    assert_eq!(c.top(), 0.0);
    // Aimed at the end a batch moves, and landed with no animator.
    for _ in 0..20 {
        c.push_row(RED);
    }
    let height = c.doc.scroll_height(c.scroller);
    c.doc
        .scroll_to_with(c.scroller, None, Some(height), ScrollBehavior::Smooth);
    c.layout();
    c.doc.tree.flush_smooth_scroll_requests();
    assert_eq!(c.top(), 40.0 * ROW - H);
    assert_eq!(c.events(), 1);
}

/// A snap container that follows its end, with the layout owed: settled, then
/// snapped, one event.
#[test]
fn a_snap_container_follows_its_new_end() {
    let mut c = Case::unlaid("scroll-snap-type: y mandatory", 0);
    let add = |c: &mut Case| {
        let rows = c.rows;
        el(
            &mut c.doc,
            rows,
            "div",
            "height: 100px; scroll-snap-align: start",
        );
    };
    for _ in 0..4 {
        add(&mut c);
    }
    c.layout();
    c.events();
    add(&mut c);
    add(&mut c);
    c.follow();
    c.layout();
    assert_eq!(c.top(), 500.0);
    assert_eq!(c.events(), 1);
    // Back to where it rests: nothing moved, nothing heard.
    add(&mut c);
    c.doc.set_scroll_top(c.scroller, 510.0);
    c.layout();
    assert_eq!((c.top(), c.events()), (500.0, 0));
}

#[test]
fn a_textarea_follows_the_value_just_written() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let area = el(
        &mut doc,
        body,
        "textarea",
        "width: 200px; height: 60px; padding: 0; border: 0; font-size: 16px; line-height: 20px",
    );
    let lines = |n: usize| vec!["x"; n].join("\n");
    doc.set_attribute(area, "value", &lines(10));
    doc.resolve_layout(VP.0, VP.1);
    for n in [11, 30] {
        doc.set_attribute(area, "value", &lines(n));
        let height = doc.scroll_height(area);
        doc.set_scroll_top(area, height);
        doc.resolve_layout(VP.0, VP.1);
        let range = doc.scroll_height(area) - doc.client_height(area);
        assert_eq!(doc.scroll_height(area), n as f64 * 20.0);
        assert_eq!(doc.scroll_top(area), range, "{n} lines");
    }
}

/// A box removed with its write unsettled leaves nothing for the node that
/// takes its slot.
#[test]
fn a_removed_box_takes_its_write_with_it() {
    let mut c = Case::new("", 20);
    c.push_row(RED);
    c.follow();
    let body = c.doc.body();
    c.doc.remove_child(body, c.scroller);
    c.doc.discard_node(c.scroller);
    let scroller = el(
        &mut c.doc,
        body,
        "div",
        "width: 200px; height: 100px; overflow: auto",
    );
    el(&mut c.doc, scroller, "div", "height: 900px");
    c.layout();
    assert_eq!(c.doc.scroll_top(scroller), 0.0);
    assert_eq!(c.events(), 0);
}

/// An element whose box stops scrolling (no scroll container any more, or
/// hidden, by itself or by its parent) is at 0 and takes no write; it is back
/// where it was once it scrolls again, with no event either way, or held to the
/// range it then has, with one. As in Chrome 159.
#[test]
fn a_box_that_is_no_scroller_for_a_while() {
    for (property, off, on, by_parent) in [
        ("display", "inline", "block", false),
        ("display", "contents", "block", false),
        ("overflow", "visible", "auto", false),
        ("display", "none", "block", false),
        ("display", "none", "block", true),
    ] {
        let what = format!("{property}: {off}, by its parent: {by_parent}");
        let mut c = Case::new("", 14);
        let changed = if by_parent { c.doc.body() } else { c.scroller };
        c.doc.set_scroll_top(c.scroller, 60.0);
        assert_eq!(c.events(), 1);

        c.doc.set_style(changed, property, off);
        c.layout();
        assert_eq!(c.top(), 0.0, "{what}");
        if off != "none" {
            assert_eq!(c.pixel(150, 270), RED, "{what}: the last of 14 rows");
        }
        c.doc.set_scroll_top(c.scroller, 30.0);
        assert_eq!(c.top(), 0.0, "{what}, written");
        c.layout();

        c.doc.set_style(changed, property, on);
        c.layout();
        assert_eq!(c.top(), 60.0, "{what}, then {on}");
        assert_eq!(c.events(), 0, "{what}");

        // Shorter by the time it scrolls again.
        c.doc.set_style(changed, property, off);
        c.layout();
        let last = c.doc.tree.nodes[c.rows.0].children[7..].to_vec();
        for row in last {
            c.doc.remove_child(c.rows, NodeId(row));
        }
        c.doc.set_style(changed, property, on);
        c.layout();
        let end = 7.0 * ROW - H;
        assert_eq!((c.top(), c.events()), (end, 1), "{what}, with less in it");
        c.layout();
        assert_eq!(c.events(), 0, "{what}: told once");

        // Written as it is shown, over less again: one event, for where the
        // write leaves it.
        c.doc.set_style(changed, property, off);
        c.layout();
        let row = c.doc.tree.nodes[c.rows.0].children[6];
        c.doc.remove_child(c.rows, NodeId(row));
        c.doc.set_style(changed, property, on);
        c.doc.set_scroll_top(c.scroller, 5.0);
        c.layout();
        assert_eq!((c.top(), c.events()), (5.0, 1), "{what}, and written");
    }
}

/// A write in the batch that stops the box scrolling is where it comes back
/// to if it was made before the change, and nothing if after, as in Chrome
/// 159, which lays out at the write. The write has its event. (One past the end
/// has another when the box is back: only then is it held to the range.)
#[test]
fn a_write_beside_the_change_that_stops_a_box_scrolling() {
    for (property, off, on) in [
        ("overflow", "visible", "auto"),
        ("display", "none", "block"),
    ] {
        for (write_first, to, back, told) in [
            (true, 30.0, 30.0, 0),
            (true, 1e9, 180.0, 1),
            (false, 30.0, 60.0, 0),
        ] {
            let what = format!("{property}: {off}, {to} written first: {write_first}");
            let mut c = Case::new("", 14);
            c.doc.set_scroll_top(c.scroller, 60.0);
            c.events();
            if write_first {
                // The layout owed is not this box's.
                let body = c.doc.body();
                el(&mut c.doc, body, "div", "height: 1px");
                c.doc.set_scroll_top(c.scroller, to);
            }
            c.doc.set_style(c.scroller, property, off);
            if !write_first {
                c.doc.set_scroll_top(c.scroller, to);
            }
            c.layout();
            let moved = usize::from(write_first);
            assert_eq!((c.top(), c.events()), (0.0, moved), "{what}");
            c.doc.set_style(c.scroller, property, on);
            c.layout();
            assert_eq!((c.top(), c.events()), (back, told), "{what}");
        }
    }
}

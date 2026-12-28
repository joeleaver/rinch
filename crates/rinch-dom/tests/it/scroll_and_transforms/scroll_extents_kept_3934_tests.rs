//! A write of a scroll offset does not measure the content again (#3934): the
//! extents are kept until something they were measured from changes, and each
//! kind of change is here, with what a write then lands on.
//!
//! Every case first has the extents kept (`Doc::primed` writes twice, and the
//! second write reads nothing), then changes one thing, and writes past the
//! end: the offset is the new range's, so a kept extent that should have gone
//! gives the old number.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::paint::scrollbar::{ScrollbarAxis, overflows, scrollbars};
use rinch_dom::testing::{deep_overflow_measured, scroll_extent_children_measured};

const VP: (f32, f32) = (800.0, 600.0);
/// Past any end here.
const FAR: f64 = 100_000.0;
/// A 200x100 scroller, holding `rows`.
const PORT: &str = "width: 200px; height: 100px";
/// A child of the size of the scroller, whose own child overflows it by 200px
/// down.
const DEEP: &str =
    r#"<div id="c" style="height: 100px"><div id="g" style="height: 300px"></div></div>"#;

struct Doc {
    d: RinchDocument,
    s: NodeId,
}

impl Doc {
    fn new(css: &str, scroller: &str, content: &str) -> Self {
        let mut d = RinchDocument::new();
        d.load_css(&format!("body {{ margin: 0 }} {css}"));
        let body = d.body();
        d.set_inner_html(
            body,
            &format!(r#"<div id="s" style="{PORT}; overflow: auto; {scroller}">{content}</div>"#),
        );
        d.resolve_layout(VP.0, VP.1);
        d.resolve_layout(VP.0, VP.1);
        let s = d.query_selector("#s").expect("#s");
        Self { d, s }
    }

    /// The same, with its extents kept: the last write measured nothing.
    fn primed(css: &str, scroller: &str, content: &str) -> Self {
        let mut doc = Self::new(css, scroller, content);
        doc.prime();
        doc
    }

    fn prime(&mut self) {
        self.d.set_scroll_top(self.s, 1.0);
        assert_eq!(self.measured_by(|d| d.d.set_scroll_top(d.s, 0.0)), 0);
    }

    /// How many children `f` measures, of the containers and below them.
    fn measured_by(&mut self, f: impl FnOnce(&mut Self)) -> u64 {
        let count = |d: &Self| {
            scroll_extent_children_measured(&d.d.tree) + deep_overflow_measured(&d.d.tree)
        };
        let before = count(self);
        f(self);
        count(self) - before
    }

    fn id(&self, id: &str) -> NodeId {
        self.d.query_selector(&format!("#{id}")).expect(id)
    }

    fn style(&mut self, id: &str, property: &str, value: &str) {
        let node = self.id(id);
        self.d.set_style(node, property, value);
    }

    fn layout(&mut self) {
        self.d.resolve_layout(VP.0, VP.1);
    }

    /// Where a write past the end lands, down.
    fn end(&mut self) -> f64 {
        self.d.set_scroll_top(self.s, FAR);
        self.d.scroll_top(self.s)
    }

    /// Where a write past the end lands, across.
    fn right(&mut self) -> f64 {
        self.d.set_scroll_left(self.s, FAR);
        self.d.scroll_left(self.s)
    }

    /// Change `id`'s `property` to `value`, lay out, and compare the ends
    /// before and after.
    fn restyled(mut self, id: &str, property: &str, value: &str, was: f64, now: f64) {
        assert_eq!(self.end(), was, "before {property}: {value}");
        self.style(id, property, value);
        self.layout();
        assert_eq!(self.end(), now, "after {property}: {value}");
    }
}

fn rows(n: usize) -> String {
    (0..n)
        .map(|i| format!(r#"<div id="r{i}" style="height: 20px"></div>"#))
        .collect()
}

/// What a write measures, first after a layout and from then on, at `n` rows.
fn cost_of_writes(scroller: &str, n: usize) -> (u64, u64) {
    let mut doc = Doc::new("", scroller, &rows(n));
    doc.style("r0", "height", "30px");
    doc.layout();
    let first = doc.measured_by(|d| d.d.set_scroll_top(d.s, 5.0));
    assert_eq!(doc.d.scroll_top(doc.s), 5.0);
    let then = doc.measured_by(|d| {
        for i in 0..10 {
            d.d.set_scroll_top(d.s, 10.0 * f64::from(i));
            assert_eq!(d.d.scroll_top(d.s), 10.0 * f64::from(i));
        }
        d.end();
        d.right();
        d.d.scroll_height(d.s);
        // As a notch's frame: no style or layout is owed.
        d.layout();
        d.end();
    });
    (first, then)
}

#[test]
fn a_write_costs_the_same_at_any_number_of_rows() {
    for scroller in ["", "overflow: hidden", "direction: rtl"] {
        for n in [50, 500] {
            let (first, then) = cost_of_writes(scroller, n);
            // The count counts: the first range after a layout reads them all.
            assert!(first >= n as u64, "{scroller}: {first} at {n} rows");
            assert_eq!(then, 0, "{scroller}: at {n} rows");
        }
    }
}

/// The bar, the wheel and a write ask for one range, so whichever is first
/// after a layout measures it for the rest: a frame has painted its bars by
/// the time the next write comes.
#[test]
fn a_painted_bar_measures_for_the_write_after_it() {
    let mut doc = Doc::new("", "", &rows(50));
    doc.style("r0", "height", "30px");
    doc.layout();
    assert!(
        doc.measured_by(|d| {
            scrollbars(&d.d.tree, d.s.0, 1.0);
        }) >= 50
    );
    let after = doc.measured_by(|d| {
        assert!(overflows(&d.d.tree, d.s.0, ScrollbarAxis::Vertical));
        assert_eq!(d.end(), 910.0);
    });
    assert_eq!(after, 0);
}

/// With a layout owed the range is the next layout's to find, so a write
/// measures nothing.
#[test]
fn a_write_with_a_layout_owed_measures_nothing() {
    let mut doc = Doc::new("", "", &rows(50));
    doc.style("r0", "height", "30px");
    assert_eq!(doc.measured_by(|d| d.d.set_scroll_top(d.s, 70.0)), 0);
    doc.layout();
    assert_eq!(doc.d.scroll_top(doc.s), 70.0);
}

#[test]
fn rows_added_and_removed() {
    let mut doc = Doc::primed("", "", &rows(10));
    assert_eq!(doc.end(), 100.0);
    let row = doc.d.create_element("div");
    doc.d.set_attribute(row, "style", "height: 50px");
    let s = doc.s;
    doc.d.append_child(s, row);
    doc.layout();
    assert_eq!(doc.end(), 150.0);
    doc.d.remove_child(s, row);
    doc.layout();
    assert_eq!(doc.end(), 100.0);
}

#[test]
fn a_text_written() {
    let mut doc = Doc::primed(
        "",
        "line-height: 20px; white-space: pre",
        r#"<div id="t">a</div>"#,
    );
    assert_eq!(doc.end(), 0.0);
    let t = doc.id("t");
    doc.d.set_text_content(t, "a\nb\nc\nd\ne\nf\ng");
    doc.layout();
    assert_eq!(doc.end(), 40.0);
}

#[test]
fn a_rows_size() {
    Doc::primed("", "", &rows(10)).restyled("r3", "height", "70px", 100.0, 150.0);
    Doc::primed("", "", &rows(10)).restyled("r9", "margin-bottom", "30px", 100.0, 130.0);
}

#[test]
fn the_scrollers_own_box() {
    let border_box = "box-sizing: border-box";
    Doc::primed("", "", &rows(10)).restyled("s", "height", "60px", 100.0, 140.0);
    Doc::primed("", border_box, &rows(10)).restyled("s", "padding-bottom", "30px", 100.0, 130.0);
    Doc::primed("", border_box, &rows(10)).restyled("s", "border-top", "9px solid", 100.0, 109.0);
    // Measured against the box: a percentage, and the end padding, which is
    // taken off a box overflowing from below the children.
    let tall = r#"<div style="height: 300%"></div>"#;
    Doc::primed("", "", tall).restyled("s", "height", "60px", 200.0, 120.0);
    Doc::primed("", border_box, DEEP).restyled("s", "padding-bottom", "30px", 200.0, 200.0);
}

#[test]
fn the_direction() {
    let mut doc = Doc::primed(
        "",
        "",
        r#"<div id="w" style="width: 500px; height: 10px"></div>"#,
    );
    assert_eq!(doc.right(), 300.0);
    doc.style("s", "direction", "rtl");
    doc.layout();
    assert_eq!(doc.right(), 0.0);
    let s = doc.s;
    doc.d.set_scroll_left(s, -FAR);
    assert_eq!(doc.d.scroll_left(s), -300.0);
}

/// A box off the inline end is off the start the other way round, where
/// nothing scrolls to it.
#[test]
fn the_direction_with_a_box_past_one_edge() {
    let html = r#"<div style="position: relative; left: 250px; width: 100px; height: 10px"></div>"#;
    let mut doc = Doc::primed("", "", html);
    assert_eq!(doc.right(), 150.0);
    doc.style("s", "direction", "rtl");
    doc.layout();
    let s = doc.s;
    doc.d.set_scroll_left(s, -FAR);
    assert_eq!(doc.d.scroll_left(s), 0.0);
}

#[test]
fn the_overflow_of_a_box_below_and_of_the_scroller() {
    Doc::primed("", "", DEEP).restyled("c", "overflow", "clip", 200.0, 0.0);
    // An `overflow: hidden` box takes the end padding off what is drawn below
    // its children too, so the range is one whichever it is.
    let mut doc = Doc::primed("", "", DEEP);
    for overflow in ["hidden", "auto", "scroll"] {
        doc.style("s", "overflow", overflow);
        doc.layout();
        assert_eq!(doc.end(), 200.0, "{overflow}");
    }
    // No scroll container has no range: the offset stands as written.
    doc.style("s", "overflow", "visible");
    doc.layout();
    assert_eq!(doc.end(), FAR);
}

#[test]
fn an_absolute_box_below() {
    let html = r#"<div style="height: 20px"><div><div id="a" style="position: absolute; top: 250px; left: 0; width: 10px; height: 50px"></div></div></div>"#;
    let port = "position: relative";
    Doc::primed("", port, html).restyled("a", "top", "450px", 200.0, 400.0);
    Doc::primed("", port, html).restyled("a", "position", "fixed", 200.0, 0.0);
    // Its containing block is above the scroller now.
    Doc::primed("", port, html).restyled("s", "position", "static", 200.0, 0.0);
}

#[test]
fn a_box_that_stops_and_starts_making_a_box() {
    Doc::primed("", "", &rows(10)).restyled("r3", "display", "none", 100.0, 80.0);
    Doc::primed("", "", DEEP).restyled("g", "display", "none", 200.0, 0.0);
    let mut doc = Doc::primed("", "", &rows(10));
    let end = doc.end();
    doc.style("s", "display", "none");
    doc.layout();
    doc.style("s", "display", "block");
    doc.style("r0", "height", "40px");
    doc.layout();
    assert_eq!((end, doc.end()), (100.0, 120.0));
}

#[test]
fn a_scroller_detached_and_put_back() {
    let mut doc = Doc::primed("", "", &rows(10));
    assert_eq!(doc.end(), 100.0);
    let (body, s, row) = (doc.d.body(), doc.s, doc.id("r0"));
    doc.d.remove_child(body, s);
    doc.d.set_style(row, "height", "60px");
    doc.d.append_child(body, s);
    doc.layout();
    assert_eq!(doc.end(), 140.0);
}

/// A transform is paint-only: no layout runs, and none of the layout's epochs
/// move.
#[test]
fn a_transform_restyled() {
    Doc::primed("", "", &rows(10)).restyled("r9", "transform", "translateY(40px)", 100.0, 140.0);
    Doc::primed("", "", DEEP).restyled("g", "transform", "translateY(40px)", 200.0, 240.0);
    Doc::primed("", "overflow: hidden", DEEP).restyled(
        "g",
        "transform",
        "translateY(40px)",
        200.0,
        240.0,
    );
}

/// A tick writes a transform's value and invalidates nothing: a box the
/// container measures, one below it, and one below an `overflow: hidden` box,
/// from the identity (which no measure notes) and back to it.
#[test]
fn a_transform_in_transition() {
    let abs = r#"<div style="height: 20px"><div><div id="a" style="position: absolute; top: 250px; width: 10px; height: 50px"></div></div></div>"#;
    let row = rows(10);
    for (name, scroller, content, id, rest) in [
        ("a child", "", row.as_str(), "r9", 100.0),
        ("below", "", DEEP, "g", 200.0),
        ("below hidden", "overflow: hidden", DEEP, "g", 200.0),
        ("absolute", "position: relative", abs, "a", 200.0),
    ] {
        for (from, to) in [(0.0, 80.0), (80.0, 0.0), (40.0, 120.0)] {
            let css = format!(
                "#{id} {{ transform: translateY({from}px); transition: transform 1s linear }}"
            );
            let mut doc = Doc::primed(&css, scroller, content);
            let what = format!("{name}, {from} to {to}");
            assert_eq!(doc.end(), rest + from, "{what}: at rest");
            doc.style(id, "transform", &format!("translateY({to}px)"));
            doc.layout();
            let t0 = doc.start_of_transition(id);
            for at in [0.0, 0.25, 0.5, 0.75, 1.0] {
                rinch_dom::transition::tick_transitions(&mut doc.d.tree, t0 + at * 1000.0);
                let end = doc.end();
                let expected = rest + from + (to - from) * at;
                assert!(
                    (end - expected).abs() < 1.01,
                    "{what}: {end} at {at}, not {expected}"
                );
                // Kept again until the next tick.
                assert_eq!(
                    doc.measured_by(|d| {
                        d.end();
                    }),
                    0,
                    "{what} at {at}"
                );
            }
        }
    }
}

impl Doc {
    fn start_of_transition(&self, id: &str) -> f64 {
        let id = self.id(id);
        self.d.tree.animations.active_transitions[&id.0]
            .values()
            .next()
            .expect("a transition")
            .start_time_ms
    }
}

/// An animation elsewhere is no part of this range.
#[test]
fn a_transform_in_transition_elsewhere_keeps_the_extents() {
    let css = "#o { transform: translateX(1px); transition: transform 1s linear }";
    let mut doc = Doc::new(css, "", &rows(50));
    let body = doc.d.body();
    let o = doc.d.create_element("div");
    doc.d.set_attribute(o, "id", "o");
    doc.d.append_child(body, o);
    doc.layout();
    doc.style("o", "transform", "translateX(100px)");
    doc.layout();
    let t0 = doc.start_of_transition("o");
    doc.prime();
    for at in [100.0, 200.0, 300.0] {
        rinch_dom::transition::tick_transitions(&mut doc.d.tree, t0 + at);
        assert_eq!(
            doc.measured_by(|d| {
                d.end();
            }),
            0
        );
    }
}

/// The layout's clamp measures before a table's cells are aligned: what an
/// `overflow: hidden` scroller's range was then is not kept.
#[test]
fn a_cell_aligned_in_a_scroller_without_bars() {
    let html = r#"<table style="border-spacing: 0"><tr><td id="v" style="padding: 0; height: 80px"><div style="height: 10px"><div style="height: 300px; width: 5px"></div></div></td></tr></table>"#;
    let mut doc = Doc::primed("#v { vertical-align: top }", "overflow: hidden", html);
    assert_eq!(doc.end(), 200.0);
    doc.style("v", "vertical-align", "bottom");
    doc.style("v", "height", "81px");
    doc.layout();
    assert_eq!(doc.end(), 271.0);
}

/// The walk below the children, made by the clamp before a cell was aligned,
/// is measured again at the next push from below it, one that moves no
/// other key too: the scroll of a box that clips.
#[test]
fn a_scroll_below_an_aligned_cell() {
    let html = r#"<table style="border-spacing: 0"><tr><td style="padding: 0; height: 200px; vertical-align: bottom"><div style="height: 10px"><div style="height: 400px; width: 5px"></div><div id="n" style="height: 10px; width: 20px; overflow: auto"><div style="height: 50px"></div></div></div></td></tr></table>"#;
    let mut doc = Doc::primed("", "", html);
    let body = doc.d.body();
    let other = doc.d.create_element("div");
    doc.d.append_child(body, other);
    doc.layout();
    doc.d.set_scroll_top(doc.s, 150.0);
    doc.d.tree.consume_paint_dirty();
    doc.d.set_style(other, "height", "5px");
    doc.layout();
    doc.end();
    let n = doc.id("n");
    doc.d.set_scroll_top(n, 20.0);
    assert_eq!(doc.end(), 500.0);
}

/// A box sized by the viewport.
#[test]
fn a_viewport_resized() {
    let tall = r#"<div style="height: 50vh"></div>"#;
    let mut doc = Doc::primed("", "", tall);
    assert_eq!(doc.end(), 200.0);
    doc.d.resolve_layout(VP.0, 800.0);
    assert_eq!(doc.end(), 300.0);
}

/// A box that does not clip its content holds whatever offset it is given,
/// and that moves what is measured below it, with no layout.
#[test]
fn a_scroll_of_a_box_below_that_does_not_clip() {
    let mut doc = Doc::primed("#g { transform: translateY(40px) }", "", DEEP);
    assert_eq!(doc.end(), 240.0);
    let c = doc.id("c");
    doc.d.set_scroll_top(c, 50.0);
    assert_eq!(doc.end(), 190.0);
}

/// A box at the identity is not one a measure notes a transform of; the
/// animation that starts after its delay takes it off with no other sign.
#[test]
fn an_animation_that_starts_from_the_identity() {
    let row = rows(10);
    for (name, content, id, rest) in [
        ("a child", row.as_str(), "r9", 100.0),
        ("below", DEEP, "g", 200.0),
    ] {
        let css = format!(
            "@keyframes k {{ from {{ transform: translateY(0px) }} to {{ transform: translateY(80px) }} }} \
             #{id} {{ transform: translateY(0px); animation: k 1s linear 1s }}"
        );
        let mut doc = Doc::primed(&css, "", content);
        assert_eq!(doc.end(), rest, "{name}: before");
        let node = doc.id(id);
        let t0 = doc.d.tree.animations.active_animations[&node.0][0].start_time_ms;
        rinch_dom::animation::tick_animations(&mut doc.d.tree, t0 + 1500.0);
        assert_eq!(doc.end(), rest + 40.0, "{name}: half way");
        rinch_dom::animation::tick_animations(&mut doc.d.tree, t0 + 1750.0);
        assert_eq!(doc.end(), rest + 60.0, "{name}: later");
    }
}

/// A tick of a property that layout reads leaves the boxes a layout behind
/// the styles: nothing is kept until that layout.
#[test]
fn a_margin_in_transition() {
    let css = "#r9 { margin-bottom: 0px; transition: margin-bottom 1s linear }";
    let mut doc = Doc::primed(css, "", &rows(10));
    doc.d.set_animation_clock_ms(Some(1000.0));
    doc.style("r9", "margin-bottom", "40px");
    doc.layout();
    assert_eq!(doc.end(), 100.0);
    for (at, end) in [(1250.0, 110.0), (1500.0, 120.0), (2000.0, 140.0)] {
        doc.d.set_animation_clock_ms(Some(at));
        doc.d.tick_transitions();
        for _ in 0..2 {
            assert!(
                doc.measured_by(|d| {
                    d.d.scroll_height(d.s);
                }) > 0,
                "at {at}"
            );
        }
        doc.layout();
        assert_eq!(doc.end(), end, "at {at}");
    }
}

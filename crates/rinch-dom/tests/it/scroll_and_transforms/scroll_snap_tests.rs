//! Scroll snapping in rinch-dom (#3630, `docs/design/scroll-snap.md` §3):
//! a programmatic write to a snap container is snapped as it is written, and
//! a container is re-snapped after a layout that moves its areas. Every
//! number was measured in Chrome 159 on the design note's fixture: a 300x200
//! scroller holding blocks 100, 150, 80, 300, 120, 100 and 100 px tall
//! (starts 0, 100, 250, 330, 630, 750, 850; range 0..=750), the fourth taller
//! than the scrollport. The choice strategies themselves are pinned in
//! `rinch-dom/src/scroll_snap/choose_tests.rs`; the gestures in
//! `rinch/src/app/tests/scroll_snap_*`.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId, ScrollBehavior};
use rinch_dom::RinchDocument;

const HEIGHTS: [u32; 7] = [100, 150, 80, 300, 120, 100, 100];

struct Fixture {
    doc: RinchDocument,
    scroller: NodeId,
    blocks: Vec<NodeId>,
}

fn block(doc: &mut RinchDocument, height: u32, align: &str) -> NodeId {
    let b = doc.create_element("div");
    doc.set_attribute(
        b,
        "style",
        &format!("height: {height}px; scroll-snap-align: {align}"),
    );
    b
}

/// The fixture, `scroller_style` added to the scroller's, laid out.
fn fixture(scroller_style: &str, align: &str) -> Fixture {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let scroller = doc.create_element("div");
    doc.set_attribute(
        scroller,
        "style",
        &format!("width: 300px; height: 200px; overflow: auto; {scroller_style}"),
    );
    doc.append_child(body, scroller);
    let blocks = HEIGHTS
        .iter()
        .map(|&h| {
            let b = block(&mut doc, h, align);
            doc.append_child(scroller, b);
            b
        })
        .collect();
    doc.resolve_layout(800.0, 600.0);
    doc.drain_scroll_clamps();
    Fixture {
        doc,
        scroller,
        blocks,
    }
}

fn layout(f: &mut Fixture) {
    f.doc.resolve_layout(800.0, 600.0);
}

#[test]
fn a_scroll_top_write_reads_back_snapped_for_each_alignment() {
    let at = [20.0, 60.0, 200.0, 500.0, 560.0, 800.0];
    let rows = [
        ("start", [0.0, 100.0, 250.0, 430.0, 630.0, 750.0]),
        ("center", [0.0, 75.0, 190.0, 430.0, 590.0, 750.0]),
        ("end", [0.0, 50.0, 130.0, 550.0, 550.0, 750.0]),
    ];
    for (align, want) in rows {
        let mut f = fixture("scroll-snap-type: y mandatory", align);
        let got: Vec<f64> = at
            .iter()
            .map(|&v| {
                f.doc.set_scroll_top(f.scroller, v);
                f.doc.scroll_top(f.scroller)
            })
            .collect();
        assert_eq!(got, want, "{align}");
    }
}

#[test]
fn padding_margin_and_covering_areas_match_chrome() {
    let mut f = fixture(
        "scroll-snap-type: y mandatory; scroll-padding-top: 20px",
        "start; scroll-margin-top: 10px",
    );
    let got: Vec<f64> = [20.0, 60.0, 200.0, 560.0, 800.0]
        .iter()
        .map(|&v| {
            f.doc.set_scroll_top(f.scroller, v);
            f.doc.scroll_top(f.scroller)
        })
        .collect();
    assert_eq!(got, [0.0, 70.0, 220.0, 600.0, 750.0]);

    // Inside the tall block's range the offset stands; outside, its edge
    // is the nearest position.
    let mut f = fixture("scroll-snap-type: y mandatory", "start");
    for (v, want) in [(400.0, 400.0), (500.0, 430.0), (300.0, 330.0)] {
        f.doc.set_scroll_top(f.scroller, v);
        assert_eq!(f.doc.scroll_top(f.scroller), want, "from {v}");
    }
}

#[test]
fn proximity_snaps_only_within_a_third_of_the_snapport() {
    let mut f = fixture("scroll-snap-type: y proximity", "start");
    f.doc.set_scroll_top(f.scroller, 496.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 430.0);
    f.doc.set_scroll_top(f.scroller, 497.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 497.0);
}

#[test]
fn a_snapped_write_fires_one_scroll_event_at_the_snapped_offset() {
    let mut f = fixture("scroll-snap-type: y mandatory", "start");
    f.doc
        .scroll_to_with(f.scroller, None, Some(60.0), ScrollBehavior::Instant);
    assert_eq!(f.doc.drain_scroll_clamps(), vec![(f.scroller, 100.0)]);
    // The layout that follows finds it at rest on the area: no second event.
    layout(&mut f);
    assert!(f.doc.drain_scroll_clamps().is_empty());
    assert_eq!(f.doc.scroll_top(f.scroller), 100.0);
}

#[test]
fn a_write_while_a_layout_is_owed_snaps_after_that_layout() {
    let mut f = fixture("scroll-snap-type: y mandatory", "start");
    // A style change leaves the layout owed: the write stands until the
    // re-snap after the next layout (a documented difference from Chrome).
    f.doc.set_attribute(f.blocks[6], "style", "height: 101px");
    f.doc.set_scroll_top(f.scroller, 60.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 60.0);
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 100.0);
}

#[test]
fn a_write_while_a_paint_only_restyle_is_owed_snaps_after_it() {
    // A background change restyles but moves no box, so its layout pass
    // keeps the epoch; the deferred write is snapped all the same.
    let mut f = fixture("scroll-snap-type: y mandatory", "start");
    f.doc.set_attribute(
        f.blocks[6],
        "style",
        "height: 100px; scroll-snap-align: start; background: red",
    );
    f.doc.set_scroll_top(f.scroller, 137.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 137.0);
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 100.0);
}

#[test]
fn a_rest_follows_its_area_as_the_layout_moves_it() {
    let mut f = fixture(
        "scroll-snap-type: y mandatory; overflow-anchor: none",
        "start",
    );
    f.doc.set_scroll_top(f.scroller, 250.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 250.0);
    f.doc.drain_scroll_clamps();

    // A 50 px block prepended: the third block is now at 300.
    let first = block(&mut f.doc, 50, "start");
    f.doc.insert_before(f.scroller, first, f.blocks[0]);
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 300.0);
    assert_eq!(f.doc.drain_scroll_clamps(), vec![(f.scroller, 300.0)]);

    // The first block grown by 30: 330.
    f.doc
        .set_attribute(first, "style", "height: 80px; scroll-snap-align: start");
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 330.0);

    // The block it rests on removed: an End choice from 330, which is now the
    // tall block's start.
    f.doc.remove_child(f.scroller, f.blocks[2]);
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 330.0);

    // A layout that moves nothing leaves it, and fires nothing.
    f.doc.drain_scroll_clamps();
    layout(&mut f);
    assert!(f.doc.drain_scroll_clamps().is_empty());
}

#[test]
fn turning_snapping_on_snaps_the_offset_to_the_nearest_position() {
    let mut f = fixture("", "start");
    f.doc.set_scroll_top(f.scroller, 60.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 60.0, "no snapping yet");
    f.doc.set_attribute(
        f.scroller,
        "style",
        "width: 300px; height: 200px; overflow: auto; scroll-snap-type: y mandatory",
    );
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 100.0);
}

#[test]
fn a_container_first_laid_out_snaps_its_initial_position() {
    // Chrome: a container whose first area sits 15 px down starts at 15.
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        "width: 300px; height: 200px; overflow: auto; scroll-snap-type: y mandatory",
    );
    doc.append_child(body, s);
    let spacer = doc.create_element("div");
    doc.set_attribute(spacer, "style", "height: 15px");
    doc.append_child(s, spacer);
    for _ in 0..5 {
        let b = block(&mut doc, 100, "start");
        doc.append_child(s, b);
    }
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(doc.scroll_top(s), 15.0);
}

#[test]
fn an_rtl_container_aligns_start_on_its_right_edge() {
    // Chrome: five 100 px blocks side by side in an rtl 300 px scroller,
    // `start`: writes of -10, -90 and -160 read back 0, -100 and -200.
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        "direction: rtl; display: flex; width: 300px; height: 100px; \
         overflow: auto; scroll-snap-type: x mandatory",
    );
    doc.append_child(body, s);
    for _ in 0..5 {
        let b = doc.create_element("div");
        doc.set_attribute(
            b,
            "style",
            "flex: none; width: 100px; height: 100px; scroll-snap-align: start",
        );
        doc.append_child(s, b);
    }
    doc.resolve_layout(800.0, 600.0);
    let got: Vec<f64> = [-10.0, -90.0, -160.0]
        .iter()
        .map(|&v| {
            doc.set_scroll_left(s, v);
            doc.scroll_left(s)
        })
        .collect();
    assert_eq!(got, [0.0, -100.0, -200.0]);
}

#[test]
fn a_two_axis_grid_snaps_each_axis_among_the_visible_areas() {
    // 150x150 cells on the diagonal of a 200x200 `both` scroller (a 600x600
    // grid): `scrollTo(250, 0)` lands at (150, 150).
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        "position: relative; width: 200px; height: 200px; overflow: auto; \
         scroll-snap-type: both mandatory",
    );
    doc.append_child(body, s);
    let filler = doc.create_element("div");
    doc.set_attribute(filler, "style", "width: 600px; height: 600px");
    doc.append_child(s, filler);
    for i in 0..4 {
        let cell = doc.create_element("div");
        doc.set_attribute(
            cell,
            "style",
            &format!(
                "position: absolute; left: {p}px; top: {p}px; width: 150px; \
                 height: 150px; scroll-snap-align: start",
                p = i * 150
            ),
        );
        doc.append_child(s, cell);
    }
    doc.resolve_layout(800.0, 600.0);
    doc.scroll_to_with(s, Some(250.0), Some(0.0), ScrollBehavior::Instant);
    assert_eq!((doc.scroll_left(s), doc.scroll_top(s)), (150.0, 150.0));
}

#[test]
fn a_document_without_snapping_is_left_alone() {
    let mut f = fixture("", "start");
    f.doc.set_scroll_top(f.scroller, 60.0);
    layout(&mut f);
    assert_eq!(f.doc.scroll_top(f.scroller), 60.0);
}

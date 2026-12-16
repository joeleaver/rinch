//! The scroll snap events rinch-dom queues (#3694, `docs/design/scroll-snap.md`
//! §5): `scrollsnapchanging` / `scrollsnapchange` as a programmatic write, a
//! re-snap after layout or a style change rests a container. The rules were
//! measured in Chrome 159 on the design note's fixture (a 300x200 scroller,
//! blocks 100, 150, 80, 300, 120, 100 and 100 px tall at 0, 100, 250, 330,
//! 630, 750 and 850). The gestures, which also name where they are headed,
//! are in `rinch/src/app/tests/scroll_snap_events_tests.rs`.

use rinch_core::dom::{DomContent, DomScroll, DomTree, NodeId};
use rinch_dom::{RinchDocument, SnapEventKind};

const HEIGHTS: [u32; 7] = [100, 150, 80, 300, 120, 100, 100];
const STYLE: &str = "width: 300px; height: 200px; overflow: auto";

/// What an event names, `(kind, inline, block)`, areas by their place in
/// the fixture (`None`: no area on that axis; `Some(99)`: a node not in it).
type Ev = (SnapEventKind, Option<usize>, Option<usize>);

use SnapEventKind::{Change, Changing};

struct Fixture {
    doc: RinchDocument,
    scroller: NodeId,
    blocks: Vec<NodeId>,
}

fn block(doc: &mut RinchDocument, height: u32) -> NodeId {
    let b = doc.create_element("div");
    doc.set_attribute(
        b,
        "style",
        &format!("height: {height}px; scroll-snap-align: start"),
    );
    b
}

/// What rinch-dom reads of a handler: that its attribute is there.
fn hear(doc: &mut RinchDocument, node: NodeId) {
    for attribute in ["data-onscrollsnapchange", "data-onscrollsnapchanging"] {
        doc.set_attribute(node, attribute, "1");
    }
}

/// The fixture, `snap` added to the scroller's style, both handlers on it,
/// laid out, with the events of that first layout left queued.
fn fixture_with(snap: &str, heights: &[u32]) -> Fixture {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let scroller = doc.create_element("div");
    doc.set_attribute(scroller, "style", &format!("{STYLE}; {snap}"));
    hear(&mut doc, scroller);
    doc.append_child(body, scroller);
    let blocks = heights
        .iter()
        .map(|&h| {
            let b = block(&mut doc, h);
            doc.append_child(scroller, b);
            b
        })
        .collect();
    layout_doc(&mut doc);
    Fixture {
        doc,
        scroller,
        blocks,
    }
}

/// The y-mandatory fixture, its first layout's events taken.
fn fixture() -> Fixture {
    let mut f = fixture_with("scroll-snap-type: y mandatory", &HEIGHTS);
    f.events();
    f
}

fn layout_doc(doc: &mut RinchDocument) {
    doc.resolve_layout(800.0, 600.0);
}

impl Fixture {
    fn layout(&mut self) {
        layout_doc(&mut self.doc);
    }

    fn place(&self, area: Option<u64>) -> Option<usize> {
        area.map(|a| self.blocks.iter().position(|b| b.0 == a).unwrap_or(99))
    }

    /// The events queued since the last call, every one at the scroller.
    fn events(&mut self) -> Vec<Ev> {
        let scroller = self.scroller.0;
        self.doc
            .drain_snap_events()
            .into_iter()
            .map(|e| {
                assert_eq!(e.node, scroller, "an event at another node");
                (e.kind, self.place(e.areas[0]), self.place(e.areas[1]))
            })
            .collect()
    }

    fn write(&mut self, top: f64) -> Vec<Ev> {
        self.doc.set_scroll_top(self.scroller, top);
        self.events()
    }

    fn restyle(&mut self, snap: &str) {
        self.doc
            .set_attribute(self.scroller, "style", &format!("{STYLE}; {snap}"));
        self.layout();
    }
}

#[test]
fn a_containers_first_snap_fires_scrollsnapchange_alone() {
    let mut f = fixture_with("scroll-snap-type: y mandatory", &HEIGHTS);
    assert_eq!(f.events(), [(Change, None, Some(0))]);
    // Nothing more while it rests there.
    f.layout();
    assert_eq!(f.events(), []);
}

#[test]
fn a_write_to_a_new_target_fires_changing_then_change() {
    let mut f = fixture();
    assert_eq!(
        f.write(60.0),
        [(Changing, None, Some(1)), (Change, None, Some(1))]
    );
    assert_eq!(f.doc.scroll_top(f.scroller), 100.0);
}

#[test]
fn a_write_that_snaps_back_to_the_same_target_fires_nothing() {
    let mut f = fixture();
    f.write(100.0);
    // Chrome: 110 from 100 snaps back to 100, and names nothing.
    assert_eq!(f.write(110.0), []);
    assert_eq!(f.write(100.0), []);
}

#[test]
fn a_covering_area_is_named_once_however_far_it_is_scrolled_inside() {
    let mut f = fixture();
    // 500 is inside the 300 px block at 330: it rests at 430, inside it.
    assert_eq!(
        f.write(500.0),
        [(Changing, None, Some(3)), (Change, None, Some(3))]
    );
    assert_eq!(f.write(450.0), []);
}

#[test]
fn a_layout_that_takes_the_area_away_fires_both_for_the_new_one() {
    let mut f = fixture();
    f.write(250.0);
    f.doc.remove_child(f.scroller, f.blocks[2]);
    f.layout();
    // The next block moves up under the offset, which stays.
    assert_eq!(f.doc.scroll_top(f.scroller), 250.0);
    assert_eq!(
        f.events(),
        [(Changing, None, Some(3)), (Change, None, Some(3))]
    );
}

#[test]
fn a_layout_that_moves_the_area_it_rests_on_fires_nothing() {
    let mut f = fixture();
    f.write(250.0);
    f.doc.set_attribute(
        f.blocks[0],
        "style",
        "height: 150px; scroll-snap-align: start",
    );
    f.layout();
    assert_eq!(f.doc.scroll_top(f.scroller), 300.0, "followed its area");
    assert_eq!(f.events(), []);
}

#[test]
fn an_area_replaced_where_it_was_fires_both_without_a_scroll() {
    let mut f = fixture();
    f.write(100.0);
    let b2 = block(&mut f.doc, 150);
    f.doc.insert_before(f.scroller, b2, f.blocks[1]);
    f.doc.remove_child(f.scroller, f.blocks[1]);
    f.layout();
    assert_eq!(f.doc.scroll_top(f.scroller), 100.0);
    let ev = f.events();
    assert_eq!(
        ev.iter().map(|e| e.0).collect::<Vec<_>>(),
        [Changing, Change]
    );
    // The new block, not in the fixture's list.
    assert!(ev.iter().all(|e| e.2 == Some(99)), "{ev:?}");
}

#[test]
fn scroll_snap_type_none_fires_a_change_naming_nothing() {
    let mut f = fixture();
    f.write(100.0);
    f.restyle("");
    assert_eq!(f.events(), [(Change, None, None)]);
    // Turned on again: a first snap, `scrollsnapchange` alone.
    f.restyle("scroll-snap-type: y mandatory");
    assert_eq!(f.events(), [(Change, None, Some(1))]);
}

#[test]
fn a_container_that_loses_its_box_or_overflow_fires_nothing() {
    for gone in ["display: none", "overflow: visible"] {
        let mut f = fixture();
        f.write(100.0);
        f.restyle(&format!("scroll-snap-type: y mandatory; {gone}"));
        assert_eq!(f.events(), [], "{gone}");
        // Back: a first snap again.
        f.restyle("scroll-snap-type: y mandatory");
        let ev = f.events();
        assert_eq!(ev.len(), 1, "{gone}: {ev:?}");
        assert_eq!(ev[0].0, Change, "{gone}");
    }
}

#[test]
fn proximity_names_no_target_where_nothing_is_in_reach() {
    // Chrome: a 300 px port, 400 px areas at 0, 400 and 800, `proximity`.
    let mut f = fixture_with(
        "scroll-snap-type: y proximity; height: 300px",
        &[400, 400, 400],
    );
    f.events();
    // 210 is out of reach of every edge: no targets.
    let ev = f.write(210.0);
    assert_eq!(f.doc.scroll_top(f.scroller), 210.0);
    assert_eq!(ev, [(Changing, None, None), (Change, None, None)]);
    // 250 too: unchanged, so nothing.
    assert_eq!(f.write(250.0), []);
    // 380 is in reach of the area at 400.
    assert_eq!(
        f.write(380.0),
        [(Changing, None, Some(1)), (Change, None, Some(1))]
    );
}

#[test]
fn an_inline_axis_container_names_its_inline_target() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let s = doc.create_element("div");
    doc.set_attribute(
        s,
        "style",
        "display: flex; width: 300px; height: 100px; overflow: auto; \
         scroll-snap-type: x mandatory",
    );
    hear(&mut doc, s);
    doc.append_child(body, s);
    let cells: Vec<NodeId> = (0..5)
        .map(|_| {
            let c = doc.create_element("div");
            doc.set_attribute(
                c,
                "style",
                "flex: none; width: 100px; height: 100px; scroll-snap-align: start",
            );
            doc.append_child(s, c);
            c
        })
        .collect();
    layout_doc(&mut doc);
    let first = doc.drain_snap_events();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].areas, [Some(cells[0].0), None]);
    doc.set_scroll_left(s, 160.0);
    let got: Vec<_> = doc
        .drain_snap_events()
        .into_iter()
        .map(|e| (e.kind, e.areas))
        .collect();
    let c2 = Some(cells[2].0);
    assert_eq!(got, [(Changing, [c2, None]), (Change, [c2, None])]);
}

#[test]
fn a_heading_is_worked_out_only_for_an_onscrollsnapchanging_handler() {
    let mut f = fixture();
    let s = f.scroller.0;
    f.doc
        .remove_attribute(f.scroller, "data-onscrollsnapchanging");
    f.doc.snap_heading_to(s, (0.0, 250.0), (false, true));
    f.doc.set_scroll_top(f.scroller, 200.0);
    f.doc.snap_track(s);
    assert_eq!(
        f.events(),
        [(Change, None, Some(2))],
        "no heading noted, only the rest"
    );
    f.write(0.0);
    f.doc
        .set_attribute(f.scroller, "data-onscrollsnapchanging", "1");
    f.doc.snap_heading_to(s, (0.0, 250.0), (false, true));
    assert_eq!(f.events(), [(Changing, None, Some(2))]);
    // The same heading again: nothing.
    f.doc.snap_heading_to(s, (0.0, 250.0), (false, true));
    assert_eq!(f.events(), []);
    // A target between positions is headed for the snap it rests on.
    f.doc.snap_heading_to(s, (0.0, 140.0), (false, true));
    assert_eq!(f.events(), [(Changing, None, Some(1))]);
    // Resting where it is headed: the change alone.
    assert_eq!(f.write(100.0), [(Change, None, Some(1))]);
}

#[test]
fn a_container_with_no_handler_queues_nothing() {
    let mut f = fixture();
    for attribute in ["data-onscrollsnapchange", "data-onscrollsnapchanging"] {
        f.doc.remove_attribute(f.scroller, attribute);
    }
    f.write(60.0);
    f.doc.set_scroll_top(f.scroller, 500.0);
    f.layout();
    assert_eq!(f.events(), []);
    // Its record went on following meanwhile: handlers added now hear only
    // what changes from where it rests (the area at 330).
    hear(&mut f.doc, f.scroller);
    f.layout();
    assert_eq!(f.write(450.0), [], "it rests on that covering area already");
    assert_eq!(
        f.write(100.0),
        [(Changing, None, Some(1)), (Change, None, Some(1))]
    );
}

#[test]
fn a_container_whose_ancestor_loses_its_box_starts_afresh() {
    let mut f = fixture();
    f.write(100.0);
    let body = f.doc.body();
    let wrapper = f.doc.create_element("div");
    f.doc.append_child(body, wrapper);
    f.doc.append_child(wrapper, f.scroller);
    f.layout();
    f.events();
    f.doc.set_attribute(wrapper, "style", "display: none");
    f.layout();
    assert_eq!(f.events(), []);
    f.doc.set_attribute(wrapper, "style", "");
    f.layout();
    let ev = f.events();
    assert_eq!(ev.len(), 1, "{ev:?}");
    assert_eq!(ev[0].0, Change, "a first snap: the change alone");
}

#[test]
fn a_document_with_no_snap_container_queues_nothing() {
    let mut f = fixture_with("", &HEIGHTS);
    f.doc.set_scroll_top(f.scroller, 60.0);
    f.layout();
    assert!(f.doc.drain_snap_events().is_empty());
}

//! `onscrollsnapchanging` / `onscrollsnapchange` on the desktop (#3694,
//! `docs/design/scroll-snap.md` §5), against what Chrome 159 fires on the
//! shared fixture (`scroll_snap_fixture`: areas at 0, 100, 250, 330, 630,
//! 750 and 850): a programmatic write fires `changing`, `scroll`, `change`
//! in that order; a gesture whose target is chosen up front (a notch, a key,
//! a smooth write) names it in `changing` as it starts; a pixel wheel names
//! where it would settle as it goes; and `change` comes as it rests.

use super::scroll_snap_fixture::*;
use super::*;
use rinch_core::dom::{DomContent, DomScroll, NodeId, ScrollBehavior};
use rinch_core::events::{
    ScrollCallback, SnapCallback, register_scroll_handler, register_snap_handler,
};
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

/// The `(block, inline)` targets each event named.
type Targets = Rc<RefCell<Vec<(Option<NodeId>, Option<NodeId>)>>>;

/// The fixture's blocks by id, for naming targets.
fn name(f: &Fixture, node: Option<NodeId>) -> String {
    let Some(node) = node else {
        return "-".into();
    };
    (0..HEIGHTS.len())
        .find(|i| by_id(&f.app, &format!("i{i}")) == node.0)
        .map_or_else(|| format!("#{}", node.0), |i| format!("i{i}"))
}

/// `onscrollsnapchanging`, `onscrollsnapchange` and `onscroll` handlers on
/// the scroller, writing what they hear to the log.
fn listen(f: &mut Fixture) -> Log {
    let log: Log = Rc::default();
    let blocks: Vec<u64> = (0..HEIGHTS.len())
        .map(|i| by_id(&f.app, &format!("i{i}")))
        .collect();
    let label = move |n: Option<NodeId>| {
        n.map_or_else(
            || "-".to_string(),
            |n| {
                blocks
                    .iter()
                    .position(|b| *b == n.0)
                    .map_or_else(|| format!("#{}", n.0), |i| format!("i{i}"))
            },
        )
    };
    let mut ids = Vec::new();
    for kind in ["changing", "change"] {
        let (log, label) = (log.clone(), label.clone());
        let id = register_snap_handler(SnapCallback::new(move |e| {
            assert_eq!(
                e.snap_target_inline, None,
                "a y container names no inline area"
            );
            log.borrow_mut()
                .push(format!("{kind} {}", label(e.snap_target_block)));
        }));
        ids.push((format!("data-onscrollsnap{kind}"), id));
    }
    let scroll_log = log.clone();
    let id = register_scroll_handler(ScrollCallback::new(move |_| {
        scroll_log.borrow_mut().push("scroll".into());
    }));
    ids.push(("data-onscroll".into(), id));
    {
        let mut d = f.app.doc.as_ref().unwrap().borrow_mut();
        for (attribute, id) in ids {
            d.set_attribute(NodeId(f.scroller), &attribute, &id.0.to_string());
        }
    }
    f.frame();
    log.borrow_mut().clear();
    log
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// The log's entries with the `scroll`s left out.
fn snaps(log: &Log) -> Vec<String> {
    take(log).into_iter().filter(|e| e != "scroll").collect()
}

#[test]
fn a_write_fires_changing_then_scroll_then_change() {
    let mut f = mandatory();
    let log = listen(&mut f);
    f.set_top(60.0);
    assert_eq!(take(&log), ["changing i1", "scroll", "change i1"]);
    // 110 snaps back to 100: the same target, no event at all.
    f.set_top(110.0);
    assert_eq!(take(&log), Vec::<String>::new());
}

#[test]
fn a_notch_names_its_target_as_it_starts_and_changes_at_the_end() {
    let mut f = mandatory();
    let log = listen(&mut f);
    f.lines(1.0);
    f.frame();
    // At the notch, before the glide's first `onscroll`.
    let seen = take(&log);
    assert_eq!(
        seen.first().map(String::as_str),
        Some("changing i1"),
        "{seen:?}"
    );
    assert!(seen.iter().skip(1).all(|e| e == "scroll"), "{seen:?}");
    assert_eq!(f.settle(), 100.0);
    assert_eq!(snaps(&log), ["change i1"]);
}

#[test]
fn a_key_names_its_target_as_it_starts() {
    for (key, want) in [
        (KeyCode::ArrowDown, "i1"),
        (KeyCode::PageDown, "i1"),
        // Chrome: `End` names i5, the area at 750 (the end of the range).
        (KeyCode::End, "i5"),
    ] {
        let mut f = mandatory();
        f.click_inside();
        let log = listen(&mut f);
        f.key(key);
        f.frame();
        assert_eq!(snaps(&log), [format!("changing {want}")], "{key:?}");
        f.settle();
        assert_eq!(snaps(&log), [format!("change {want}")], "{key:?}");
    }
}

#[test]
fn a_pixel_wheel_names_where_it_would_settle_as_it_goes() {
    let mut f = mandatory();
    let log = listen(&mut f);
    // Chrome: at 79 the snap from there is 100, at 198 it is 250.
    f.pixels(79.0);
    f.frame();
    assert_eq!(snaps(&log), ["changing i1"]);
    f.pixels(20.0);
    f.frame();
    assert_eq!(
        snaps(&log),
        Vec::<String>::new(),
        "headed for the same area"
    );
    f.pixels(99.0);
    f.frame();
    assert_eq!(snaps(&log), ["changing i2"]);
    assert_eq!(f.settle(), 250.0);
    assert_eq!(snaps(&log), ["change i2"]);
}

#[test]
fn a_pixel_wheel_there_and_back_fires_no_change() {
    let mut f = mandatory();
    f.set_top(100.0);
    let log = listen(&mut f);
    f.pixels(80.0);
    f.frame();
    assert_eq!(snaps(&log), ["changing i2"]);
    f.pixels(-80.0);
    f.frame();
    assert_eq!(snaps(&log), ["changing i1"]);
    assert_eq!(f.settle(), 100.0);
    assert_eq!(snaps(&log), Vec::<String>::new(), "it rests where it was");
}

#[test]
fn a_smooth_write_names_its_target_as_it_starts() {
    let mut f = mount("scroll-snap-type: y mandatory", "");
    let log = listen(&mut f);
    f.app.doc.as_ref().unwrap().borrow_mut().scroll_to_with(
        NodeId(f.scroller),
        None,
        Some(240.0),
        ScrollBehavior::Smooth,
    );
    f.frame();
    // Before the glide's first `onscroll`, as in Chrome.
    let seen = take(&log);
    assert_eq!(
        seen.first().map(String::as_str),
        Some("changing i2"),
        "{seen:?}"
    );
    assert!(seen.iter().skip(1).all(|e| e == "scroll"), "{seen:?}");
    assert_eq!(f.settle(), 250.0);
    assert_eq!(snaps(&log), ["change i2"]);
}

#[test]
fn the_events_name_the_areas_as_rinch_nodes() {
    let mut f = mandatory();
    let seen: Targets = Rc::default();
    let s = seen.clone();
    let id = register_snap_handler(SnapCallback::new(move |e| {
        s.borrow_mut()
            .push((e.snap_target_block, e.snap_target_inline));
    }));
    f.app.doc.as_ref().unwrap().borrow_mut().set_attribute(
        NodeId(f.scroller),
        "data-onscrollsnapchange",
        &id.0.to_string(),
    );
    f.frame();
    f.set_top(330.0);
    let i3 = NodeId(by_id(&f.app, "i3"));
    assert_eq!(*seen.borrow(), [(Some(i3), None)]);
    assert_eq!(name(&f, Some(i3)), "i3");
}

#[test]
fn a_glide_ticking_with_no_layout_between_still_names_its_target_first() {
    // A window that is not drawn (hidden, occluded) runs the glide's ticks
    // with no redraw between them. `onscrollsnapchanging` still comes before
    // the first `onscroll`: a queued snap event is owed work
    // (`has_owed_scroll`), so the turn's own layout fires it, and a glide's
    // first tick only starts it.
    let mut f = mandatory();
    let log = listen(&mut f);
    f.lines(1.0);
    for _ in 0..5 {
        f.app
            .doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .advance_animation_clock_ms(FRAME_MS);
        f.app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    }
    let seen = take(&log);
    assert!(
        seen.contains(&"scroll".to_string()),
        "the glide moved: {seen:?}"
    );
    assert_eq!(
        seen.first().map(String::as_str),
        Some("changing i1"),
        "{seen:?}"
    );
}

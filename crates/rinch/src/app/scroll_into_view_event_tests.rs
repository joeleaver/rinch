//! A scroll into view fires `onscroll` at each scroller it moves, once, as a
//! browser's `scrollIntoView` fires `scroll` (review of #3209: a windowed
//! `Tree` brought its cursor row into view on focus and never heard that it
//! had scrolled). A reveal that moves nothing fires nothing, and the page
//! scroller, moved too, hears its own. The `scrollTop` write's half is in
//! rinch-dom's `programmatic_scroll_event_tests.rs`.
use super::*;
use std::cell::{Cell, RefCell};

use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

const VP: (f32, f32) = (800.0, 600.0);

/// The scroll events heard, as `(which, scroll_top)`.
type Heard = Rc<RefCell<Vec<(&'static str, f64)>>>;

fn listen(heard: &Heard, which: &'static str) -> String {
    let heard = heard.clone();
    let id = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
        heard.borrow_mut().push((which, ev.scroll_top));
    }));
    id.0.to_string()
}

struct Fixture {
    app: RinchApp,
    target: u64,
    heard: Heard,
}

/// A 100px scroller holding 400px of padding and then a 30px target, in a
/// page 3,000px tall that scrolls too (`<body>`), both listening.
fn fixture() -> Fixture {
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let target = Rc::new(Cell::new(0u64));
    let (h, t) = (heard.clone(), target.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 3000px");
        let pad_above = scope.create_element("div");
        pad_above.set_attribute("style", "height: 1000px");
        root.append_child(&pad_above);
        let inner = scope.create_element("div");
        inner.set_attribute("style", "width: 300px; height: 100px; overflow: auto");
        inner.set_attribute("data-onscroll", &listen(&h, "inner"));
        let pad = scope.create_element("div");
        pad.set_attribute("style", "height: 400px");
        let target = scope.create_element("div");
        target.set_attribute("style", "width: 40px; height: 30px");
        inner.append_child(&pad);
        inner.append_child(&target);
        root.append_child(&inner);
        t.set(target.node_id().0);
        scope
            .body_handle()
            .set_attribute("data-onscroll", &listen(&h, "page"));
        root
    });
    app.mount_component(VP.0, VP.1);
    app.resolve_and_repaint(VP.0, VP.1);
    heard.borrow_mut().clear();
    Fixture {
        app,
        target: target.get(),
        heard,
    }
}

fn reveal(f: &mut Fixture) {
    {
        let doc = f.app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.request_scroll_into_view(rinch_core::dom::NodeId(f.target));
    }
    f.app.resolve_and_repaint(VP.0, VP.1);
}

#[test]
fn a_scroll_into_view_fires_onscroll_once_at_each_scroller_it_moves() {
    let mut f = fixture();
    reveal(&mut f);
    let heard = f.heard.borrow().clone();
    // The inner scroller brings the target's bottom to its bottom (430 -
    // 100), and the page brings the scroller into its view.
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard.contains(&("inner", 330.0)), "{heard:?}");
    assert!(
        heard.iter().any(|&(w, top)| w == "page" && top > 0.0),
        "{heard:?}"
    );
    // The frame after fires nothing more.
    f.app.resolve_and_repaint(VP.0, VP.1);
    assert_eq!(f.heard.borrow().len(), 2);
}

#[test]
fn a_scroll_into_view_that_moves_nothing_fires_nothing() {
    let mut f = fixture();
    reveal(&mut f);
    f.heard.borrow_mut().clear();
    // In view already, in both scrollers.
    reveal(&mut f);
    assert!(f.heard.borrow().is_empty(), "{:?}", f.heard.borrow());
}

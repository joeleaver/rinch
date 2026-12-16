//! `onscrollsnapchange` / `onscrollsnapchanging` in the browser (#3694): the
//! browser snaps and fires `scrollsnapchange` / `scrollsnapchanging` itself,
//! and rinch-web hands each to the container's handler with the event's
//! targets as rinch nodes, the twin of desktop's
//! `rinch/src/app/tests/scroll_snap_events_tests.rs`.
//!
//! Positive control: a listener of the test's own counts the browser's
//! events. Chrome 159 fires both; Firefox 160 has neither (no
//! `onscrollsnapchange` on `window`), so there no handler runs either. The
//! targets' mapping is checked in both with synthetic events.

use crate::engine::is_gecko;
use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::dom::NodeId;
use rinch_core::element::ThemeProviderProps;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

async fn next_frame() {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        web_sys::window()
            .unwrap()
            .request_animation_frame(resolve.unchecked_ref())
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// A `kind` event naming `block` and `inline`, as the browser's
/// `SnapEvent` does, for the engines whose own cannot be relied on here.
fn snap_event(
    kind: &str,
    block: Option<&web_sys::Node>,
    inline: Option<&web_sys::Element>,
) -> web_sys::Event {
    let event = web_sys::Event::new(kind).unwrap();
    let null = wasm_bindgen::JsValue::NULL;
    for (field, value) in [
        ("snapTargetBlock", block.map_or(null.clone(), |n| n.into())),
        ("snapTargetInline", inline.map_or(null, |n| n.into())),
    ] {
        let desc = js_sys::Object::new();
        js_sys::Reflect::set(&desc, &"value".into(), &value).unwrap();
        js_sys::Object::define_property(&event, &field.into(), &desc);
    }
    event
}

type Heard = Rc<RefCell<Vec<(&'static str, Option<NodeId>, Option<NodeId>)>>>;

#[page_test]
async fn the_browsers_snap_events_reach_the_containers_handlers() {
    let supported = js_sys::Reflect::has(&web_sys::window().unwrap(), &"onscrollsnapchange".into())
        .unwrap_or(false);
    assert_eq!(supported, !is_gecko(), "the engine's answer changed");

    let heard: Heard = Rc::default();
    let blocks: Rc<RefCell<Vec<NodeHandle>>> = Rc::default();
    let (a, b, bl) = (heard.clone(), heard.clone(), blocks.clone());
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |__scope| {
        let node = rsx! {
            div {
                id: "snap-3694",
                style: "width: 300px; height: 200px; overflow: auto; scroll-snap-type: y mandatory",
                onscrollsnapchange: move |e: SnapEvent| {
                    a.borrow_mut().push(("change", e.snap_target_block, e.snap_target_inline))
                },
                onscrollsnapchanging: move |e: SnapEvent| {
                    b.borrow_mut().push(("changing", e.snap_target_block, e.snap_target_inline))
                },
                div { style: "height: 100px; scroll-snap-align: start" }
                div { style: "height: 150px; scroll-snap-align: start" }
                div { style: "height: 400px; scroll-snap-align: start" }
            }
        };
        *bl.borrow_mut() = node.children();
        node
    });
    let el = document().get_element_by_id("snap-3694").unwrap();
    let native = Rc::new(RefCell::new(0));
    let n = native.clone();
    let count = Closure::<dyn Fn(web_sys::Event)>::new(move |_| *n.borrow_mut() += 1);
    for name in ["scrollsnapchange", "scrollsnapchanging"] {
        el.add_event_listener_with_callback(name, count.as_ref().unchecked_ref())
            .unwrap();
    }
    // Chrome reports the container's first snap late (with the first
    // scroll's events) and, driven by chromedriver, leaves out the final
    // `scrollsnapchange` that a page it shows fires after `scrollend` (Chrome
    // 159 through Playwright: changing, scroll, change, scrollend). So the
    // real events are checked through `scrollsnapchanging`, and both kinds by
    // the synthetic events below.
    el.set_scroll_top(60);
    let second = Some(blocks.borrow()[1].node_id());
    let changing = ("changing", second, None);
    for _ in 0..120 {
        if heard.borrow().contains(&changing) {
            break;
        }
        next_frame().await;
    }
    if supported {
        assert_eq!(
            heard.borrow().len(),
            *native.borrow(),
            "every browser event reached its handler: {:?}",
            heard.borrow()
        );
        assert!(heard.borrow().contains(&changing), "{:?}", heard.borrow());
    } else {
        assert_eq!(*native.borrow(), 0);
        assert!(heard.borrow().is_empty());
    }
    heard.borrow_mut().clear();

    // Each kind, at the element, with an inline target too and one that is
    // a text node inside a block (named by that block).
    let inner = document().create_text_node("t");
    el.first_element_child()
        .unwrap()
        .next_element_sibling()
        .unwrap()
        .next_element_sibling()
        .unwrap()
        .append_child(&inner)
        .unwrap();
    let third = Some(blocks.borrow()[2].node_id());
    for kind in ["scrollsnapchanging", "scrollsnapchange"] {
        let event = snap_event(kind, Some(&inner), el.first_element_child().as_ref());
        el.dispatch_event(&event).unwrap();
    }
    let first = Some(blocks.borrow()[0].node_id());
    assert_eq!(
        *heard.borrow(),
        [("changing", third, first), ("change", third, first)]
    );
    heard.borrow_mut().clear();

    // The viewport's fire at the `document`: `<body>`'s handler hears them.
    let h = heard.clone();
    let id = rinch_core::events::register_snap_handler(rinch_core::events::SnapCallback::new(
        move |e: SnapEvent| h.borrow_mut().push(("page", e.snap_target_block, None)),
    ));
    let body = document().body().unwrap();
    body.set_attribute("data-onscrollsnapchange", &id.0.to_string())
        .unwrap();
    let event = snap_event("scrollsnapchange", Some(&el), None);
    document().dispatch_event(&event).unwrap();
    body.remove_attribute("data-onscrollsnapchange").unwrap();
    rinch_core::events::unregister_handler(id);
    // The scroller itself is no rinch node of this test's blocks: it names
    // the nearest node rinch made, the scroller.
    let heard_page = heard.borrow().clone();
    assert_eq!(heard_page.len(), 1, "{heard_page:?}");
    assert_eq!(heard_page[0].0, "page");
    assert!(heard_page[0].1.is_some(), "the scroller is a rinch node");
    for name in ["scrollsnapchange", "scrollsnapchanging"] {
        el.remove_event_listener_with_callback(name, count.as_ref().unchecked_ref())
            .unwrap();
    }
    root.unmount();
    host.remove();
}

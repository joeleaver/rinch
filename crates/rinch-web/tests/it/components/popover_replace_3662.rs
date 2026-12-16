//! Issue #3662 in a real browser: an open `Popover` follows what changes
//! under it. Its content grows past the room below its trigger and it flips
//! above, reporting the new side through `on_position_change`; the trigger's
//! card moves to the window's bottom and the dropdown flips with it. `NodeHandle::viewport_signal`
//! starts at the browser's own viewport size. Twin of
//! `rinch/src/app/tests/popover_replace_3662_tests.rs`.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- components::popover_replace_3662::
//! ```

use crate::page_frame::page_test;
use rinch::components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Signal, ValueCallback};
use rinch_web::RootHandle;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

const HOST_ATTR: &str = "data-test-host-3662";

thread_local! {
    static PREVIOUS: RefCell<Option<RootHandle>> = const { RefCell::new(None) };
}

fn bdoc() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

async fn frames(n: usize) {
    for _ in 0..n {
        let promise = js_sys::Promise::new(&mut |resolve, _reject| {
            web_sys::window()
                .unwrap()
                .request_animation_frame(resolve.unchecked_ref())
                .unwrap();
        });
        wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
    }
}

fn mount(
    build: impl Fn(&mut rinch_core::dom::RenderScope) -> rinch_core::dom::NodeHandle + 'static,
) {
    let doc = bdoc();
    PREVIOUS.with(|p| {
        if let Some(h) = p.borrow_mut().take() {
            h.unmount();
        }
    });
    while let Ok(Some(el)) = doc.query_selector(&format!("[{HOST_ATTR}]")) {
        el.remove();
    }
    let host = doc.create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "true").unwrap();
    doc.body().unwrap().append_child(&host).unwrap();
    let handle = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
    PREVIOUS.with(|p| *p.borrow_mut() = Some(handle));
}

fn one(selector: &str) -> web_sys::HtmlElement {
    bdoc()
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("nothing matches `{selector}`"))
        .dyn_into()
        .unwrap()
}

fn viewport() -> (f64, f64) {
    let el = bdoc().document_element().unwrap();
    (el.client_width() as f64, el.client_height() as f64)
}

/// A 40x20 trigger in a fixed card at `top` px, its popover's dropdown one
/// `#body` box (200 wide, as tall as `body_h` says), opened by `open`; the
/// side changes it reported.
fn build(top: f64, open: Signal<bool>, body_h: Signal<u32>) -> Rc<RefCell<Vec<String>>> {
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = changes.clone();
    mount(move |scope| {
        let trigger = scope.create_element("div");
        trigger.set_attribute("style", "width: 40px; height: 20px;");
        let body = scope.create_element("div");
        body.set_attribute("id", "body-3662");
        let b = body.clone();
        rinch_core::reactive::Effect::new(move || {
            b.set_attribute(
                "style",
                &format!("width: 200px; height: {}px;", body_h.get()),
            );
        });
        let t = PopoverTarget.render(scope, &[trigger]);
        let d = PopoverDropdown.render(scope, &[body]);
        let sink = sink.clone();
        let comp = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            on_position_change: Some(ValueCallback::new(move |s: String| {
                sink.borrow_mut().push(s)
            })),
            ..Default::default()
        }
        .render(scope, &[t, d]);
        comp.set_attribute("data-probe", "root");
        let card = scope.create_element("div");
        card.set_attribute("id", "card-3662");
        card.set_attribute(
            "style",
            &format!("position: fixed; left: 40px; top: {top}px; line-height: 0;"),
        );
        card.append_child(&comp);
        card
    });
    changes
}

fn panel() -> web_sys::DomRect {
    one("[data-probe=root] .rinch-popover__dropdown").get_bounding_client_rect()
}

fn trigger() -> web_sys::DomRect {
    one("[data-probe=root]").get_bounding_client_rect()
}

/// Content that grows past the room below while open flips it above, and
/// the flip is reported. Before #3662 the dropdown kept the side it was
/// placed on at open and ran past the window's bottom edge.
#[page_test]
async fn content_that_grows_while_open_flips_it_above() {
    let (_, vh) = viewport();
    // 84px of room below (less the 20px trigger, the 8px offset and the
    // 8px edge space), all of the rest above.
    let top = vh - 120.0;
    let (open, body_h) = (Signal::new(false), Signal::new(20));
    let changes = build(top, open, body_h);
    open.set(true);
    frames(2).await;
    let p = panel();
    assert!(
        p.y() > trigger().bottom(),
        "opens below: panel top {}, trigger bottom {}",
        p.y(),
        trigger().bottom()
    );
    assert!(
        changes.borrow().is_empty(),
        "opening at its side reports nothing"
    );
    let tall = 150;
    body_h.set(tall);
    frames(4).await;
    let p = panel();
    assert!(
        p.height() > 84.0 && p.height() < top - 16.0,
        "premise: it fits above, not below ({}px, viewport height {vh})",
        p.height()
    );
    assert!(
        (p.bottom() - (trigger().y() - 8.0)).abs() < 0.6,
        "flipped above: panel bottom {}, trigger top {}",
        p.bottom(),
        trigger().y()
    );
    assert_eq!(*changes.borrow(), vec!["top".to_string()]);
}

/// The card moving while open, to where its dropdown no longer fits below,
/// flips the dropdown above: it was placed again from where the card went.
#[page_test]
async fn a_card_that_moves_to_the_bottom_flips_its_open_dropdown() {
    let (_, vh) = viewport();
    let (open, body_h) = (Signal::new(false), Signal::new(100));
    let changes = build(40.0, open, body_h);
    open.set(true);
    frames(2).await;
    assert!(panel().y() > trigger().bottom(), "premise: opens below");
    let to = vh - 60.0;
    one("#card-3662")
        .style()
        .set_property("top", &format!("{to}px"))
        .unwrap();
    frames(4).await;
    assert!((trigger().y() - to).abs() < 0.6, "premise: the card moved");
    let p = panel();
    assert!(
        (p.bottom() - (trigger().y() - 8.0)).abs() < 0.6,
        "flipped above: panel bottom {}, trigger top {}",
        p.bottom(),
        trigger().y()
    );
    assert_eq!(*changes.borrow(), vec!["top".to_string()]);
}

/// `viewport_signal` starts at the browser's viewport, not at zero.
#[page_test]
fn the_viewport_signal_starts_at_the_viewport() {
    let seen: Rc<RefCell<Option<(f32, f32)>>> = Rc::new(RefCell::new(None));
    let sink = seen.clone();
    mount(move |scope| {
        let el = scope.create_element("div");
        *sink.borrow_mut() = Some(el.viewport_signal().get());
        el
    });
    let (vw, vh) = viewport();
    assert!(vw > 0.0 && vh > 0.0, "premise: the page has a viewport");
    assert_eq!(*seen.borrow(), Some((vw as f32, vh as f32)));
}

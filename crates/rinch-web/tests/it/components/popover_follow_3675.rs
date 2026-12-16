//! Issue #3675 in a real browser: an open `Popover` follows what #3662's
//! follow-up missed. Content that only gets wider, at the same height, is
//! measured again (its pinned width hid it from the dropdown's box); and a
//! page scrollbar appearing, which changes the viewport and fires no window
//! `resize`, places it again. The scrollbar is switched by CSSOM rules,
//! which make no DOM mutation either: nothing else would wake the refresh.
//! Desktop's scrollbars are overlays and take no room; the width half's twin
//! is `rinch/src/app/tests/popover_replace_3662_tests.rs`.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- components::popover_follow_3675::
//! ```

use crate::page_frame::page_test;
use rinch::components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Signal};
use rinch_web::RootHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;

/// A `(width, height)`.
type Size = (f32, f32);

const HOST_ATTR: &str = "data-test-host-3675";

thread_local! {
    static PREVIOUS: RefCell<Option<RootHandle>> = const { RefCell::new(None) };
}

pub(super) fn bdoc() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

pub(super) async fn frames(n: usize) {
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

pub(super) fn mount(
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

pub(super) fn one(selector: &str) -> web_sys::HtmlElement {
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

/// A `<style>` sheet whose one rule sets the page's scrollbars, changed
/// through CSSOM only (`insertRule`, which makes no mutation record);
/// removed on drop.
struct PageBars(web_sys::Element);

impl PageBars {
    /// No page scrollbar.
    fn new() -> Self {
        let el = bdoc().create_element("style").unwrap();
        bdoc().head().unwrap().append_child(&el).unwrap();
        let bars = Self(el);
        bars.set("overflow: hidden");
        bars
    }

    /// The root's overflow, as `declarations`, written as a CSSOM rule.
    fn set(&self, declarations: &str) {
        // web-sys's CSSOM types are not among the crate's features.
        let write = js_sys::Function::new_with_args(
            "el, rule",
            "const s = el.sheet; while (s.cssRules.length) s.deleteRule(0); s.insertRule(rule);",
        );
        let rule = format!("html {{ {declarations} !important; }}");
        write
            .call2(&wasm_bindgen::JsValue::NULL, &self.0, &rule.into())
            .unwrap();
    }
}

impl Drop for PageBars {
    fn drop(&mut self) {
        self.0.remove();
    }
}

/// A 40x20 trigger in a fixed card at (`left`, 40), its popover's dropdown
/// one `#body-3675` box sized by the signals, opened by `open`.
fn build(left: f64, open: Signal<bool>, body_w: Signal<u32>) {
    mount(move |scope| {
        let trigger = scope.create_element("div");
        trigger.set_attribute("style", "width: 40px; height: 20px;");
        let body = scope.create_element("div");
        body.set_attribute("id", "body-3675");
        let b = body.clone();
        rinch_core::reactive::Effect::new(move || {
            b.set_attribute(
                "style",
                &format!("width: {}px; height: 40px;", body_w.get()),
            );
        });
        let t = PopoverTarget.render(scope, &[trigger]);
        let d = PopoverDropdown.render(scope, &[body]);
        let comp = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            position: "bottom-start".into(),
            ..Default::default()
        }
        .render(scope, &[t, d]);
        comp.set_attribute("data-probe", "root");
        let card = scope.create_element("div");
        card.set_attribute(
            "style",
            &format!("position: fixed; left: {left}px; top: 40px; line-height: 0;"),
        );
        card.append_child(&comp);
        card
    });
}

fn panel() -> web_sys::DomRect {
    one("[data-probe=root] .rinch-popover__dropdown").get_bounding_client_rect()
}

/// **Fails before #3675:** content that only got wider overflowed the width
/// pinned at open, as nothing in the dropdown's box changed. It is measured
/// again at the new width.
#[page_test]
async fn content_that_only_widens_while_open_is_measured_again() {
    let (open, body_w) = (Signal::new(false), Signal::new(200));
    build(40.0, open, body_w);
    open.set(true);
    frames(2).await;
    let p0 = panel();
    assert!(
        p0.width() < 300.0,
        "premise: opens narrower ({})",
        p0.width()
    );
    body_w.set(360);
    frames(4).await;
    let p = panel();
    assert_eq!(p.height(), p0.height(), "premise: the same height");
    assert!(
        p.width() >= 360.0,
        "measured again: {} -> {}",
        p0.width(),
        p.width()
    );
    let body = one("#body-3675").get_bounding_client_rect();
    assert!(
        body.right() <= p.right() + 0.5,
        "the content is inside it: {} against {}",
        body.right(),
        p.right()
    );
}

/// **Fails before #3675:** a page scrollbar appearing narrows the viewport
/// and fires no window `resize`, so a dropdown shifted to stay 8px from the
/// right edge was left under the scrollbar. It is placed again against the
/// narrower viewport, and again when the scrollbar goes.
#[page_test]
async fn a_page_scrollbar_that_appears_places_it_again() {
    let bars = PageBars::new();
    frames(1).await;
    let (vw, _) = viewport();
    let (open, body_w) = (Signal::new(false), Signal::new(200));
    // A trigger 60px from the right edge: the 200px dropdown is shifted.
    build(vw - 60.0, open, body_w);
    open.set(true);
    frames(2).await;
    assert!(
        (panel().right() - (vw - 8.0)).abs() < 0.6,
        "premise: shifted to 8px from the edge ({} in {vw})",
        panel().right()
    );
    bars.set("overflow-y: scroll");
    frames(4).await;
    let (narrow, _) = viewport();
    assert!(
        narrow < vw,
        "premise: the engine's scrollbar takes room ({narrow} in {vw})"
    );
    assert!(
        (panel().right() - (narrow - 8.0)).abs() < 0.6,
        "placed again, 8px from the scrollbar: {} in {narrow}",
        panel().right()
    );
    bars.set("overflow: hidden");
    frames(4).await;
    assert_eq!(viewport().0, vw, "premise: the scrollbar went");
    assert!(
        (panel().right() - (vw - 8.0)).abs() < 0.6,
        "and back: {} in {vw}",
        panel().right()
    );
}

/// **Fails before #3675:** `viewport_signal` follows a horizontal page
/// scrollbar too, which changes `clientHeight` alone.
#[page_test]
async fn the_viewport_signal_follows_a_horizontal_page_scrollbar() {
    let bars = PageBars::new();
    frames(1).await;
    let seen: Rc<Cell<Option<Signal<Size>>>> = Rc::new(Cell::new(None));
    let sink = seen.clone();
    mount(move |scope| {
        let el = scope.create_element("div");
        sink.set(Some(el.viewport_signal()));
        el
    });
    let signal = seen.get().unwrap();
    // The mount's own refresh is done before the scrollbar comes.
    frames(2).await;
    let (_, vh) = viewport();
    assert_eq!(signal.get().1, vh as f32, "premise: starts at the viewport");
    bars.set("overflow-x: scroll");
    frames(4).await;
    let (_, short) = viewport();
    assert!(
        short < vh,
        "premise: the engine's scrollbar takes room ({short} in {vh})"
    );
    assert_eq!(signal.get().1, short as f32, "the signal follows it");
}

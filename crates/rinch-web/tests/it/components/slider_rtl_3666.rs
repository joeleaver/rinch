//! A right-to-left `Slider` on the web (#3666): rinch-web answers the
//! slider's computed direction from `getComputedStyle`, so in a `dir="rtl"`
//! host the slider is drawn from the right before any input, and ArrowRight
//! steps it down. In every engine CI runs; the trusted-key version (a real Tab
//! onto the slider, the page's scroll) is Chrome's `slider_real_keys_3667.rs`.
//!
//! Mounted through `rinch_web::mount_into`, which keeps the component's
//! effects alive.

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use std::cell::RefCell;
use wasm_bindgen::JsCast;

const HOST_ATTR: &str = "data-test-host-3666";

thread_local! {
    static PREVIOUS: RefCell<Option<RootHandle>> = const { RefCell::new(None) };
}

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

async fn sleep(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(p).await.unwrap();
}

/// A 200 px controlled `Slider` (0..100 at `start`) in a host with `dir`.
fn mount(dir: &str, start: f64) -> Signal<f64> {
    PREVIOUS.with(|p| {
        if let Some(h) = p.borrow_mut().take() {
            h.unmount();
        }
    });
    while let Ok(Some(el)) = document().query_selector(&format!("[{HOST_ATTR}]")) {
        el.remove();
    }
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "").unwrap();
    host.set_attribute("dir", dir).unwrap();
    host.set_attribute("style", "width: 200px; margin: 40px")
        .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let value = Signal::new(start);
    let handle = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
        Slider {
            value_signal: Some(value),
            onchange: Some(ValueCallback::new(move |v| value.set(v))),
            ..Default::default()
        }
        .render(scope, &[])
    });
    PREVIOUS.with(|p| *p.borrow_mut() = Some(handle));
    value
}

fn one(selector: &str) -> web_sys::Element {
    document()
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("nothing matches `{selector}`"))
}

/// Where the thumb's centre is drawn, as a fraction of the slider's width
/// from its left edge.
fn thumb_at() -> f64 {
    let s = one(".rinch-slider").get_bounding_client_rect();
    let t = one(".rinch-slider__thumb").get_bounding_client_rect();
    (t.left() + t.width() / 2.0 - s.left()) / s.width()
}

fn keydown(el: &web_sys::Element, key: &str) -> web_sys::KeyboardEvent {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
    ev
}

#[page_test]
async fn a_right_to_left_slider_is_drawn_and_keyed_from_the_right() {
    let value = mount("rtl", 25.0);
    // The direction is read when the anchor's on-screen box first arrives.
    sleep(100).await;
    let at = thumb_at();
    assert!((at - 0.75).abs() < 0.01, "drawn at {at} of the width");
    let slider = one(".rinch-slider");
    slider
        .dyn_ref::<web_sys::HtmlElement>()
        .unwrap()
        .focus()
        .unwrap();
    assert_eq!(document().active_element().as_ref(), Some(&slider));
    let ev = keydown(&slider, "ArrowRight");
    assert!(ev.default_prevented(), "taken, so the page does not scroll");
    assert_eq!(value.get(), 24.0, "Right steps down");
    keydown(&slider, "ArrowLeft");
    keydown(&slider, "ArrowLeft");
    assert_eq!(value.get(), 26.0, "Left steps up");
    let at = thumb_at();
    assert!((at - 0.74).abs() < 0.01, "drawn at {at} of the width");
}

/// The control: left to right, the same slider is drawn from the left and
/// ArrowRight steps it up.
#[page_test]
async fn a_left_to_right_slider_is_drawn_and_keyed_from_the_left() {
    let value = mount("ltr", 25.0);
    sleep(100).await;
    let at = thumb_at();
    assert!((at - 0.25).abs() < 0.01, "drawn at {at} of the width");
    let slider = one(".rinch-slider");
    slider
        .dyn_ref::<web_sys::HtmlElement>()
        .unwrap()
        .focus()
        .unwrap();
    keydown(&slider, "ArrowRight");
    assert_eq!(value.get(), 26.0);
}

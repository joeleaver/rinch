//! A right-to-left `Slider` on the web (#3666): rinch-web answers the
//! slider's computed direction from `getComputedStyle`, so in a `dir="rtl"`
//! host the slider is drawn from the right before any input, and ArrowRight
//! steps it down, and a flip of the host's direction that moves nothing on
//! screen is drawn without waiting for an input (#3735). In every engine CI
//! runs; the trusted-key version (a real Tab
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

/// A `width` px controlled `Slider` (0..100 at `start`) in a host with `dir`.
fn mount_wide(dir: &str, start: f64, width: u32) -> Signal<f64> {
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
    host.set_attribute("style", &format!("width: {width}px; margin: 40px"))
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

/// A 200 px slider: [`mount_wide`].
fn mount(dir: &str, start: f64) -> Signal<f64> {
    mount_wide(dir, start, 200)
}

fn host() -> web_sys::Element {
    one(&format!("[{HOST_ATTR}]"))
}

fn drawn_rtl() -> bool {
    one(".rinch-slider")
        .get_attribute("class")
        .unwrap_or_default()
        .split_whitespace()
        .any(|c| c == "rinch-slider--rtl")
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
    // The direction is read in the bounds refresh after the slider mounts.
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

/// **Fails before #3735.** A zero-width slider's host flips direction, by its
/// `dir` and then by a style rule: the thumb's anchor is at both ends of the
/// track at once, so nothing moves on screen, and the slider still draws the
/// new direction without an input.
#[page_test]
async fn a_direction_flip_that_moves_nothing_is_drawn_without_an_input() {
    mount_wide("ltr", 30.0, 0);
    sleep(100).await;
    assert!(!drawn_rtl());
    let anchor = || {
        one(".rinch-slider__thumb-anchor")
            .get_bounding_client_rect()
            .left()
    };
    let before = anchor();

    host().set_attribute("dir", "rtl").unwrap();
    sleep(100).await;
    assert_eq!(anchor(), before, "the flip moved nothing on screen");
    assert!(drawn_rtl(), "the flip is drawn");

    host().set_attribute("dir", "ltr").unwrap();
    sleep(100).await;
    assert!(!drawn_rtl(), "and back");

    let sheet = document().create_element("style").unwrap();
    sheet.set_text_content(Some(&format!(
        "[{HOST_ATTR}].flipped {{ direction: rtl; }}"
    )));
    document().head().unwrap().append_child(&sheet).unwrap();
    host().remove_attribute("dir").unwrap();
    host().set_attribute("class", "flipped").unwrap();
    sleep(100).await;
    let drawn = drawn_rtl();
    sheet.remove();
    assert!(drawn, "a style rule's direction is drawn too");
}

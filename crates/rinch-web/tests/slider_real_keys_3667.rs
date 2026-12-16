//! A **real** Tab onto a `Slider` and real arrows on it (#3667, #3666), in
//! Chrome. `rinch-components`' own tests call the slider's key handler by id;
//! this has the browser move the focus (a synthetic Tab never does) and
//! deliver the arrows as trusted keys, through rinch-web's key delegation. A
//! key the slider takes must not scroll the page: the page here is larger than
//! the window, and the same keys on the button after the slider scrolling it
//! are the positive control.
//!
//! The keys are sent by `support/real_keys.mjs` over the DevTools protocol, so
//! it runs only through `support/run_real_keys.sh` (see
//! `editor_node_view_real_tab.rs`); an ordinary run reports it **ignored**.
//!
//! **A program of its own**, built with `RINCH_REAL_KEYS`, as the other
//! trusted-input tests are.
#![cfg(target_arch = "wasm32")]

use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;

#[path = "support/real_input.rs"]
mod real_input;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn window() -> web_sys::Window {
    web_sys::window().unwrap()
}

async fn sleep(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(p).await.unwrap();
}

/// Ask the helper for one trusted key press, and wait until it says it sent
/// it. `n` must be new for the page.
async fn real_key(n: u32, key: &str) {
    real_input::ask_helper(
        &format!("RINCH-REAL-KEY:{n}:{key}:0"),
        &format!("RINCH-REAL-KEY-SENT:{n}"),
        key,
    )
    .await;
    // Rinch's reaction and the browser's scroll run in the task that handled
    // the key; a frame lets the instant scroll land.
    sleep(50).await;
}

struct Fixture {
    _root: RootHandle,
    host: web_sys::Element,
    before: web_sys::HtmlElement,
    after: web_sys::HtmlElement,
    value: Signal<f64>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for el in [
            self.before.clone().unchecked_into::<web_sys::Element>(),
            self.host.clone(),
            self.after.clone().unchecked_into(),
        ] {
            el.remove();
        }
        window().scroll_to_with_x_and_y(0.0, 0.0);
    }
}

/// On every element a fixture adds, so the next test can remove what a
/// failed one left (a panic does not run `Drop` here).
const MARKER: &str = "data-test-slider-3667";

fn button(id: &str) -> web_sys::HtmlElement {
    let b: web_sys::HtmlElement = document()
        .create_element("button")
        .unwrap()
        .unchecked_into();
    b.set_attribute(MARKER, "").unwrap();
    b.set_id(id);
    b.set_text_content(Some(id));
    b
}

/// A button, a 200 px controlled `Slider` (0..100 at `start`) in a host with
/// `dir`, then a button: the Tab order. The page is 4000 px square.
async fn mount(dir: &str, start: f64) -> Fixture {
    let stale = document()
        .query_selector_all(&format!("[{MARKER}]"))
        .unwrap();
    for i in 0..stale.length() {
        if let Some(el) = stale
            .item(i)
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
        {
            el.remove();
        }
    }
    window().scroll_to_with_x_and_y(0.0, 0.0);
    let body = document().body().unwrap();
    body.style().set_property("width", "4000px").unwrap();
    body.style().set_property("height", "4000px").unwrap();
    body.style().set_property("margin", "0").unwrap();
    let before = button("before");
    let host = document().create_element("div").unwrap();
    host.set_attribute(MARKER, "").unwrap();
    host.set_attribute("dir", dir).unwrap();
    host.set_attribute("style", "width: 200px; margin: 20px")
        .unwrap();
    let after = button("after");
    for el in [
        before.clone().unchecked_into::<web_sys::Element>(),
        host.clone(),
        after.clone().unchecked_into(),
    ] {
        body.append_child(&el).unwrap();
    }
    let value = Signal::new(start);
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
        Slider {
            value_signal: Some(value),
            onchange: Some(ValueCallback::new(move |v| value.set(v))),
            ..Default::default()
        }
        .render(scope, &[])
    });
    sleep(100).await;
    Fixture {
        _root: root,
        host,
        before,
        after,
        value,
    }
}

fn slider() -> web_sys::Element {
    document()
        .query_selector(".rinch-slider")
        .unwrap()
        .expect("the slider")
}

/// Where the thumb's centre is drawn, in px from the slider's left edge.
fn thumb_center() -> f64 {
    let s = slider().get_bounding_client_rect();
    let t = document()
        .query_selector(".rinch-slider__thumb")
        .unwrap()
        .expect("the thumb")
        .get_bounding_client_rect();
    t.left() + t.width() / 2.0 - s.left()
}

fn page_scroll() -> (f64, f64) {
    (window().scroll_x().unwrap(), window().scroll_y().unwrap())
}

#[wasm_bindgen_test]
#[ignore = "needs trusted keys: run tests/support/run_real_keys.sh"]
async fn a_real_tab_focuses_the_slider_and_its_arrows_do_not_scroll_the_page() {
    assert!(
        option_env!("RINCH_REAL_KEYS").is_some(),
        "built without RINCH_REAL_KEYS: run tests/support/run_real_keys.sh, which sends the keys"
    );
    let f = mount("ltr", 50.0).await;
    f.before.focus().unwrap();
    real_key(1, "Tab").await;
    assert_eq!(
        document().active_element(),
        Some(slider()),
        "the browser's Tab stops at the slider"
    );
    real_key(2, "ArrowRight").await;
    assert_eq!(f.value.get(), 51.0);
    real_key(3, "ArrowDown").await;
    real_key(4, "ArrowDown").await;
    assert_eq!(f.value.get(), 49.0);
    assert_eq!(
        page_scroll(),
        (0.0, 0.0),
        "the slider's keys scroll nothing"
    );

    // The control: the same keys on the button after it scroll the page.
    f.after.focus().unwrap();
    real_key(5, "ArrowRight").await;
    real_key(6, "ArrowDown").await;
    let (x, y) = page_scroll();
    assert!(x > 0.0 && y > 0.0, "the page scrolls: {x}, {y}");
    assert_eq!(f.value.get(), 49.0);
}

/// In a `dir="rtl"` host the slider is drawn from the right (25 of 0..100 is
/// a quarter of the way in from the right edge), and a real ArrowRight on the
/// Tab-focused slider steps it down.
#[wasm_bindgen_test]
#[ignore = "needs trusted keys: run tests/support/run_real_keys.sh"]
async fn a_right_to_left_slider_is_drawn_and_keyed_from_the_right() {
    assert!(
        option_env!("RINCH_REAL_KEYS").is_some(),
        "built without RINCH_REAL_KEYS: run tests/support/run_real_keys.sh, which sends the keys"
    );
    let f = mount("rtl", 25.0).await;
    let center = thumb_center();
    assert!(
        (center - 150.0).abs() < 1.0,
        "drawn at {center} px from the left"
    );
    f.before.focus().unwrap();
    real_key(11, "Tab").await;
    assert_eq!(document().active_element(), Some(slider()));
    real_key(12, "ArrowRight").await;
    assert_eq!(f.value.get(), 24.0, "Right steps down");
    assert_eq!(page_scroll(), (0.0, 0.0), "and scrolls nothing");
    let moved = thumb_center();
    assert!(
        (moved - 152.0).abs() < 1.0,
        "and moves the thumb right: {moved}"
    );
    real_key(13, "ArrowLeft").await;
    real_key(14, "ArrowLeft").await;
    assert_eq!(f.value.get(), 26.0, "Left steps up");
}

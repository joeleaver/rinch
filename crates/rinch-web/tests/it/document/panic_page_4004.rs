//! What of a page goes on after a panic in the app's part of it (#4004): every kind of
//! `rsx!` binding, the lists, a component's own state; and what starts a reset.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- document::panic_page_4004::
//! ```

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page_frame::page_test;
use crate::support::cut::cut;
use crate::support::turn::next_task;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_core::leftovers::{on_reset, resets};
use wasm_bindgen::JsCast;

struct Mounted {
    root: rinch_web::RootHandle,
    host: web_sys::Element,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.root.unmount();
        self.host.remove();
    }
}

impl Mounted {
    fn text(&self) -> String {
        self.host.text_content().unwrap()
    }
}

#[must_use]
fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> Mounted {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
    Mounted { root, host }
}

/// The signal's value, unless it is 1.
fn sound(n: Signal<i32>) -> i32 {
    assert!(n.get() != 1, "one fails");
    n.get()
}

/// An expression that changes what it captured is one `rsx!` takes, and ends with a panic.
#[page_test]
async fn a_binding_that_changes_what_it_captured_ends_with_the_panic() {
    let n = Signal::new(0);
    let on = mount(move |__scope| {
        let mut seen = Vec::new();
        rsx! {
            p { {|| { seen.push(sound(n)); format!("{seen:?}") }} }
        }
    });
    n.set(5);
    assert_eq!(on.text(), "[0, 5]");
    cut(move || n.set(1));
    next_task().await;
    n.set(2);
    assert_eq!(on.text(), "[0, 5]");
}

/// Each binding panics on one value and shows the next.
#[page_test]
async fn every_kind_of_binding_shows_the_next_value() {
    let n: [Signal<i32>; 9] = std::array::from_fn(|_| Signal::new(0));
    let on = mount(move |__scope| {
        rsx! {
            div {
                p { {|| sound(n[0]).to_string()} }
                i { title: {|| format!("t{}", sound(n[1]))} }
                i { class: {|| format!("c{}", sound(n[2]))} }
                i { style: {|| format!("width: {}px", 10 + sound(n[3]))} }
                i { w: {|| format!("{}px", 20 + sound(n[4]))} }
                Button { class: {|| format!("k{}", sound(n[5]))}, "x" }
                Button { style: {|| format!("height: {}px", 30 + sound(n[6]))}, "x" }
                if sound(n[7]) == 2 { b { "if" } }
                match sound(n[8]) { 2 => em { "match" }, _ => em { "none" } }
            }
        }
    });
    let shown = [
        "p",
        "[title=t2]",
        ".c2",
        "[style*='12px']",
        "[style*='22px']",
        ".k2",
        "[style*='32px']",
        "b",
        "em",
    ];
    for (n, selector) in n.into_iter().zip(shown) {
        cut(move || n.set(1));
        next_task().await;
        n.set(2);
        let found = on.host.query_selector(selector).unwrap();
        assert!(found.is_some(), "{selector}: {}", on.host.inner_html());
    }
    assert!(on.text().starts_with('2'), "{}", on.text());
    assert!(on.text().ends_with("match"), "{}", on.text());
    // What the last run wrote is still taken off by the next.
    n[2].set(3);
    assert!(on.host.query_selector(".c2").unwrap().is_none());
}

/// A row's text; the one of "x" can fail. Counts the rows disposed.
fn row(
    scope: &mut RenderScope,
    item: &'static str,
    fail: &Cell<bool>,
    disposed: &Rc<Cell<u32>>,
) -> &'static str {
    assert!(!(fail.get() && item == "x"), "the row fails");
    let disposed = disposed.clone();
    scope.on_cleanup(move || disposed.set(disposed.get() + 1));
    item
}

/// A row's view that panics leaves some rows placed. The next pass builds the list
/// anew, and the rows it had are disposed.
#[page_test]
async fn a_list_whose_row_panicked_is_whole_after_the_next_change() {
    let items = Signal::new(vec!["a", "b", "c"]);
    let (disposed, fail) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let (count, bad) = (disposed.clone(), fail.clone());
    let on = mount(move |__scope| {
        rsx! {
            div {
                for item in items.get() {
                    p { key: item, {row(__scope, item, &bad, &count)} }
                }
            }
        }
    });
    assert_eq!(on.text(), "abc");
    fail.set(true);
    cut(move || items.set(vec!["c", "d", "x", "a"]));
    fail.set(false);
    next_task().await;
    items.set(vec!["a", "d", "x", "c"]);
    assert_eq!(on.text(), "adxc");
    assert_eq!(disposed.get(), 4, "a, b, c and the first d");
    items.set(vec!["x", "a"]);
    assert_eq!(on.text(), "xa");
}

#[page_test]
async fn a_virtual_list_whose_row_panicked_is_whole_after_the_next_change() {
    let items = Signal::new(vec!["a", "b", "c"]);
    let fail = Rc::new(Cell::new(false));
    let bad = fail.clone();
    let on = mount(move |__scope| {
        let outer = __scope.create_element("div");
        outer.set_attribute("style", "height: 200px");
        let list = rinch_core::virtual_list(
            __scope,
            20.0,
            items,
            |item| *item,
            0,
            move |item, scope| {
                assert!(!(bad.get() && item == "x"), "the row fails");
                let row = scope.create_element("p");
                row.append_child(&scope.create_text(item));
                row
            },
        );
        outer.append_child(&list);
        outer
    });
    while on.text() != "abc" {
        next_task().await;
    }
    fail.set(true);
    cut(move || items.set(vec!["c", "d", "x", "a"]));
    fail.set(false);
    next_task().await;
    items.set(vec!["a", "d", "x", "c"]);
    assert_eq!(on.text(), "adxc");
    items.set(vec!["x", "a"]);
    assert_eq!(on.text(), "xa");
}

/// The picker's own effect, which calls `onchange`.
#[page_test]
async fn a_colour_picker_reports_the_colour_after_one_that_failed() {
    let heard: Rc<RefCell<Vec<String>>> = Rc::default();
    let out = heard.clone();
    let on = mount(move |__scope| {
        rsx! {
            ColorPicker {
                swatches: vec!["#ff0000".into(), "#00ff00".into()],
                onchange: move |colour: String| {
                    out.borrow_mut().push(colour);
                    assert!(out.borrow().len() > 1, "the first colour fails");
                },
            }
        }
    });
    let swatches = on
        .host
        .query_selector_all(".rinch-color-picker__swatches [data-rid]")
        .unwrap();
    assert_eq!(swatches.length(), 2);
    for i in 0..2 {
        let swatch: web_sys::HtmlElement = swatches.item(i).unwrap().unchecked_into();
        swatch.click();
        next_task().await;
    }
    assert_eq!(*heard.borrow(), ["#ff0000", "#00ff00"]);
}

/// An `error` event that cannot be of a panic costs nothing; any other starts a reset.
#[page_test]
async fn an_error_event_of_the_page_itself_resets_nothing() {
    rinch_web::install_runtime();
    let report = |message: &str, error: js_sys::Object| {
        let event = web_sys::Event::new("error").unwrap();
        for (name, value) in [("message", message.into()), ("error", error.into())] {
            js_sys::Reflect::set(&event, &name.into(), &value).unwrap();
        }
        web_sys::window().unwrap().dispatch_event(&event).unwrap();
    };
    next_task().await;
    let before = resets();
    let null = || wasm_bindgen::JsValue::NULL.unchecked_into::<js_sys::Object>();
    report(
        "ResizeObserver loop completed with undelivered notifications.",
        null(),
    );
    let own = js_sys::Error::new("the page's own");
    js_sys::Reflect::set(&own, &"stack".into(), &"f@https://page/app.js:1:2".into()).unwrap();
    report("the page's own", own.into());
    next_task().await;
    assert_eq!(resets(), before);

    report("Script error.", null());
    next_task().await;
    assert_eq!(resets(), before + 1);
}

/// A step of the reset that panics loses itself, not the steps after it.
#[page_test]
async fn a_reset_that_is_itself_cut_goes_on() {
    thread_local! {
        static FAIL: Cell<bool> = const { Cell::new(false) };
        static AFTER: Cell<u32> = const { Cell::new(0) };
    }
    rinch_web::install_runtime();
    on_reset(|_| assert!(!FAIL.replace(false), "a step fails"));
    on_reset(|_| AFTER.set(AFTER.get() + 1));
    FAIL.set(true);
    cut(|| panic!("in an event"));
    for _ in 0..3 {
        next_task().await;
    }
    assert!(!FAIL.get());
    assert_eq!(AFTER.get(), 1);
    // And the next panic is met whole.
    cut(|| panic!("in an event"));
    next_task().await;
    assert_eq!(AFTER.get(), 2);
}

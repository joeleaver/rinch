//! A **real** Tab onto an editable editor with no `tabindex` (#3474), and out of
//! a node view's inputs (review of #1595, F5), in Chrome. A
//! synthetic `keydown` never moves focus, so the other fixtures can only show that
//! rinch leaves Tab to the browser (`!defaultPrevented`); this one has the browser
//! do it. The keys are trusted ones, sent by `support/real_keys.mjs` over the
//! DevTools protocol (`Input.dispatchKeyEvent`) when the page asks for them through
//! its title, so it runs only through `support/run_real_keys.sh`, which builds the
//! test with `RINCH_REAL_KEYS=1`, starts Chrome with a debugging port and runs the
//! helper beside it:
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver crates/rinch-web/tests/support/run_real_keys.sh
//! ```
//!
//! An ordinary run reports it **ignored**, never `ok`: nothing would send the keys.
//! CI's Chrome job runs it through the script.
//!
//! **A program of its own**, not a module of a merged one: it is built with
//! `RINCH_REAL_KEYS` and run by `support/run_real_keys.sh`, whose helper drives
//! the page that asks through its title, the top-level one.
#![cfg(target_arch = "wasm32")]

use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_web::{RootHandle, create_editor};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;

#[path = "support/real_input.rs"]
mod real_input;

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

const HOST_MARKER: &str = "data-test-host-real-tab";

thread_local! {
    static LIVE_ROOT: std::cell::Cell<Option<RootHandle>> = const { std::cell::Cell::new(None) };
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

/// Ask the helper for one trusted key press, and wait until it says it sent it.
async fn real_key(n: u32, key: &str, shift: bool) {
    real_input::ask_helper(
        &format!("RINCH-REAL-KEY:{n}:{key}:{}", u8::from(shift)),
        &format!("RINCH-REAL-KEY-SENT:{n}"),
        key,
    )
    .await;
    // The focus move runs in the task that handled the key.
    sleep(50).await;
}

fn describe(el: Option<web_sys::Element>) -> String {
    el.map(|e| {
        format!(
            "<{} id={:?} in-view={}>",
            e.tag_name().to_lowercase(),
            e.id(),
            e.closest("[data-pm-node-view]").ok().flatten().is_some()
        )
    })
    .unwrap_or_else(|| "nothing".into())
}

#[wasm_bindgen_test]
#[ignore = "needs trusted keys: run tests/support/run_real_keys.sh"]
async fn a_real_tab_leaves_the_view_from_its_last_input_and_shift_tab_from_its_first() {
    assert!(
        option_env!("RINCH_REAL_KEYS").is_some(),
        "built without RINCH_REAL_KEYS: run tests/support/run_real_keys.sh, which sends the keys"
    );
    let before = document().create_element("button").unwrap();
    before.set_id("before");
    before.set_text_content(Some("before"));
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_MARKER, "").unwrap();
    let after = document().create_element("button").unwrap();
    after.set_id("after");
    after.set_text_content(Some("after"));
    let body = document().body().unwrap();
    for el in [&before, &host, &after] {
        body.append_child(el).unwrap();
    }
    let handle = create_editor();
    assert!(handle.load_html(r#"<p>ab</p><div data-pm-type="embed" data-x="1"></div><p>cd</p>"#));
    handle
        .register_node_view(rinch_web::NodeViewSpec::new(
            "embed",
            |s: &mut RenderScope, _ctx| {
                let root = s.create_element("div");
                for id in ["first", "last"] {
                    let input = s.create_element("input");
                    input.set_attribute("id", id);
                    root.append_child(&input);
                }
                root
            },
        ))
        .keep();
    let h = handle.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| h.mount(scope),
    );
    LIVE_ROOT.with(|r| r.set(Some(root)));
    sleep(50).await;
    let input = |id: &str| -> web_sys::HtmlElement {
        document()
            .get_element_by_id(id)
            .unwrap()
            .dyn_into()
            .unwrap()
    };

    // Tab inside the view goes from its first input to its last: the browser's.
    input("first").focus().unwrap();
    real_key(1, "Tab", false).await;
    let now = document().active_element();
    assert_eq!(
        now.as_ref().map(|e| e.id()),
        Some("last".into()),
        "Tab from the first input: {}",
        describe(now.clone())
    );

    // From the last input, out of the view.
    real_key(2, "Tab", false).await;
    let now = document().active_element();
    console_log!("REAL-TAB from the last input: {}", describe(now.clone()));
    let left = now
        .as_ref()
        .is_some_and(|e| e.closest("[data-pm-node-view]").ok().flatten().is_none());
    assert!(
        left,
        "Tab from the last input leaves the view: {}",
        describe(now)
    );

    // Shift+Tab from the first input, out of it backwards.
    input("first").focus().unwrap();
    real_key(3, "Tab", true).await;
    let now = document().active_element();
    console_log!(
        "REAL-TAB shift from the first input: {}",
        describe(now.clone())
    );
    let left = now
        .as_ref()
        .is_some_and(|e| e.closest("[data-pm-node-view]").ok().flatten().is_none());
    assert!(
        left,
        "Shift+Tab from the first input leaves the view: {}",
        describe(now)
    );
    assert_eq!(handle.doc().child_count(), 3, "no key edited the document");
    before.remove();
    after.remove();
}

/// A trusted Tab from the control before an editable editor with no
/// `tabindex` gives the editor the keyboard, as Chrome's Tab onto a
/// `contenteditable` does (#3474), and a trusted Shift+Tab from the control
/// after it does too. The browser walks the order here, not rinch.
#[wasm_bindgen_test]
#[ignore = "needs trusted keys: run tests/support/run_real_keys.sh"]
async fn a_real_tab_stops_at_an_editable_editor_with_no_tabindex() {
    assert!(
        option_env!("RINCH_REAL_KEYS").is_some(),
        "built without RINCH_REAL_KEYS: run tests/support/run_real_keys.sh, which sends the keys"
    );
    let before = document().create_element("button").unwrap();
    before.set_id("stop-before");
    before.set_text_content(Some("before"));
    let host = document().create_element("div").unwrap();
    let after = document().create_element("button").unwrap();
    after.set_id("stop-after");
    after.set_text_content(Some("after"));
    let body = document().body().unwrap();
    for el in [&before, &host, &after] {
        body.append_child(el).unwrap();
    }
    let handle = create_editor();
    assert!(handle.load_html("<p>ab</p>"));
    let h = handle.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| h.mount(scope),
    );
    sleep(50).await;
    let on_capture = || {
        document()
            .active_element()
            .is_some_and(|a| a.has_attribute("data-pm-capture"))
    };

    before
        .dyn_ref::<web_sys::HtmlElement>()
        .unwrap()
        .focus()
        .unwrap();
    real_key(10, "Tab", false).await;
    assert!(
        on_capture(),
        "Tab from `before` gives the editor the keyboard: {}",
        describe(document().active_element())
    );
    let size = handle.doc().content_size();
    real_key(11, "x", false).await;
    assert_eq!(handle.doc().content_size(), size + 1, "the x was typed");

    after
        .dyn_ref::<web_sys::HtmlElement>()
        .unwrap()
        .focus()
        .unwrap();
    real_key(12, "Tab", true).await;
    assert!(
        on_capture(),
        "Shift+Tab from `after` gives the editor the keyboard: {}",
        describe(document().active_element())
    );

    root.unmount();
    for el in [&before, &host, &after] {
        el.remove();
    }
}

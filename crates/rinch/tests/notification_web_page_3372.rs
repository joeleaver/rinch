//! `rinch::notification` in the browser without a service worker (#3372):
//! the page shows each notification itself.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch --no-default-features --features notifications \
//!     --target wasm32-unknown-unknown --test notification_web_page_3372
//! ```
//!
//! `crates/rinch/webdriver.json` grants the test origin notifications in
//! Chrome and in Firefox; the browser's own `Notification` is watched, not
//! replaced (`support::watch_page`), so each notification is a real one that
//! the browser shows headless. A program of its own: the worker program
//! names a service worker, and this one must not have one.
#![cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    feature = "notifications"
))]

#[path = "support/notification_web.rs"]
mod support;

use rinch::notification::{Capabilities, Notification, NotificationError, query_capabilities};
use support::*;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

/// Wait for the `n`th page notification and answer it.
async fn nth_seen(n: u32) -> web_sys::Notification {
    assert!(
        wait_for(|| seen_count() > n).await,
        "the page showed {} notifications, not {}",
        seen_count(),
        n + 1
    );
    seen_at(n)
}

#[wasm_bindgen_test]
async fn the_test_origin_is_granted_notifications() {
    restore_page();
    // The webdriver.json capabilities, not a prompt. Every other test here
    // needs it.
    assert_eq!(
        web_sys::Notification::permission(),
        web_sys::NotificationPermission::Granted
    );
}

#[wasm_bindgen_test]
async fn a_click_runs_on_click_and_ends_the_notification() {
    watch_page(None, None);
    let log = Log::default();
    log.notification("page click")
        .body("the body")
        .icon_png(PIXEL_PNG)
        .show()
        .unwrap();
    let n = nth_seen(0).await;
    assert_eq!(n.title(), "page click");
    assert_eq!(n.body().as_deref(), Some("the body"));
    let icon = n.icon().unwrap_or_default();
    assert!(
        icon.starts_with("data:image/png;base64,iVBORw0KGgo"),
        "{icon}"
    );
    assert!(log.get().is_empty(), "{:?}", log.get());

    fire(&n, "click");
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["click"]);
    assert!(closed(&n), "a click ends the notification");
    // Its close, and anything after, reaches no callback.
    fire(&n, "close");
    wait(50).await;
    assert_eq!(log.get(), ["click"]);
    restore_page();
}

#[wasm_bindgen_test]
async fn close_reports_closed_and_takes_it_down() {
    watch_page(None, None);
    let log = Log::default();
    let handle = log.notification("page close").show().unwrap();
    let n = nth_seen(0).await;
    handle.close();
    assert!(closed(&n));
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["dismiss Closed"]);
    fire(&n, "click");
    wait(50).await;
    assert_eq!(log.get(), ["dismiss Closed"]);
    restore_page();
}

#[wasm_bindgen_test]
async fn the_browsers_close_reports_an_unknown_reason() {
    watch_page(None, None);
    let log = Log::default();
    log.notification("page closed by the browser")
        .show()
        .unwrap();
    let n = nth_seen(0).await;
    // The user, a timeout or a replacement: the page cannot tell which.
    fire(&n, "close");
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["dismiss Unknown"]);
    restore_page();
}

#[wasm_bindgen_test]
async fn the_browsers_error_reaches_on_error() {
    watch_page(None, None);
    let log = Log::default();
    log.notification("page error").show().unwrap();
    let n = nth_seen(0).await;
    fire(&n, "error");
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(
        log.get(),
        [r#"error Platform("the browser could not show the notification")"#]
    );
    assert!(closed(&n));
    restore_page();
}

#[wasm_bindgen_test]
async fn actions_without_a_worker_are_left_off() {
    watch_page(None, None);
    let log = Log::default();
    // A page notification with `actions` is a TypeError in Chrome: rinch
    // must not pass them.
    log.notification("page actions")
        .action("join", "Join", log.action("join"))
        .show()
        .unwrap();
    let n = nth_seen(0).await;
    wait(50).await;
    assert!(log.get().is_empty(), "{:?}", log.get());
    fire(&n, "click");
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["click"]);
    restore_page();
}

#[wasm_bindgen_test]
async fn denied_permission_reports_permission_denied() {
    watch_page(Some("denied".into()), Some("denied".into()));
    let log = Log::default();
    log.notification("page denied").show().unwrap();
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["error PermissionDenied"]);
    assert_eq!(asked(), 0, "a denied permission is not asked again");
    assert_eq!(seen_count(), 0);
    restore_page();
}

#[wasm_bindgen_test]
async fn an_unanswered_request_reports_permission_denied() {
    watch_page(Some("default".into()), Some("default".into()));
    let log = Log::default();
    log.notification("page unanswered").show().unwrap();
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["error PermissionDenied"]);
    assert_eq!(asked(), 1);
    assert_eq!(seen_count(), 0);
    restore_page();
}

#[wasm_bindgen_test]
async fn a_granted_request_shows_it() {
    watch_page(Some("default".into()), Some("granted".into()));
    let log = Log::default();
    log.notification("page granted").show().unwrap();
    let n = nth_seen(0).await;
    assert_eq!(n.title(), "page granted");
    assert_eq!(asked(), 1);
    assert!(log.get().is_empty(), "{:?}", log.get());
    restore_page();
}

#[wasm_bindgen_test]
async fn a_close_while_permission_is_asked_shows_nothing() {
    // Granted when the request settles, but the close came first.
    watch_page(Some("default".into()), Some("granted".into()));
    let log = Log::default();
    let handle = log.notification("page closed early").show().unwrap();
    handle.close();
    assert!(wait_for(|| log.len() == 1).await);
    wait(50).await;
    assert_eq!(log.get(), ["dismiss Closed"]);
    assert_eq!(seen_count(), 0);
    restore_page();
}

#[wasm_bindgen_test]
async fn no_notification_api_is_unsupported() {
    remove_notification_api();
    let shown = Notification::new("nowhere").show();
    restore_page();
    match shown {
        Err(NotificationError::Unsupported(m)) => assert!(m.contains("Notification"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[wasm_bindgen_test]
async fn capabilities_without_a_worker_have_no_actions() {
    restore_page();
    let caps = std::rc::Rc::new(std::cell::RefCell::new(None));
    let c = caps.clone();
    query_capabilities(move |r| *c.borrow_mut() = Some(r));
    assert!(wait_for(|| caps.borrow().is_some()).await);
    let caps = caps.borrow_mut().take().unwrap().unwrap();
    assert!(!caps.actions);
    assert_eq!(caps.max_actions, None);
    let _: Capabilities = caps;
}

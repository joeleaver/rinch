//! `rinch::notification` in the browser with a service worker (#3372): the
//! worker shows each notification, with its action buttons, and reports
//! clicks, presses and dismissals back to the page.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch --no-default-features --features notifications \
//!     --target wasm32-unknown-unknown --test notification_web_worker_3372
//! ```
//!
//! The worker is `tests/support/notification_test_sw.js`: rinch's own
//! script (`assets/rinch-notifications-sw.js`, imported), plus a hook that
//! dispatches the event the browser dispatches when the user clicks, presses
//! a button or dismisses, since a test cannot. `crates/rinch/webdriver.json`
//! grants the origin notifications in both browsers.
#![cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    feature = "notifications"
))]

#[path = "support/notification_web.rs"]
mod support;

use rinch::notification::{
    Capabilities, NotificationHandle, query_capabilities, set_service_worker,
};
use support::*;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

/// The test worker, as the page names it (the runner serves the crate's
/// directory).
const SW: &str = "/tests/support/notification_test_sw.js";

/// Show `n` through the test worker, wait for the browser to settle the show,
/// and answer the notification as the browser lists it.
async fn show_in_worker(
    n: rinch::notification::Notification,
    title: &str,
    log: &Log,
) -> (NotificationHandle, JsValue) {
    // rinch's warnings (a worker that failed) in a failing test's output.
    rinch::init_logging();
    watch_worker_shows();
    set_service_worker(SW);
    if worker_active().await {
        worker_command(SW, r#"{"cmd":"clear"}"#).await;
    }
    let handle = n.show().unwrap();
    // The worker installs on the first show.
    assert!(
        wait_for(|| worker_settled(title)).await,
        "rinch never asked the worker to show {title:?}; callbacks {:?}",
        log.get()
    );
    let Some(found) = worker_shown(SW, title).await else {
        let all = worker_titles().await;
        panic!(
            "the worker never showed {title:?} (it shows {all:?}); callbacks {:?}",
            log.get()
        );
    };
    (handle, found)
}

/// The titles of every notification the worker shows.
async fn worker_titles() -> Vec<String> {
    if !worker_active().await {
        return vec!["(no active worker)".into()];
    }
    all_shown(SW).await
}

async fn worker_active() -> bool {
    let regs = web_sys::window()
        .unwrap()
        .navigator()
        .service_worker()
        .get_registrations();
    let regs: js_sys::Array = wasm_bindgen_futures::JsFuture::from(regs)
        .await
        .unwrap()
        .into();
    regs.iter().any(|r| {
        let active = prop(&r, "active");
        !active.is_null()
            && !active.is_undefined()
            && prop(&active, "scriptURL")
                .as_string()
                .unwrap()
                .ends_with(SW)
    })
}

fn json(cmd: &str, title: &str, action: &str) -> String {
    format!(r#"{{"cmd":"{cmd}","title":"{title}","action":"{action}"}}"#)
}

/// Wait until the browser no longer lists `title`.
async fn gone(title: &str) -> bool {
    for _ in 0..500 {
        if worker_shown(SW, title).await.is_none() {
            return true;
        }
        wait(10).await;
    }
    false
}

#[wasm_bindgen_test]
async fn capabilities_follow_the_browsers_max_actions() {
    set_service_worker(SW);
    let caps = std::rc::Rc::new(std::cell::RefCell::new(None));
    let c = caps.clone();
    query_capabilities(move |r| *c.borrow_mut() = Some(r));
    assert!(wait_for(|| caps.borrow().is_some()).await);
    let caps: Capabilities = caps.borrow_mut().take().unwrap().unwrap();
    // Each engine's own answer: Chrome draws 2 buttons; a browser without a
    // `maxActions` draws none.
    match max_actions() {
        0 => {
            assert!(!caps.actions, "{caps:?}");
            assert_eq!(caps.max_actions, None);
        }
        max => {
            assert!(caps.actions, "{caps:?}");
            assert_eq!(caps.max_actions, Some(max as usize));
        }
    }
}

#[wasm_bindgen_test]
async fn a_worker_notification_carries_rinchs_data_and_the_buttons_it_can() {
    let log = Log::default();
    let n = log
        .notification("worker data")
        .body("the body")
        .icon_png(PIXEL_PNG)
        .action("a", "A", log.action("a"))
        .action("b", "B", log.action("b"))
        .action("c", "C", log.action("c"));
    let (handle, shown) = show_in_worker(n, "worker data", &log).await;
    assert_eq!(prop(&shown, "body").as_string().unwrap(), "the body");
    let icon = prop(&shown, "icon").as_string().unwrap();
    assert!(
        icon.starts_with("data:image/png;base64,iVBORw0KGgo"),
        "{icon}"
    );
    let tag = prop(&shown, "tag").as_string().unwrap();
    assert!(tag.starts_with("rinch-"), "{tag}");
    assert!(tag.ends_with(&format!("-{}", handle.id())), "{tag}");
    assert_eq!(prop(&shown, "data.rinch.v").as_f64(), Some(1.0));
    assert_eq!(
        prop(&shown, "data.rinch.id").as_f64(),
        Some(handle.id() as f64)
    );
    assert_eq!(prop(&shown, "data.rinch.focus").as_bool(), Some(true));
    let actions: Vec<String> = js_sys::Array::from(&prop(&shown, "actions"))
        .iter()
        .map(|a| a.as_string().unwrap())
        .collect();
    let keep = (max_actions() as usize).min(3);
    let want: Vec<String> = (0..keep).map(|i| format!("rinch-action-{i}")).collect();
    assert_eq!(actions, want);
    assert!(log.get().is_empty(), "{:?}", log.get());
    handle.close();
    assert!(gone("worker data").await);
}

#[wasm_bindgen_test]
async fn a_button_press_runs_its_action_and_ends_the_notification() {
    let log = Log::default();
    let n = log
        .notification("worker press")
        .action("a", "A", log.action("a"))
        .action("b", "B", log.action("b"));
    show_in_worker(n, "worker press", &log).await;
    worker_command(SW, &json("click", "worker press", "rinch-action-1")).await;
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["action b"]);
    assert!(gone("worker press").await, "a press closes it");
}

#[wasm_bindgen_test]
async fn a_body_click_runs_on_click() {
    let log = Log::default();
    let n = log.notification("worker click");
    show_in_worker(n, "worker click", &log).await;
    worker_command(SW, &json("click", "worker click", "")).await;
    assert!(wait_for(|| log.len() == 1).await);
    assert!(gone("worker click").await);
    // Taken down by the click, it reports nothing more: no dismissal follows.
    wait(300).await;
    assert_eq!(log.get(), ["click"]);
}

#[wasm_bindgen_test]
async fn the_users_dismissal_reports_dismissed() {
    let log = Log::default();
    let n = log.notification("worker dismissed");
    show_in_worker(n, "worker dismissed", &log).await;
    worker_command(SW, &json("close", "worker dismissed", "")).await;
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["dismiss Dismissed"]);
}

#[wasm_bindgen_test]
async fn close_reports_closed_and_takes_it_down() {
    let log = Log::default();
    let n = log.notification("worker close");
    let (handle, _) = show_in_worker(n, "worker close", &log).await;
    handle.close();
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["dismiss Closed"]);
    assert!(gone("worker close").await);
}

#[wasm_bindgen_test]
async fn reports_for_another_page_or_key_are_ignored() {
    let log = Log::default();
    let n = log
        .notification("worker forged")
        .action("a", "A", log.action("a"));
    let (handle, shown) = show_in_worker(n, "worker forged", &log).await;
    let tag = prop(&shown, "tag").as_string().unwrap();
    let page = tag
        .strip_prefix("rinch-")
        .and_then(|t| t.strip_suffix(&format!("-{}", handle.id())))
        .unwrap()
        .to_string();
    let post = |page: &str, event: &str, action: &str| {
        format!(
            r#"{{"cmd":"post","message":{{"rinchNotification":1,"page":"{page}","id":{},"event":"{event}","action":"{action}"}}}}"#,
            handle.id()
        )
    };
    // Another tab's page token, an app's own action id, keys rinch never
    // writes, an unknown event, and another protocol version.
    for forged in [
        post("someone-else", "click", ""),
        post(&page, "click", "a"),
        post(&page, "click", "rinch-action-01"),
        post(&page, "click", "rinch-action-+0"),
        post(&page, "shown", ""),
        post(&page, "click", "").replace(r#""rinchNotification":1"#, r#""rinchNotification":2"#),
    ] {
        worker_command(SW, &forged).await;
    }
    wait(100).await;
    assert!(log.get().is_empty(), "{:?}", log.get());
    // The positive control: this page's own report is delivered.
    worker_command(SW, &post(&page, "click", "rinch-action-0")).await;
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["action a"]);
    handle.close();
}

#[wasm_bindgen_test]
async fn a_worker_that_cannot_be_registered_falls_back_to_the_page() {
    watch_page(None, None);
    // In a folder no worker holds, so the registration itself fails.
    set_service_worker("/tests/no-such-worker.js");
    let log = Log::default();
    let handle = log
        .notification("worker fallback")
        .action("a", "A", log.action("a"))
        .show()
        .unwrap();
    assert!(wait_for(|| seen_count() == 1).await, "the page showed it");
    assert_eq!(seen_at(0).title(), "worker fallback");
    assert!(log.get().is_empty(), "{:?}", log.get());
    handle.close();
    assert!(wait_for(|| log.len() == 1).await);
    assert_eq!(log.get(), ["dismiss Closed"]);
    restore_page();
    set_service_worker(SW);
}

/// This page's client id, as the test worker sees it.
async fn my_client_id() -> String {
    let a = worker_answer(SW, r#"{"cmd":"whoami"}"#).await;
    prop(&a, "id").as_string().unwrap()
}

/// The windows rinch's script focused since the last call.
async fn focused() -> Vec<String> {
    let a = worker_answer(SW, r#"{"cmd":"focused"}"#).await;
    js_sys::Array::from(&prop(&a, "ids"))
        .iter()
        .map(|id| id.as_string().unwrap())
        .collect()
}

#[wasm_bindgen_test]
async fn a_worker_notification_names_the_tab_that_showed_it() {
    let log = Log::default();
    let n = log.notification("worker client");
    let (handle, shown) = show_in_worker(n, "worker client", &log).await;
    // The id the worker's `clients.get` finds this tab by (#3521).
    assert_eq!(
        prop(&shown, "data.rinch.client").as_string(),
        Some(my_client_id().await)
    );
    handle.close();
}

#[wasm_bindgen_test]
async fn a_body_click_focuses_the_tab_that_showed_it_after_its_url_changed() {
    let log = Log::default();
    let me = my_client_id().await;
    // The app's router moves the page before the notification is shown, and
    // again after (#3521). A window's `url` in the worker is its URL at
    // creation in Chrome and its current URL in Firefox, so in either the
    // URL the page had when it showed the notification names no window.
    let before = page_url();
    push_url("?rinch-moved-3521#before");
    let n = log.notification("worker moved");
    show_in_worker(n, "worker moved", &log).await;
    push_url("?rinch-moved-3521#after");
    worker_command(SW, &json("click", "worker moved", "")).await;
    let clicked = wait_for(|| log.len() == 1).await;
    let ids = focused().await;
    replace_url(&before);
    assert!(clicked, "{:?}", log.get());
    assert_eq!(ids, [me], "the click focused another window, or none");
}

#[wasm_bindgen_test]
async fn a_body_click_focuses_the_tab_that_showed_it_not_another_at_its_url() {
    let log = Log::default();
    let me = my_client_id().await;
    // A second window at the URL this page shows the notification from (an
    // iframe of the page this one moves to, so it is that window's URL at
    // creation too), listed before this page (#3521).
    let before = page_url();
    push_url(TWIN);
    let twin = twin_frame(TWIN).await;
    let n = log.notification("worker twin");
    show_in_worker(n, "worker twin", &log).await;
    // After `show_in_worker`, whose `clear` forgets the order.
    worker_command(SW, r#"{"cmd":"last"}"#).await;
    worker_command(SW, &json("click", "worker twin", "")).await;
    let clicked = wait_for(|| log.len() == 1).await;
    let ids = focused().await;
    twin.remove();
    replace_url(&before);
    assert!(clicked, "{:?}", log.get());
    assert_eq!(ids, [me], "the click focused another window, or none");
}

/// A blank page of the test origin, for the second window.
const TWIN: &str = "/tests/support/notification_blank.html";

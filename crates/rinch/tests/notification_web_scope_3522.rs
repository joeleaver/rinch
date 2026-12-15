//! `rinch::notification` in the browser (#3522): rinch registers its service
//! worker over another worker of the same scope only if that worker is
//! rinch's, so an app that names rinch's script beside its own worker keeps
//! its worker.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch --no-default-features --features notifications \
//!     --target wasm32-unknown-unknown --test notification_web_scope_3522
//! ```
//!
//! The scope is `tests/support/sw-scope/`: `app-sw.js` is an app's own worker
//! (it answers no ping), and `rinch-sw.js` is rinch's shipped script under an
//! app's path. `crates/rinch/webdriver.json` grants the origin notifications
//! in both browsers.
#![cfg(all(
    target_arch = "wasm32",
    target_os = "unknown",
    feature = "notifications"
))]

#[path = "support/notification_web.rs"]
mod support;

use rinch::notification::set_service_worker;
use support::*;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const SCOPE: &str = "/tests/support/sw-scope/";
const APP_SW: &str = "/tests/support/sw-scope/app-sw.js";
const RINCH_SW: &str = "/tests/support/sw-scope/rinch-sw.js";

/// Wait up to `ms` for `done`: longer than [`wait_for`], since a refusal
/// waits out rinch's ping (10 s). The runner's `WASM_BINDGEN_TEST_TIMEOUT`
/// covers the whole binary (default 20 s, which this file fits; CI sets 180),
/// so a failure is this test's assertion rather than the runner's timeout.
async fn wait_long(ms: i32, mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..ms / 20 {
        if done() {
            return true;
        }
        wait(20).await;
    }
    done()
}

#[wasm_bindgen_test]
async fn rinchs_script_is_not_registered_over_an_apps_own_worker() {
    rinch::init_logging();
    unregister_scope(SCOPE).await;
    register_outside_rinch(APP_SW).await;
    watch_page(None, None);
    // The app names rinch's file, in the folder its own worker holds.
    set_service_worker(RINCH_SW);
    let log = Log::default();
    let handle = log
        .notification("scope refused")
        .action("a", "A", log.action("a"))
        .show()
        .unwrap();
    // Refused, with a warning: the page shows it, without its button.
    let shown = wait_long(14_000, || seen_count() == 1).await;
    let title = shown.then(|| seen_at(0).title());
    let scripts = scripts_in(SCOPE).await;
    let in_worker = titles_in(SCOPE).await;
    handle.close();
    restore_page();
    scope_clear(SCOPE).await;
    unregister_scope(SCOPE).await;
    assert!(
        shown,
        "the page never showed it; the scope runs {scripts:?} and shows {in_worker:?}"
    );
    assert_eq!(title.as_deref(), Some("scope refused"));
    // The app's worker still holds the scope, alone.
    assert_eq!(scripts.len(), 1, "{scripts:?}");
    assert!(scripts[0].ends_with(APP_SW), "{scripts:?}");
    assert!(in_worker.is_empty(), "{in_worker:?}");
}

#[wasm_bindgen_test]
async fn a_new_url_of_rinchs_script_updates_the_scope() {
    rinch::init_logging();
    unregister_scope(SCOPE).await;
    // An earlier release named `?v=1`; this one names `?v=2`.
    register_outside_rinch(&format!("{RINCH_SW}?v=1")).await;
    watch_worker_shows();
    watch_page(None, None);
    let v2 = format!("{RINCH_SW}?v=2");
    set_service_worker(&v2);
    let log = Log::default();
    let handle = log
        .notification("scope updated")
        .action("a", "A", log.action("a"))
        .show()
        .unwrap();
    let settled = wait_long(14_000, || worker_settled("scope updated")).await;
    let in_worker = titles_in(SCOPE).await;
    let scripts = scripts_in(SCOPE).await;
    let page_shown = seen_count();
    handle.close();
    restore_page();
    scope_clear(SCOPE).await;
    unregister_scope(SCOPE).await;
    assert!(
        settled,
        "rinch never showed it in the worker; {:?}",
        log.get()
    );
    assert_eq!(in_worker, ["scope updated"]);
    assert_eq!(page_shown, 0);
    // The scope runs (or is about to run) the new URL.
    assert!(scripts[0].ends_with(&v2), "{scripts:?}");
}

//! The service worker that gives browser notifications their action buttons
//! (issue #3372): the script rinch ships, and the URL an app serves it at.
//!
//! These two items exist on every target, so an app calls
//! [`set_service_worker`] without a `cfg`, and a native build step or server
//! can write out [`SERVICE_WORKER_SCRIPT`]. Only the browser backend reads the
//! URL.

use std::sync::Mutex;

/// rinch's notification service worker, the file
/// `crates/rinch/assets/rinch-notifications-sw.js`.
///
/// In the browser a notification's action buttons, and their presses, belong
/// to a service worker: a page cannot draw them. This script reports a click,
/// a button press or a dismissal back to the page that showed the
/// notification. Serve it from the app's own origin, then name its URL with
/// [`set_service_worker`]. There are two ways to ship it:
///
/// - **As a file of its own.** Put `rinch-notifications-sw.js` next to the
///   app's `index.html`: copy it from rinch's source (the `assets` folder of
///   the `rinch` crate) into the folder the site is served from, or have a
///   build step write this constant there. Then call
///   `set_service_worker("rinch-notifications-sw.js")`.
/// - **Inside the app's own service worker.** Add
///   `importScripts("rinch-notifications-sw.js")` at its top and pass that
///   worker's URL. The script handles only the notifications rinch showed and
///   leaves the rest to the app's listeners.
///
/// The script keeps no state and never calls `skipWaiting`. A service worker
/// controls the pages within its scope, which is the folder its URL is in, so
/// putting it next to `index.html` scopes it to the app. rinch does not need
/// the page to be controlled by it.
pub const SERVICE_WORKER_SCRIPT: &str = include_str!("../../assets/rinch-notifications-sw.js");

static URL: Mutex<Option<String>> = Mutex::new(None);

/// Names the URL of the service worker that shows notifications in the
/// browser, so that they can carry [`action`](super::Notification::action)
/// buttons ([`SERVICE_WORKER_SCRIPT`] says how to ship it). The URL is
/// relative to the page.
///
/// rinch registers the worker the first time a notification is shown, or
/// when [`query_capabilities`](super::query_capabilities) is called, and
/// reuses a registration that already runs that script. Call it before the
/// first `show`; a later call applies to the notifications shown after it.
/// Without it, browser notifications show without buttons. If the worker
/// cannot be registered, notifications fall back to the same, with a
/// `tracing::warn!`. That includes a URL in a folder whose scope another
/// service worker holds, unless that worker answers as rinch's (an earlier
/// URL of rinch's script, or a worker that imports it): rinch never replaces
/// an app's own worker.
///
/// It does nothing off the browser.
pub fn set_service_worker(url: impl Into<String>) {
    *URL.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.into());
}

/// The URL [`set_service_worker`] named, if it was called.
#[cfg_attr(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code)
)]
pub(crate) fn url() -> Option<String> {
    URL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

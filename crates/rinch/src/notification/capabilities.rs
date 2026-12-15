//! What the platform, or the notification server running now, can do
//! ([`query_capabilities`], issue #3307).
//!
//! Linux has to ask the server (`GetCapabilities` over D-Bus), so the answer
//! comes later, on the main thread, like every other report of this module.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::{Backend, NotificationError, Owned};

/// What notifications can do here ([`query_capabilities`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Capabilities {
    /// Whether [`Notification::action`](super::Notification::action) buttons
    /// are shown and reported. Where it is `false` a notification with actions
    /// still shows, with its body click ([`on_click`](super::Notification::on_click))
    /// only, and its action callbacks never run.
    pub actions: bool,
    /// The most action buttons the platform shows on one notification, where
    /// it has a fixed, known limit: `Some(5)` on Windows, where rinch keeps the
    /// first 5 in call order and drops the rest with a `tracing::warn!`.
    /// `None` on Linux (the specification gives a server no way to report a
    /// limit; one that draws fewer chooses which to show, usually the first)
    /// and on macOS (Apple documents none). In the browser, with a service
    /// worker ([`set_service_worker`](super::set_service_worker)), the
    /// browser's own `Notification.maxActions` (2 in Chrome), rinch again
    /// keeping the first that many; `actions` is `false` there without a
    /// worker, or where the browser shows none.
    pub max_actions: Option<usize>,
}

impl Capabilities {
    /// A platform that shows no action buttons.
    #[cfg_attr(
        not(any(
            target_os = "linux",
            all(target_arch = "wasm32", target_os = "unknown"),
            test
        )),
        allow(dead_code)
    )]
    pub(crate) const NO_ACTIONS: Capabilities = Capabilities {
        actions: false,
        max_actions: None,
    };

    /// A platform that shows up to `max` action buttons (`None`: no fixed limit).
    #[cfg_attr(
        not(any(
            target_os = "linux",
            windows,
            target_os = "macos",
            all(target_arch = "wasm32", target_os = "unknown"),
            test
        )),
        allow(dead_code)
    )]
    pub(crate) const fn with_actions(max: Option<usize>) -> Capabilities {
        Capabilities {
            actions: true,
            max_actions: max,
        }
    }
}

/// How a backend answers a capability query: from any thread, once. A reply
/// dropped unanswered (a worker that died with it queued) answers an error,
/// so the query is never left waiting and its callback never leaks.
pub(crate) struct Reply(Option<ReplyFn>);

/// The query's continuation, called once with the backend's answer.
type ReplyFn = Box<dyn FnOnce(Result<Capabilities, NotificationError>) + Send>;

impl Reply {
    pub(crate) fn new(
        f: impl FnOnce(Result<Capabilities, NotificationError>) + Send + 'static,
    ) -> Self {
        Reply(Some(Box::new(f)))
    }

    /// Answer the query.
    pub(crate) fn send(mut self, caps: Result<Capabilities, NotificationError>) {
        if let Some(f) = self.0.take() {
            f(caps);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f(Err(NotificationError::Platform(
                "the notification backend stopped before answering".into(),
            )));
        }
    }
}

/// How an answer gets to the main thread: [`rinch_core::dispatch_main_callback`]
/// in production, inline in tests.
pub(crate) type Hop = fn(Box<dyn FnOnce() + Send>);

/// Ask what notifications can do here, and run `f` with the answer on the main
/// thread, in one batch.
///
/// - **Linux:** the running notification server's `GetCapabilities`; `actions`
///   is whether it lists `actions` (KDE and GNOME do, dunst does through its
///   context menu, some minimal servers do not). Ask again after the server
///   may have changed: the answer is the server's at the time of the query.
///   Through the notification portal (a Flatpak, see the
///   [module docs](super#flatpak-the-notification-portal)) `actions: true`
///   once the portal answers: it takes buttons on every version and has no way
///   to say whether the desktop draws them.
/// - **Windows:** `actions: true`, `max_actions: Some(5)`.
/// - **macOS:** `actions: true` (inside an `.app` bundle; outside one the
///   answer is the [`NotificationError::Unsupported`] that `show` gives). It
///   says what the platform can show, not whether the user has allowed this
///   app notifications: a refusal arrives through
///   [`on_error`](super::Notification::on_error) when one is shown.
/// - **Elsewhere:** the `Err` [`Notification::show`](super::Notification::show)
///   would return.
///
/// Like the notification callbacks, `f` follows the #183 lifetime rule: asked
/// during a component's render, it is not called once that component has
/// unmounted. It is always called later, never before this returns.
pub fn query_capabilities(f: impl FnOnce(Result<Capabilities, NotificationError>) + 'static) {
    // The browser drains no main-thread queue: its answer comes from a
    // microtask on the page's own thread.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let hop: Hop = super::backend::web::hop;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let hop: Hop = rinch_core::dispatch_main_callback;
    query_with(super::backend::current(), hop, f);
}

type Answer = Owned<dyn Fn(Result<Capabilities, NotificationError>)>;

thread_local! {
    static PENDING: RefCell<HashMap<u64, Answer>> = RefCell::new(HashMap::new());
}

static NEXT_QUERY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) fn query_with(
    backend: Result<&'static dyn Backend, NotificationError>,
    hop: Hop,
    f: impl FnOnce(Result<Capabilities, NotificationError>) + 'static,
) {
    let once = RefCell::new(Some(f));
    let cb: Rc<dyn Fn(Result<Capabilities, NotificationError>)> = Rc::new(move |caps| {
        if let Some(f) = once.borrow_mut().take() {
            f(caps);
        }
    });
    let qid = NEXT_QUERY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        // A query whose component is gone will never be wanted.
        p.retain(|_, a| !a.is_dead());
        p.insert(qid, Owned::new(cb));
    });
    let reply = Reply::new(move |caps| hop(Box::new(move || answer(qid, caps))));
    match backend {
        Ok(b) => b.capabilities(reply),
        Err(e) => reply.send(Err(e)),
    }
}

/// Run query `qid`'s callback, on the main thread.
fn answer(qid: u64, caps: Result<Capabilities, NotificationError>) {
    let Some(cb) = PENDING.with(|p| p.borrow_mut().remove(&qid)) else {
        return;
    };
    cb.invoke(|f| f(caps));
}

#[cfg(all(test, not(all(target_arch = "wasm32", target_os = "unknown"))))]
pub(crate) fn pending_queries() -> usize {
    PENDING.with(|p| p.borrow().len())
}

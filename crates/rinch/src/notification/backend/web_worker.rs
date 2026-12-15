//! The browser's service worker for notifications (issue #3372): registering
//! the script [`set_service_worker`](crate::notification::set_service_worker)
//! names, and hearing its reports.
//!
//! The worker (`assets/rinch-notifications-sw.js`) posts
//! `{ rinchNotification: 1, page, id, event, action }` to every window of the
//! origin; this page's listener keeps the reports whose `page` is its own
//! token and hands them to [`super::web::worker_event`].
//!
//! The registration is looked up once per script URL: an existing
//! registration running that script is reused, otherwise the script is
//! registered. Either way rinch waits until the registration has an active
//! worker (not `navigator.serviceWorker.ready`, which waits for a worker that
//! controls *this* page, and one whose scope does not cover the page never
//! does).
//!
//! **The ping** ([`ping`]): rinch's script answers `{ rinchPing: 1 }` on a
//! `MessagePort` with `{ rinchPong: 1, client }`. rinch asks twice:
//!
//! - **Before registering over another worker** (#3522). A scope holds one
//!   worker, so registering the script where a different script already
//!   holds the scope replaces that worker. rinch does it only if the worker
//!   there answers: an earlier release of rinch's script (`sw.js?v=1` before
//!   `sw.js?v=2`), or an app worker that imports it. A worker that does not
//!   answer is the app's own, and rinch leaves it, refusing the URL with a
//!   warning; notifications then show from the page, without buttons.
//! - **Once the worker is active**, for this page's client id (#3521), which
//!   goes in each notification's data so the worker focuses the very tab
//!   that showed it.

use std::cell::{Cell, RefCell};

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{ServiceWorker, ServiceWorkerContainer, ServiceWorkerRegistration};

use super::web::{action_event, js_message, page, worker_event};
use crate::notification::{DismissReason, Event};

thread_local! {
    /// The registration found for a script URL (absolute), once it is active.
    static REGISTRATION: RefCell<Option<(String, ServiceWorkerRegistration)>> =
        const { RefCell::new(None) };
    /// Whether the page's message listener is installed.
    static LISTENING: Cell<bool> = const { Cell::new(false) };
    /// A script URL (absolute) refused because its scope belongs to a worker
    /// that is not rinch's, and why: asked once per page, not on every show.
    static REFUSED: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    /// This page's client id, as a worker's answer to the ping named it.
    static CLIENT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// How long rinch waits for a worker to answer its ping. An idle worker is
/// started by the message, so the wait covers its start-up (script fetch,
/// evaluation, any `importScripts`), which a slow device can stretch to
/// seconds. Waiting too little would refuse rinch's own worker and take the
/// buttons away; waiting long only delays the first notification of a page
/// whose app registered rinch's script over its own worker, which then shows
/// without buttons anyway.
const PING_TIMEOUT_MS: i32 = 10_000;

/// This page's client id, once a worker has answered the ping: the id the
/// worker's `clients.get` finds this tab by.
pub(super) fn client_id() -> Option<String> {
    CLIENT.with(|c| c.borrow().clone())
}

/// The active registration of the configured worker: `None` when the app
/// named none, `Err` when it cannot be had (no service workers here, the
/// script failed to load or install).
pub(super) async fn registration() -> Option<Result<ServiceWorkerRegistration, String>> {
    let url = crate::notification::service_worker::url()?;
    Some(register(&url).await)
}

async fn register(url: &str) -> Result<ServiceWorkerRegistration, String> {
    let window = web_sys::window().ok_or("no window")?;
    let href = window.location().href().map_err(|e| js_message(&e))?;
    let script = web_sys::Url::new_with_base(url, &href)
        .map_err(|e| format!("{url}: {}", js_message(&e)))?
        .href();
    let cached = REGISTRATION.with(|r| {
        r.borrow()
            .as_ref()
            .filter(|(u, _)| *u == script)
            .map(|(_, reg)| reg.clone())
    });
    if let Some(reg) = cached {
        return Ok(reg);
    }
    let refused = REFUSED.with(|r| {
        r.borrow()
            .as_ref()
            .filter(|(u, _)| *u == script)
            .map(|(_, why)| why.clone())
    });
    if let Some(why) = refused {
        return Err(why);
    }
    let navigator = window.navigator();
    // Absent in an insecure context, and in some private windows.
    if !js_sys::Reflect::has(&navigator, &"serviceWorker".into()).unwrap_or(false) {
        return Err("this browser offers no service workers here".into());
    }
    let container = navigator.service_worker();
    listen(&container);
    let reg = match existing(&container, &script).await? {
        Some(reg) => reg,
        None => {
            if let Err(why) = scope_is_free(&container, &script).await? {
                REFUSED.with(|r| *r.borrow_mut() = Some((script, why.clone())));
                return Err(why);
            }
            JsFuture::from(container.register(url))
                .await
                .map_err(|e| format!("registering {script}: {}", js_message(&e)))?
                .unchecked_into()
        }
    };
    wait_active(&reg).await?;
    if client_id().is_none()
        && let Some(active) = reg.active()
        && !ping(&active).await
    {
        tracing::warn!(
            "the service worker {} did not answer rinch's ping: unless it imports \
             rinch-notifications-sw.js, it will not report clicks or button presses",
            active.script_url()
        );
    }
    REGISTRATION.with(|r| *r.borrow_mut() = Some((script, reg.clone())));
    Ok(reg)
}

/// Whether `script` may be registered: `Ok(Err(why))` when the scope it
/// would get (its folder) is held by a worker of another script that does
/// not answer rinch's ping, so registering would replace the app's own
/// worker (#3522). A worker that answers is rinch's, or imports it: then the
/// registration is an update, as when `sw.js?v=2` follows `sw.js?v=1`.
async fn scope_is_free(
    container: &ServiceWorkerContainer,
    script: &str,
) -> Result<Result<(), String>, String> {
    let scope = web_sys::Url::new_with_base("./", script)
        .map_err(|e| format!("{script}: {}", js_message(&e)))?
        .href();
    let all = JsFuture::from(container.get_registrations())
        .await
        .map_err(|e| js_message(&e))?;
    let all: js_sys::Array = all.unchecked_into();
    let holder = all
        .iter()
        .map(JsCast::unchecked_into::<ServiceWorkerRegistration>)
        .find(|reg| reg.scope() == scope)
        .and_then(|reg| {
            reg.active()
                .or_else(|| reg.waiting())
                .or_else(|| reg.installing())
        });
    let Some(holder) = holder else {
        return Ok(Ok(()));
    };
    if ping(&holder).await {
        return Ok(Ok(()));
    }
    Ok(Err(format!(
        "the scope {scope} belongs to the service worker {}, which did not answer as \
         rinch's, and registering {script} there would replace it; add \
         importScripts(\"rinch-notifications-sw.js\") to that worker and pass its URL \
         to set_service_worker instead",
        holder.script_url()
    )))
}

/// Ping `worker` (see the module's docs): `true` if it answered as rinch's
/// within [`PING_TIMEOUT_MS`], noting the client id it named. Other messages
/// on the port (an app listener that answers every port) are not an answer:
/// the wait goes on for a pong.
async fn ping(worker: &ServiceWorker) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Ok(channel) = web_sys::MessageChannel::new() else {
        return false;
    };
    let port = channel.port1();
    let mut on_message = None;
    let mut timer = None;
    let answered = js_sys::Promise::new(&mut |resolve, _| {
        let pong = resolve.clone();
        let handler =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |m: web_sys::MessageEvent| {
                let data = m.data();
                let marker = js_sys::Reflect::get(&data, &"rinchPong".into()).ok();
                if data.is_object() && marker.and_then(|v| v.as_f64()).is_some() {
                    let _ = pong.call1(&JsValue::NULL, &data);
                }
            });
        port.set_onmessage(Some(handler.as_ref().unchecked_ref()));
        on_message = Some(handler);
        // Resolved with `undefined`: no answer.
        timer = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, PING_TIMEOUT_MS)
            .ok();
    });
    let msg = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&msg, &"rinchPing".into(), &1.into());
    let sent = worker
        .post_message_with_transferable(&msg, &js_sys::Array::of1(&channel.port2()))
        .is_ok();
    let answer = if sent {
        JsFuture::from(answered).await.ok()
    } else {
        None
    };
    if let Some(t) = timer {
        window.clear_timeout_with_handle(t);
    }
    port.set_onmessage(None);
    port.close();
    drop(on_message);
    let Some(answer) = answer.filter(JsValue::is_object) else {
        return false;
    };
    let client = js_sys::Reflect::get(&answer, &"client".into())
        .ok()
        .and_then(|c| c.as_string())
        .filter(|c| !c.is_empty());
    if let Some(client) = client {
        CLIENT.with(|c| *c.borrow_mut() = Some(client));
    }
    true
}

/// A registration of the origin that already runs (or installs) `script`.
async fn existing(
    container: &ServiceWorkerContainer,
    script: &str,
) -> Result<Option<ServiceWorkerRegistration>, String> {
    let all = JsFuture::from(container.get_registrations())
        .await
        .map_err(|e| js_message(&e))?;
    let all: js_sys::Array = all.unchecked_into();
    Ok(all
        .iter()
        .map(JsCast::unchecked_into::<ServiceWorkerRegistration>)
        .find(|reg| {
            [reg.active(), reg.waiting(), reg.installing()]
                .into_iter()
                .flatten()
                .any(|w| w.script_url() == script)
        }))
}

/// Wait until `reg`'s active worker has finished activating.
async fn wait_active(reg: &ServiceWorkerRegistration) -> Result<(), String> {
    use web_sys::ServiceWorkerState as State;
    loop {
        let worker = match reg.active() {
            Some(w) if w.state() == State::Activated => return Ok(()),
            // `activating`: it becomes `activated` (or `redundant`) next.
            Some(w) => w,
            None => reg
                .installing()
                .or_else(|| reg.waiting())
                .ok_or_else(|| "the service worker registration has no worker".to_string())?,
        };
        state_change(&worker).await;
        if worker.state() == State::Redundant && reg.active().is_none() {
            return Err(format!(
                "the service worker {} failed to install",
                worker.script_url()
            ));
        }
    }
}

/// The next `statechange` of `worker`.
async fn state_change(worker: &ServiceWorker) {
    let changed = js_sys::Promise::new(&mut |resolve, _| {
        let once = web_sys::AddEventListenerOptions::new();
        once.set_once(true);
        let _ = worker.add_event_listener_with_callback_and_add_event_listener_options(
            "statechange",
            &resolve,
            &once,
        );
    });
    let _ = JsFuture::from(changed).await;
}

/// Install the page's listener for the worker's reports, once per page.
fn listen(container: &ServiceWorkerContainer) {
    if LISTENING.with(|l| l.replace(true)) {
        return;
    }
    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(|m: web_sys::MessageEvent| {
            if let Some((id, ev)) = report(&m.data()) {
                worker_event(id, ev);
            }
        });
    let _ =
        container.add_event_listener_with_callback("message", on_message.as_ref().unchecked_ref());
    // A container holds its messages until `onmessage` is set or this is
    // called; `addEventListener` alone does not start them.
    if let Ok(start) = js_sys::Reflect::get(container, &"startMessages".into())
        && let Some(start) = start.dyn_ref::<js_sys::Function>()
    {
        let _ = start.call0(container);
    }
    // The page's only listener, for the page's life.
    on_message.forget();
}

/// The notification and event a worker message reports, if it is one of this
/// page's.
fn report(data: &JsValue) -> Option<(u64, Event)> {
    let get = |k: &str| js_sys::Reflect::get(data, &k.into()).ok();
    if !data.is_object() || get("rinchNotification")?.as_f64()? != 1.0 {
        return None;
    }
    if get("page")?.as_string()? != page() {
        return None;
    }
    let id = get("id")?.as_f64()?;
    if !(id >= 1.0 && id.fract() == 0.0 && id <= 9_007_199_254_740_991.0) {
        return None;
    }
    let ev = match get("event")?.as_string()?.as_str() {
        "click" => action_event(&get("action")?.as_string().unwrap_or_default())?,
        "close" => Event::Dismissed(DismissReason::Dismissed),
        _ => return None,
    };
    Some((id as u64, ev))
}

/// Close the worker's notification tagged `tag`, if the browser still shows
/// it.
pub(super) async fn close_tag(reg: ServiceWorkerRegistration, tag: String) {
    let Ok(listed) = reg.get_notifications() else {
        return;
    };
    let Ok(shown) = JsFuture::from(listed).await else {
        return;
    };
    let shown: js_sys::Array = shown.unchecked_into();
    for note in shown.iter() {
        let note: web_sys::Notification = note.unchecked_into();
        if note.tag().as_deref() == Some(tag.as_str()) {
            note.close();
        }
    }
}

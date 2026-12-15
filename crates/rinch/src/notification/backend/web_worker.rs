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
    let navigator = window.navigator();
    // Absent in an insecure context, and in some private windows.
    if !js_sys::Reflect::has(&navigator, &"serviceWorker".into()).unwrap_or(false) {
        return Err("this browser offers no service workers here".into());
    }
    let container = navigator.service_worker();
    listen(&container);
    let reg = match existing(&container, &script).await? {
        Some(reg) => reg,
        None => JsFuture::from(container.register(url))
            .await
            .map_err(|e| format!("registering {script}: {}", js_message(&e)))?
            .unchecked_into(),
    };
    wait_active(&reg).await?;
    // A worker of the same scope that runs another script (the app's own)
    // stays active, and the browser hands it the notification events; it has
    // no rinch handlers, so no report would ever come.
    // A worker of another script that took the scope meanwhile stays
    // active, and the browser hands it the notification events; it has no
    // rinch handlers, so no report would ever come.
    let active = reg.active().map(|w| w.script_url()).unwrap_or_default();
    if active != script {
        return Err(other_worker(&script, &active));
    }
    REGISTRATION.with(|r| *r.borrow_mut() = Some((script, reg.clone())));
    Ok(reg)
}

/// A registration of the origin that already runs (or installs) `script`.
/// `Err` when the scope `script` would get (its folder) already belongs to
/// another script: registering would replace that worker, the app's own.
async fn existing(
    container: &ServiceWorkerContainer,
    script: &str,
) -> Result<Option<ServiceWorkerRegistration>, String> {
    let all = JsFuture::from(container.get_registrations())
        .await
        .map_err(|e| js_message(&e))?;
    let all: Vec<ServiceWorkerRegistration> = js_sys::Array::from(&all)
        .iter()
        .map(JsCast::unchecked_into)
        .collect();
    let scripts = |reg: &ServiceWorkerRegistration| {
        [reg.active(), reg.waiting(), reg.installing()]
            .into_iter()
            .flatten()
            .map(|w| w.script_url())
            .collect::<Vec<_>>()
    };
    if let Some(reg) = all
        .iter()
        .find(|reg| scripts(reg).iter().any(|s| s == script))
    {
        return Ok(Some(reg.clone()));
    }
    let scope = web_sys::Url::new_with_base("./", script)
        .map_err(|e| js_message(&e))?
        .href();
    if let Some(other) = all
        .iter()
        .find(|reg| reg.scope() == scope)
        .and_then(|reg| scripts(reg).into_iter().next())
    {
        return Err(other_worker(script, &other));
    }
    Ok(None)
}

/// Why rinch will not use `script`: `other` holds its scope.
fn other_worker(script: &str, other: &str) -> String {
    format!(
        "the service worker {other} already holds the scope of {script}; add \
         importScripts(\"{script}\") to that worker and pass its URL to \
         set_service_worker instead"
    )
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

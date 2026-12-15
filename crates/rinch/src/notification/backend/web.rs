//! The browser: the Notifications API (issue #3372).
//!
//! Everything runs on the page's own thread. Nothing drains the main-thread
//! queue in a browser, so a report reaches [`deliver`] straight from the
//! browser's event or a microtask ([`hop`]), never from inside a borrow of
//! this module's state.
//!
//! - **Permission** is read on every `show`: `granted` shows; `denied`
//!   reports [`NotificationError::PermissionDenied`]; `default` asks
//!   (`Notification.requestPermission()`, called during `show` itself so a
//!   click handler's user activation still holds), then reads it again.
//! - **With a service worker** ([`super::web_worker`]) the worker shows it
//!   (`ServiceWorkerRegistration.showNotification`), with its action buttons,
//!   and reports clicks, presses and dismissals back by message.
//! - **Without one** the page shows it (`new Notification`), without buttons:
//!   a page's notification cannot carry any.
//!
//! A notification is found again by its tag, `rinch-<page>-<id>`, where
//! `<page>` is a token drawn once per page load, so another tab of the same
//! app (which shares the worker) never takes this page's reports.

use std::cell::RefCell;
use std::collections::HashMap;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Notification as WebNotification, NotificationOptions, NotificationPermission};

use super::web_worker;
use crate::notification::{
    Backend, Capabilities, DismissReason, Event, NotificationError, Reply, Request, deliver,
};

/// The prefix of the action keys rinch gives buttons, so an app's action id
/// never reaches the browser.
const ACTION_PREFIX: &str = "rinch-action-";

/// The browser backend. Its state is the page's ([`LIVE`]), so the struct
/// holds nothing and is `Send + Sync` as the backend slot needs.
pub(crate) struct WebBackend;

/// A notification rinch has shown, or is about to.
enum Live {
    /// Waiting for permission or for the service worker.
    Pending,
    /// Shown by the page.
    Page(PageNote),
    /// Shown by this service worker registration; found again there by its
    /// tag, even after `set_service_worker` names another.
    Worker(web_sys::ServiceWorkerRegistration),
}

/// A page notification and the handlers it calls.
struct PageNote {
    note: WebNotification,
    _handlers: [Closure<dyn FnMut(web_sys::Event)>; 3],
}

impl PageNote {
    /// Detach the handlers, so no later event (the close after a click)
    /// reaches a dropped closure, then close it.
    fn retire(self) {
        self.note.set_onclick(None);
        self.note.set_onclose(None);
        self.note.set_onerror(None);
        self.note.close();
    }
}

thread_local! {
    static LIVE: RefCell<HashMap<u64, Live>> = RefCell::new(HashMap::new());
    static PAGE: String = page_token();
}

/// This page load's token: different in every tab, and after a reload.
fn page_token() -> String {
    let a = (js_sys::Math::random() * 4_294_967_296.0) as u64;
    let b = (js_sys::Math::random() * 4_294_967_296.0) as u64;
    format!("{a:08x}{b:08x}")
}

/// This page load's token ([`page_token`]).
pub(super) fn page() -> String {
    PAGE.with(Clone::clone)
}

/// The tag of notification `id`.
pub(super) fn tag(id: u64) -> String {
    format!("rinch-{}-{id}", page())
}

/// The browser's key for button `index`.
pub(super) fn action_key(index: usize) -> String {
    format!("{ACTION_PREFIX}{index}")
}

/// The event an action key names: `""` is the body, anything not rinch's is
/// nothing.
pub(super) fn action_event(action: &str) -> Option<Event> {
    if action.is_empty() {
        return Some(Event::Clicked);
    }
    let i = action.strip_prefix(ACTION_PREFIX)?;
    // `parse` takes a `+`; rinch never writes one, nor a leading zero.
    if i.is_empty() || !i.bytes().all(|b| b.is_ascii_digit()) || (i.len() > 1 && i.starts_with('0'))
    {
        return None;
    }
    i.parse().ok().map(Event::Action)
}

/// Run `f` in a microtask: soon, but never inside the caller's borrows.
/// (`spawn_local` polls a new task from its microtask queue, never in place.)
pub(crate) fn hop(f: Box<dyn FnOnce() + Send>) {
    wasm_bindgen_futures::spawn_local(async move { f() });
}

fn deliver_later(id: u64, ev: Event) {
    hop(Box::new(move || deliver(id, ev)));
}

/// The text of a JavaScript exception or rejection.
pub(super) fn js_message(e: &JsValue) -> String {
    if let Some(err) = e.dyn_ref::<js_sys::Error>() {
        return String::from(err.message());
    }
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// An icon as a `data:` URL, which both a page and a worker notification take.
pub(crate) fn write_icon(png: &[u8]) -> Result<String, String> {
    let window = web_sys::window().ok_or("no window")?;
    // `btoa` takes a "binary string": one char per byte.
    let binary: String = png.iter().map(|&b| char::from(b)).collect();
    let b64 = window.btoa(&binary).map_err(|e| js_message(&e))?;
    Ok(format!("data:image/png;base64,{b64}"))
}

/// The browser's Notifications API, if this page has it: a window, a secure
/// context (`https:`, or `localhost`) and the `Notification` interface.
fn notification_api() -> Result<web_sys::Window, NotificationError> {
    let window = web_sys::window()
        .ok_or_else(|| NotificationError::Unsupported("no window (a worker?)".into()))?;
    if !window.is_secure_context() {
        return Err(NotificationError::Unsupported(
            "the page is not a secure context (https: or localhost)".into(),
        ));
    }
    if !js_sys::Reflect::has(&window, &"Notification".into()).unwrap_or(false) {
        return Err(NotificationError::Unsupported(
            "this browser has no Notification API".into(),
        ));
    }
    Ok(window)
}

/// The most buttons the browser draws (`Notification.maxActions`, `0` where
/// it does not say).
fn max_actions() -> usize {
    let global = js_sys::Reflect::get(&js_sys::global(), &"Notification".into());
    global
        .and_then(|n| js_sys::Reflect::get(&n, &"maxActions".into()))
        .ok()
        .and_then(|m| m.as_f64())
        .filter(|m| m.is_finite() && *m > 0.0)
        .map_or(0, |m| m as usize)
}

/// Take notification `id` out of the live set if it is still pending: `false`
/// means it was closed meanwhile (and `close` has reported that).
fn take_pending(id: u64) -> bool {
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        match l.get(&id) {
            Some(Live::Pending) => l.remove(&id).is_some(),
            _ => false,
        }
    })
}

fn is_pending(id: u64) -> bool {
    LIVE.with(|l| matches!(l.borrow().get(&id), Some(Live::Pending)))
}

/// Mark a pending notification shown. `Err` hands `live` back: it was closed
/// meanwhile.
fn settle(id: u64, live: Live) -> Result<(), Live> {
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        match l.get_mut(&id) {
            Some(slot @ Live::Pending) => {
                *slot = live;
                Ok(())
            }
            _ => Err(live),
        }
    })
}

/// The worker's report about notification `id`, delivered if rinch still
/// knows it. (A click is not followed by a close report: the browser fires
/// `notificationclose` only for the user's own dismissal.)
pub(super) fn worker_event(id: u64, ev: Event) {
    let known = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        match l.get(&id) {
            Some(Live::Worker(_) | Live::Pending) => l.remove(&id).is_some(),
            _ => false,
        }
    });
    if known {
        deliver(id, ev);
    }
}

impl Backend for WebBackend {
    fn show(&self, req: Request) -> Result<(), NotificationError> {
        notification_api()?;
        let asked = match WebNotification::permission() {
            NotificationPermission::Granted => None,
            NotificationPermission::Denied => {
                deliver_later(req.id, Event::Failed(NotificationError::PermissionDenied));
                return Ok(());
            }
            // Asked now, while a click's user activation holds.
            _ => Some(
                WebNotification::request_permission()
                    .map_err(|e| NotificationError::Platform(js_message(&e)))?,
            ),
        };
        LIVE.with(|l| l.borrow_mut().insert(req.id, Live::Pending));
        wasm_bindgen_futures::spawn_local(show_async(req, asked));
        Ok(())
    }

    fn close(&self, id: u64) {
        let Some(live) = LIVE.with(|l| l.borrow_mut().remove(&id)) else {
            return;
        };
        match live {
            // Its show finds it gone and shows nothing.
            Live::Pending => {}
            Live::Page(p) => p.retire(),
            Live::Worker(reg) => {
                wasm_bindgen_futures::spawn_local(web_worker::close_tag(reg, tag(id)))
            }
        }
        deliver_later(id, Event::Dismissed(DismissReason::Closed));
    }

    fn capabilities(&self, reply: Reply) {
        if let Err(e) = notification_api() {
            reply.send(Err(e));
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            let caps = match web_worker::registration().await {
                Some(Ok(_)) => match max_actions() {
                    0 => Capabilities::NO_ACTIONS,
                    max => Capabilities::with_actions(Some(max)),
                },
                _ => Capabilities::NO_ACTIONS,
            };
            reply.send(Ok(caps));
        });
    }
}

async fn show_async(req: Request, asked: Option<js_sys::Promise>) {
    let id = req.id;
    if let Some(asked) = asked {
        // The answer is read from `permission` below: a browser that ignores
        // the request (no user activation) resolves `default`, or rejects.
        let _ = wasm_bindgen_futures::JsFuture::from(asked).await;
        if WebNotification::permission() != NotificationPermission::Granted {
            if take_pending(id) {
                deliver(id, Event::Failed(NotificationError::PermissionDenied));
            }
            return;
        }
    }
    if !is_pending(id) {
        return;
    }
    let opts = NotificationOptions::new();
    opts.set_body(&req.body);
    if let Some(icon) = &req.icon {
        opts.set_icon(icon);
    }
    match web_worker::registration().await {
        Some(Ok(reg)) => show_in_worker(&reg, &req, opts).await,
        Some(Err(why)) => {
            tracing::warn!(
                "notification {id}: the service worker is unavailable ({why}); \
                 the page shows it, without action buttons"
            );
            show_in_page(&req, &opts);
        }
        None => show_in_page(&req, &opts),
    }
}

async fn show_in_worker(
    reg: &web_sys::ServiceWorkerRegistration,
    req: &Request,
    opts: NotificationOptions,
) {
    let id = req.id;
    if !is_pending(id) {
        return;
    }
    let tag = tag(id);
    opts.set_tag(&tag);
    opts.set_data(&worker_data(id, req.wants_click));
    let max = max_actions();
    if req.actions.len() > max {
        tracing::warn!(
            "notification {id}: this browser shows {max} action buttons; \
             keeping the first {max} of {}",
            req.actions.len()
        );
    }
    let actions = js_sys::Array::new();
    for (i, label) in req.actions.iter().take(max).enumerate() {
        actions.push(&web_sys::NotificationAction::new(&action_key(i), label));
    }
    opts.set_actions(&actions);
    let shown = match reg.show_notification_with_options(&req.title, &opts) {
        Ok(p) => wasm_bindgen_futures::JsFuture::from(p).await.map(|_| ()),
        Err(e) => Err(e),
    };
    match shown {
        Ok(()) => {
            if settle(id, Live::Worker(reg.clone())).is_err() {
                // Closed while the browser showed it: close it there too.
                web_worker::close_tag(reg.clone(), tag).await;
            }
        }
        Err(e) => {
            if take_pending(id) {
                deliver(
                    id,
                    Event::Failed(NotificationError::Platform(js_message(&e))),
                );
            }
        }
    }
}

/// The `data` of a worker notification: what the worker script reads back,
/// `{rinch: {v: 1, page, id, focus, url, client?}}`.
fn worker_data(id: u64, focus: bool) -> JsValue {
    let r = js_sys::Object::new();
    let set = |k: &str, v: JsValue| {
        let _ = js_sys::Reflect::set(&r, &k.into(), &v);
    };
    set("v", 1.into());
    set("page", page().into());
    set("id", (id as f64).into());
    set("focus", focus.into());
    let url = web_sys::window().and_then(|w| w.location().href().ok());
    set("url", url.unwrap_or_default().into());
    // The worker focuses this tab by it (#3521); the URL is the fallback.
    if let Some(client) = web_worker::client_id() {
        set("client", client.into());
    }
    let data = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&data, &"rinch".into(), &r);
    data.into()
}

fn show_in_page(req: &Request, opts: &NotificationOptions) {
    let id = req.id;
    if !is_pending(id) {
        return;
    }
    if !req.actions.is_empty() {
        tracing::warn!(
            "notification {id}: the page shows it without its {} action buttons; \
             they need a service worker (rinch::notification::set_service_worker)",
            req.actions.len()
        );
    }
    let note = match WebNotification::new_with_options(&req.title, opts) {
        Ok(n) => n,
        Err(e) => {
            // Chrome on Android has no page notifications at all.
            if take_pending(id) {
                let why = format!(
                    "{} (a page notification; set_service_worker may help)",
                    js_message(&e)
                );
                deliver(id, Event::Failed(NotificationError::Platform(why)));
            }
            return;
        }
    };
    let focus = req.wants_click;
    let on_click = handler(id, move |p| {
        p.retire();
        if focus && let Some(w) = web_sys::window() {
            let _ = w.focus();
        }
        Event::Clicked
    });
    // The user, the browser's timeout, or a replacement: the page cannot tell.
    let on_close = handler(id, |p| {
        p.retire();
        Event::Dismissed(DismissReason::Unknown)
    });
    let on_error = handler(id, |p| {
        p.retire();
        Event::Failed(NotificationError::Platform(
            "the browser could not show the notification".into(),
        ))
    });
    note.set_onclick(Some(on_click.as_ref().unchecked_ref()));
    note.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    note.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    let page_note = PageNote {
        note,
        _handlers: [on_click, on_close, on_error],
    };
    if let Err(Live::Page(p)) = settle(id, Live::Page(page_note)) {
        p.retire();
    }
}

/// A page notification's event handler: if rinch still knows notification
/// `id`, take it out, let `then` retire it and name the event, and deliver
/// that.
fn handler(
    id: u64,
    then: impl Fn(PageNote) -> Event + 'static,
) -> Closure<dyn FnMut(web_sys::Event)> {
    Closure::new(move |_: web_sys::Event| {
        let taken = LIVE.with(|l| {
            let mut l = l.borrow_mut();
            match l.remove(&id) {
                Some(Live::Page(p)) => Some(p),
                Some(other) => {
                    l.insert(id, other);
                    None
                }
                None => None,
            }
        });
        if let Some(p) = taken {
            let ev = then(p);
            deliver(id, ev);
        }
    })
}

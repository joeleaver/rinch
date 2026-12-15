//! What the browser notification tests share (#3372): waiting, a log of
//! callbacks, and JavaScript hooks that watch the page's `Notification`s and
//! drive the test service worker (`notification_test_sw.js`).
//!
//! The permission comes from `crates/rinch/webdriver.json`, which grants
//! notifications to the test origin in both browsers. No test answers a
//! real permission prompt.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use rinch::notification::{DismissReason, Notification, NotificationError};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
const seen = [];
let original = null;

function base() {
  if (original === null) {
    original = window.Notification;
  }
  return original;
}

// Watch every page notification, keeping the browser's own Notification.
// `permission`, when given, replaces the browser's permission state, and
// `requestPermission` then answers `answer` and makes it the state.
export function watch_page(permission, answer) {
  const Base = base();
  window.__rinchAsked = 0;
  class Watched extends Base {
    constructor(title, options) {
      super(title, options);
      this.__rinchClosed = false;
      seen.push(this);
    }
    close() {
      this.__rinchClosed = true;
      super.close();
    }
  }
  if (permission) {
    let state = permission;
    Object.defineProperty(Watched, "permission", { get: () => state });
    Watched.requestPermission = () => {
      window.__rinchAsked += 1;
      state = answer;
      return Promise.resolve(answer);
    };
  }
  seen.length = 0;
  window.Notification = Watched;
}

export function restore_page() {
  window.Notification = base();
  seen.length = 0;
}

export function remove_notification_api() {
  base();
  delete window.Notification;
}

export function asked() {
  return window.__rinchAsked || 0;
}

export function seen_count() {
  return seen.length;
}

export function seen_at(i) {
  return seen[i];
}

export function closed(n) {
  return n.__rinchClosed;
}

export function fire(n, type) {
  n.dispatchEvent(new Event(type));
}

export function max_actions() {
  return base().maxActions || 0;
}

// The titles whose `showNotification` has settled, in order. Chrome's
// `getNotifications` drops a notification it is still showing (it keeps only
// those its display reports), so a test lists notifications only once every
// show it started has settled, never while one is in flight.
const settled = [];
let watching = false;

export function watch_worker_shows() {
  if (watching) {
    return;
  }
  watching = true;
  const show = ServiceWorkerRegistration.prototype.showNotification;
  ServiceWorkerRegistration.prototype.showNotification = function (title, options) {
    const p = show.call(this, title, options);
    const done = () => settled.push(title);
    p.then(done, done);
    return p;
  };
}

export function worker_settled(title) {
  return settled.includes(title);
}

async function worker(script) {
  const regs = await navigator.serviceWorker.getRegistrations();
  const reg = regs.find((r) => r.active && r.active.scriptURL.endsWith(script));
  if (!reg) {
    throw new Error(`no active service worker for ${script}`);
  }
  return reg.active;
}

// Post the test worker a command (JSON) and answer its reply.
export async function command(script, json) {
  const w = await worker(script);
  const channel = new MessageChannel();
  const answer = new Promise((resolve) => {
    channel.port1.onmessage = (e) => resolve(e.data);
  });
  w.postMessage(JSON.parse(json), [channel.port2]);
  const a = await answer;
  if (!a.ok) {
    throw new Error(a.error);
  }
  return a;
}

// Register `script` as the app's own worker and wait until it is active.
// Answers the script URL active in its scope afterwards.
export async function register_app_worker(script) {
  const reg = await navigator.serviceWorker.register(script);
  while (!(reg.active && reg.active.state === "activated")) {
    await new Promise((r) => setTimeout(r, 20));
  }
  return reg.active.scriptURL;
}

// The script URL active in the registration whose scope is `scope`, or "".
export async function active_in_scope(scope) {
  const url = new URL(scope, location.href).href;
  const reg = (await navigator.serviceWorker.getRegistrations()).find((r) => r.scope === url);
  return (reg && reg.active && reg.active.scriptURL) || "";
}

// The titles of the worker's notifications.
export async function titles(script) {
  const a = await command(script, JSON.stringify({ cmd: "list" }));
  return a.shown.map((n) => n.title);
}

// The worker notification titled `title`, or null.
export async function shown(script, title) {
  const a = await command(script, JSON.stringify({ cmd: "list" }));
  return a.shown.find((n) => n.title === title) || null;
}
"#)]
extern "C" {
    pub fn watch_page(permission: Option<String>, answer: Option<String>);
    pub fn restore_page();
    pub fn remove_notification_api();
    pub fn asked() -> u32;
    pub fn seen_count() -> u32;
    pub fn seen_at(i: u32) -> web_sys::Notification;
    pub fn closed(n: &web_sys::Notification) -> bool;
    pub fn fire(n: &web_sys::Notification, kind: &str);
    pub fn max_actions() -> u32;
    pub fn watch_worker_shows();
    pub fn worker_settled(title: &str) -> bool;
    #[wasm_bindgen(catch)]
    async fn command(script: &str, json: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn shown(script: &str, title: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn titles(script: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn register_app_worker(script: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn active_in_scope(scope: &str) -> Result<JsValue, JsValue>;
}

/// Register `script` as the app's own service worker, as an app would, and
/// answer the script URL then active in its scope.
pub async fn app_worker(script: &str) -> String {
    register_app_worker(script)
        .await
        .unwrap_or_else(|e| panic!("registering {script}: {e:?}"))
        .as_string()
        .unwrap_or_default()
}

/// The script URL active in the registration for `scope`, or `""`.
pub async fn active_script(scope: &str) -> String {
    active_in_scope(scope)
        .await
        .unwrap_or_else(|e| panic!("reading the registrations: {e:?}"))
        .as_string()
        .unwrap_or_default()
}

/// The titles of every notification the test worker shows.
pub async fn all_shown(script: &str) -> Vec<String> {
    let t = titles(script)
        .await
        .unwrap_or_else(|e| panic!("listing notifications: {e:?}"));
    js_sys::Array::from(&t)
        .iter()
        .map(|t| t.as_string().unwrap_or_default())
        .collect()
}

/// Post the test worker `json`; panics with its error.
pub async fn worker_command(script: &str, json: &str) {
    if let Err(e) = command(script, json).await {
        panic!("worker command {json}: {e:?}");
    }
}

/// The worker notification titled `title` (its `title`, `body`, `icon`, `tag`,
/// `data` and `actions`), or `None`.
pub async fn worker_shown(script: &str, title: &str) -> Option<JsValue> {
    let n = shown(script, title)
        .await
        .unwrap_or_else(|e| panic!("listing notifications: {e:?}"));
    (!n.is_null()).then_some(n)
}

/// A property of a JavaScript object.
pub fn prop(o: &JsValue, path: &str) -> JsValue {
    path.split('.').fold(o.clone(), |o, k| {
        js_sys::Reflect::get(&o, &k.into()).unwrap_or(JsValue::UNDEFINED)
    })
}

/// Let the browser run its timers and microtasks for `ms`.
pub async fn wait(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Wait up to ten seconds for `done` (a service worker installs in that).
pub async fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..1000 {
        if done() {
            return true;
        }
        wait(10).await;
    }
    done()
}

/// The callbacks a notification ran, in order.
#[derive(Clone, Default)]
pub struct Log(Rc<RefCell<Vec<String>>>);

impl Log {
    pub fn push(&self, s: impl Into<String>) {
        self.0.borrow_mut().push(s.into());
    }

    pub fn get(&self) -> Vec<String> {
        self.0.borrow().clone()
    }

    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// `title` with every callback logging here.
    pub fn notification(&self, title: &str) -> Notification {
        let (click, dismiss, error) = (self.clone(), self.clone(), self.clone());
        Notification::new(title)
            .on_click(move || click.push("click"))
            .on_dismiss(move |r: DismissReason| dismiss.push(format!("dismiss {r:?}")))
            .on_error(move |e: &NotificationError| error.push(format!("error {e:?}")))
    }

    /// An action callback logging `action <id>`.
    pub fn action(&self, id: &str) -> impl Fn() + 'static {
        let (log, id) = (self.clone(), id.to_string());
        move || log.push(format!("action {id}"))
    }
}

/// A one-pixel PNG.
pub const PIXEL_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

//! Operating-system notifications (feature `notifications`, issue #1522).
//!
//! ```ignore
//! use rinch::notification::Notification;
//!
//! Notification::new("Hotkey unavailable")
//!     .body("Ctrl+Alt+Space is taken by another app.")
//!     .icon_png(include_bytes!("icon.png"))
//!     .on_click(|| show_current_window())
//!     .show()?;
//! ```
//!
//! A notification can carry action buttons, each with its own callback
//! (issue #3307); the body click stays [`on_click`](Notification::on_click):
//!
//! ```ignore
//! Notification::new("Bob started a call")
//!     .body("standup · Rust Audio")
//!     .action("not-now", "Not now", || dismiss())
//!     .action("join", "Join", || join())
//!     .on_click(|| join())
//!     .show()?;
//! ```
//!
//! | Platform | Action buttons |
//! |---|---|
//! | Linux / BSD desktops | where the server lists the `actions` capability (KDE, GNOME; dunst in its context menu); others show the notification without them. Through the portal (a Flatpak), always sent; the desktop decides |
//! | Windows | toast buttons, at most 5 |
//! | macOS | `UNNotificationAction`s in a category rinch registers; shown when the user expands or hovers the banner |
//!
//! [`query_capabilities`] says, on the main thread, whether the platform (on
//! Linux, the server running now) shows them, so an app can keep an in-window
//! fallback where it does not.
//!
//! | Platform | Mechanism |
//! |---|---|
//! | Linux / BSD desktops | `org.freedesktop.Notifications` over D-Bus (KDE, GNOME, dunst, mako, …) |
//! | Linux, sandboxed (Flatpak) | the xdg-desktop-portal `org.freedesktop.portal.Notification` interface, when it answers (see below) |
//! | Windows | WinRT toast notifications (`Windows.UI.Notifications`) |
//! | macOS | `UNUserNotificationCenter` (UserNotifications); needs an app bundle |
//! | anything else (Android) | [`NotificationError::Unsupported`] from [`Notification::show`] |
//!
//! The feature does not build for `wasm32`: it brings in the workspace's
//! tokio, whose multi-threaded runtime has no wasm support.
//!
//! # Threads and callbacks
//!
//! [`Notification::show`] makes no IPC call on the calling thread: the D-Bus
//! and WinRT calls run on a worker thread of their own (started on the first
//! `show`), and macOS's calls are asynchronous already. The only work it does
//! in place is writing an [`icon_png`](Notification::icon_png) image to a
//! file, once per distinct image. Call `show` on the main (UI) thread — the
//! callbacks are `!Send` and are kept there.
//!
//! [`on_click`](Notification::on_click), the [`action`](Notification::action)
//! callbacks, [`on_dismiss`](Notification::on_dismiss)
//! and [`on_error`](Notification::on_error) run on the main thread, each in one
//! [`batch`](rinch_core::reactive::batch), delivered through
//! [`rinch_core::dispatch_main_callback`]. They follow the menu and tray
//! callbacks' lifetime rule (#183): a callback set while a component renders
//! belongs to that component and is not called once it has unmounted; one set
//! outside any render (from `main`, a timer) keeps app lifetime.
//!
//! # Errors are never silent
//!
//! What can be known without talking to the platform is the `Err` of
//! [`Notification::show`]: an unsupported platform, an unbundled macOS app.
//! What only the platform can answer — no notification daemon on the session
//! bus, the user refused permission (macOS), a toast Windows would not show —
//! arrives later on the main thread, through [`Notification::on_error`]; a
//! notification with no `on_error` logs it with `tracing::warn!`.
//!
//! # App identity
//!
//! The desktop files a notification under the application that sent it. rinch
//! names the app with the same identity its window carries:
//! [`WindowProps::app_id`](rinch_core::element::WindowProps) when the window
//! sets one, else the executable's file name (without `.exe` on Windows) — the
//! Wayland `app_id` derivation. [`set_app_id`] overrides it.
//!
//! - **Linux:** sent as the `desktop-entry` hint, so the server can show the
//!   app's icon and name from `<app id>.desktop`, and as `app_name` (the
//!   [`set_app_name`] display name, else the app id). No file is written.
//!   Through the portal neither is sent: the portal names the app by its
//!   Flatpak id.
//! - **Windows:** the AppUserModelID the toasts are created with. An unpackaged
//!   app's AUMID must be registered for Windows to show its toasts with a name;
//!   on the first `show` rinch writes
//!   `HKCU\Software\Classes\AppUserModelId\<AUMID>` with a `DisplayName`
//!   (never replacing a key that already exists — an installer's own
//!   registration wins). [`set_register_app`]`(false)` turns that off. No
//!   Start-menu shortcut is needed or created. A toast clicked in the Action
//!   Center **after the app has exited** does nothing: relaunching the app on
//!   click needs a COM activator, which rinch does not register.
//!   An AUMID may not contain spaces, so an executable named `My App.exe`
//!   needs [`set_app_id`] (`"com.example.MyApp"` is the usual shape); that
//!   also keeps two unpackaged apps with the same file name apart, since
//!   rinch never rewrites the other one's registration.
//! - **macOS:** the bundle identifier. An executable run outside an `.app`
//!   bundle has none, and the UserNotifications framework refuses it, so
//!   `show` answers [`NotificationError::Unsupported`] there.
//!
//! # Flatpak: the notification portal
//!
//! A Flatpak's bus proxy hides `org.freedesktop.Notifications` unless the
//! manifest grants it (`--talk-name`), so inside a Flatpak (`/.flatpak-info`
//! exists) rinch sends notifications through the xdg-desktop-portal
//! `Notification` interface instead, when the portal answers a `version` of
//! 1 or more; otherwise it uses the server as before (#3373). The environment
//! variable `RINCH_NOTIFICATION_BACKEND` overrides the choice: `portal` or
//! `freedesktop`. The API is the same either way; what differs:
//!
//! - The portal reports no expiry or user dismissal, so
//!   [`on_dismiss`](Notification::on_dismiss) runs only for
//!   [`NotificationHandle::close`] ([`DismissReason::Closed`]).
//! - The portal cannot be asked whether the desktop draws buttons, so
//!   [`query_capabilities`] answers `actions: true` there.
//! - The [`icon_png`](Notification::icon_png) image is sent as bytes, since
//!   the host cannot read the sandbox's files. The portal keeps only a square
//!   PNG of at most 512x512 pixels (and 4 MiB), and drops any other image
//!   without an error (rinch logs a warning); a notification the portal
//!   refuses as an invalid argument with an image is sent again without it
//!   (#3505).
//! - The portal keeps a notification after the app exits; a click on it then
//!   reaches no callback (rinch's actions do not activate the app).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rinch_core::reactive::{Owner, current_owner, unowned};

mod backend;
mod capabilities;
mod icon;
mod identity;

pub use capabilities::{Capabilities, query_capabilities};
pub use identity::{set_app_id, set_app_name, set_register_app};

pub(crate) use capabilities::Reply;
#[cfg(test)]
pub(crate) use capabilities::{pending_queries, query_with};
use icon::write_icon;
#[cfg(all(test, unix))]
pub(crate) use icon::write_icon_in;
pub(crate) use identity::app_id;
#[cfg(test)]
pub(crate) use identity::app_id_from_exe_path;
use identity::app_name;
#[cfg(windows)]
pub(crate) use identity::may_register_app;

#[cfg(test)]
mod tests;

/// Why a notification went away without being clicked
/// ([`Notification::on_dismiss`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DismissReason {
    /// It timed out.
    Expired,
    /// The user dismissed it.
    Dismissed,
    /// The app closed it ([`NotificationHandle::close`]).
    Closed,
    /// The platform gave no reason.
    Unknown,
}

/// What went wrong with a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotificationError {
    /// This platform, or this build of the app, cannot show notifications
    /// (no backend on the target, an unbundled macOS executable).
    Unsupported(String),
    /// Nothing is there to show it: no D-Bus session bus, or no notification
    /// server (`org.freedesktop.Notifications`) on it, or, for a sandboxed
    /// app sent to the portal, no notification portal.
    NoService(String),
    /// The user has refused this app notifications (macOS).
    PermissionDenied,
    /// The platform refused it for another reason.
    Platform(String),
}

impl std::fmt::Display for NotificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotificationError::Unsupported(m) => write!(f, "notifications are unsupported: {m}"),
            NotificationError::NoService(m) => write!(f, "no notification service: {m}"),
            NotificationError::PermissionDenied => {
                write!(f, "the user has not allowed this app to show notifications")
            }
            NotificationError::Platform(m) => write!(f, "the notification failed: {m}"),
        }
    }
}

impl std::error::Error for NotificationError {}

/// A notification to show. Build it, then call [`show`](Notification::show).
pub struct Notification {
    title: String,
    body: String,
    icon_png: Option<Vec<u8>>,
    on_click: Option<Owned<dyn Fn()>>,
    actions: Vec<Action>,
    on_dismiss: Option<Owned<dyn Fn(DismissReason)>>,
    on_error: Option<OnError>,
}

/// One action button: the app's id for it, its label, its callback.
struct Action {
    id: String,
    label: String,
    cb: Owned<dyn Fn()>,
}

impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification")
            .field("title", &self.title)
            .field("body", &self.body)
            .field("icon_png", &self.icon_png.as_ref().map(Vec::len))
            .field("on_click", &self.on_click.is_some())
            .field(
                "actions",
                &self
                    .actions
                    .iter()
                    .map(|a| (a.id.as_str(), a.label.as_str()))
                    .collect::<Vec<_>>(),
            )
            .field("on_dismiss", &self.on_dismiss.is_some())
            .field("on_error", &self.on_error.is_some())
            .finish()
    }
}

/// An `on_error` callback.
type OnError = Owned<dyn Fn(&NotificationError)>;

/// A callback with the owner that was rendering when it was set, and the
/// document and context root current there (issue #1032): the platform's
/// report arrives through the main-thread queue from a worker, under no
/// document.
struct Owned<F: ?Sized> {
    cb: Rc<F>,
    owner: Option<Owner>,
    frame: rinch_core::CallbackFrame,
}

impl<F: ?Sized> Clone for Owned<F> {
    fn clone(&self) -> Self {
        Owned {
            cb: self.cb.clone(),
            owner: self.owner.clone(),
            frame: self.frame,
        }
    }
}

impl<F: ?Sized> Owned<F> {
    fn new(cb: Rc<F>) -> Self {
        Owned {
            cb,
            owner: current_owner(),
            frame: rinch_core::CallbackFrame::current(),
        }
    }

    fn is_dead(&self) -> bool {
        self.owner.as_ref().is_some_and(|o| !o.is_alive())
    }

    /// Run `call` with the callback inside its owner, in one batch, as a menu
    /// callback runs (`menu::invoke_menu_callback`). A dead owner runs
    /// nothing. A live one runs under the document and in the context root it
    /// was set in.
    fn invoke(&self, call: impl FnOnce(&F)) -> bool {
        if self.is_dead() {
            return false;
        }
        let _frame = self.frame.enter();
        match &self.owner {
            Some(owner) if !owner.is_alive() => false,
            Some(owner) => {
                rinch_core::reactive::batch(|| owner.run(|| call(&self.cb)));
                true
            }
            None => {
                rinch_core::reactive::batch(|| unowned(|| call(&self.cb)));
                true
            }
        }
    }
}

impl Notification {
    /// A notification with this title (the "summary" on Linux).
    pub fn new(title: impl Into<String>) -> Self {
        Notification {
            title: title.into(),
            body: String::new(),
            icon_png: None,
            on_click: None,
            actions: Vec::new(),
            on_dismiss: None,
            on_error: None,
        }
    }

    /// The text under the title. Plain text: no markup is interpreted.
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// An image shown with the notification, as PNG bytes. rinch writes it to
    /// a file in a directory only this user can write (`$XDG_RUNTIME_DIR` on
    /// Linux, else the user's cache directory; the per-user temporary
    /// directory on macOS and Windows) and hands the platform its path
    /// (the `image-path` hint on Linux, the app-logo override on Windows, an
    /// attachment on macOS). Without one, the platform shows the app's icon.
    ///
    /// In a Flatpak, where it goes through the notification portal, keep it
    /// square and at most 512x512 pixels and 4 MiB: the portal drops any
    /// other image, and the notification shows without it (see the module's
    /// Flatpak section).
    pub fn icon_png(mut self, png: &[u8]) -> Self {
        self.icon_png = Some(png.to_vec());
        self
    }

    /// Run `f` on the main thread when the user clicks the notification.
    ///
    /// On Linux this needs a server that supports actions (KDE and GNOME do).
    /// On Windows a click is reported while the app is running and the toast
    /// is up; once it has timed out into the Action Center
    /// ([`DismissReason::Expired`] has run), a click there is not reported.
    /// On macOS a click also brings the app forward; a click that launches
    /// the app is not reported.
    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Owned::new(Rc::new(f)));
        self
    }

    /// Add an action button labelled `label` that runs `f` on the main thread
    /// when the user presses it. Buttons appear in the order they are added;
    /// adding an `id` again replaces that button (label and callback) in
    /// place. `id` is the app's own name for the action (it shows in
    /// `Debug`); rinch names the buttons to the platform itself, so no id can
    /// collide with a platform's reserved names. An empty `label` shows the
    /// `id` instead.
    ///
    /// `f` follows [`on_click`](Self::on_click)'s rules: one batch, and the
    /// #183 lifetime rule (set during a render, it stops with its component).
    /// Pressing an action ends the notification: neither `on_click` nor
    /// `on_dismiss` runs after it.
    ///
    /// Where the platform shows no buttons (a freedesktop server without the
    /// `actions` capability) the notification still shows, with the body
    /// click only, and `f` never runs: ask [`query_capabilities`] to keep an
    /// in-window fallback there. Windows shows at most 5; rinch keeps the
    /// first 5 and logs the rest with `tracing::warn!`. See the module docs
    /// for what each platform does.
    pub fn action(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        f: impl Fn() + 'static,
    ) -> Self {
        let id = id.into();
        let mut label = label.into();
        // A button needs text: Windows refuses a toast with an empty one.
        if label.is_empty() {
            label = id.clone();
        }
        let action = Action {
            id,
            label,
            cb: Owned::new(Rc::new(f)),
        };
        match self.actions.iter_mut().find(|a| a.id == action.id) {
            Some(slot) => *slot = action,
            None => self.actions.push(action),
        }
        self
    }

    /// Run `f` on the main thread when the notification goes away **without**
    /// being clicked: it expired, the user dismissed it, or the app closed it.
    ///
    /// A [`NotificationHandle::close`] is reported as [`DismissReason::Closed`]
    /// on every platform. A user's dismissal is [`DismissReason::Dismissed`]
    /// where the platform reports it: Linux and Windows do, and macOS does
    /// because setting this gives the notification a category that asks for it
    /// (`customDismissAction`). macOS reports no expiry. Through the Linux
    /// notification portal (a Flatpak, see the module docs) only `Closed` is
    /// reported: the portal says nothing of an expiry or a dismissal.
    pub fn on_dismiss(mut self, f: impl Fn(DismissReason) + 'static) -> Self {
        self.on_dismiss = Some(Owned::new(Rc::new(f)));
        self
    }

    /// Run `f` on the main thread if the platform refuses the notification
    /// after [`show`](Notification::show) returned: no notification server,
    /// permission denied, a toast Windows would not show. Without it, such an
    /// error is logged with `tracing::warn!`.
    pub fn on_error(mut self, f: impl Fn(&NotificationError) + 'static) -> Self {
        self.on_error = Some(Owned::new(Rc::new(f)));
        self
    }

    /// Show it. Returns as soon as the request is queued; no IPC call runs on
    /// the calling thread.
    ///
    /// `Err` is what is known at once (see the module docs); a refusal only
    /// the platform can give arrives through [`on_error`](Self::on_error).
    pub fn show(self) -> Result<NotificationHandle, NotificationError> {
        show_with(backend::current(), self)
    }
}

/// A shown notification. Dropping it leaves the notification up and its
/// callbacks registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotificationHandle {
    id: u64,
}

impl NotificationHandle {
    /// Take the notification down. Its `on_dismiss` runs with
    /// [`DismissReason::Closed`] (unless it was clicked already, which ends
    /// its callbacks).
    pub fn close(&self) {
        if let Some(backend) = backend::current_if_started() {
            backend.close(self.id);
        }
    }

    /// An id unique within this process.
    pub fn id(&self) -> u64 {
        self.id
    }
}

// ── What a backend is handed ────────────────────────────────────────────────

/// A notification as a backend sees it: everything `Send`.
#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) icon: Option<std::path::PathBuf>,
    /// Whether anyone listens for a click (Linux asks for the default action
    /// only then).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) wants_click: bool,
    /// Whether anyone listens for a dismissal (macOS reports one only under a
    /// category with the custom dismiss action, which it then asks for).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) wants_dismiss: bool,
    /// The action buttons' labels, in order. A backend reports a press as
    /// [`Event::Action`] with the button's index here.
    pub(crate) actions: Vec<String>,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) app_id: String,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) app_name: String,
}

/// What a backend reports about a notification, from any thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    Clicked,
    /// The action button at this index of [`Request::actions`] was pressed.
    Action(usize),
    Dismissed(DismissReason),
    Failed(NotificationError),
}

/// A backend: shows and closes, and reports [`Event`]s through the sink it
/// was made with.
pub(crate) trait Backend: Send + Sync {
    /// Queue `req`. `Err` only for what is known without asking the platform.
    fn show(&self, req: Request) -> Result<(), NotificationError>;
    fn close(&self, id: u64);
    /// Answer what it can do, through `reply`, from any thread.
    fn capabilities(&self, reply: Reply);
}

/// Where a backend reports: the production sink hops to the main thread.
pub(crate) type Sink = std::sync::Arc<dyn Fn(u64, Event) + Send + Sync>;

pub(crate) fn main_thread_sink() -> Sink {
    std::sync::Arc::new(|id, ev| {
        rinch_core::dispatch_main_callback(Box::new(move || deliver(id, ev)));
    })
}

// ── The main-thread half: callbacks by id ───────────────────────────────────

struct Entry {
    on_click: Option<Owned<dyn Fn()>>,
    actions: Vec<Owned<dyn Fn()>>,
    on_dismiss: Option<Owned<dyn Fn(DismissReason)>>,
    on_error: Option<OnError>,
}

impl Entry {
    fn is_dead(&self) -> bool {
        [
            self.on_click.as_ref().map(Owned::is_dead),
            self.on_dismiss.as_ref().map(Owned::is_dead),
            self.on_error.as_ref().map(Owned::is_dead),
        ]
        .into_iter()
        .flatten()
        .chain(self.actions.iter().map(Owned::is_dead))
        .all(|dead| dead)
    }
}

thread_local! {
    static CALLBACKS: RefCell<HashMap<u64, Entry>> = RefCell::new(HashMap::new());
}

/// Process-wide, so an id names one notification whichever thread showed it
/// (a backend's maps are keyed on it).
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn show_with(
    backend: Result<&'static dyn Backend, NotificationError>,
    n: Notification,
) -> Result<NotificationHandle, NotificationError> {
    let backend = backend?;
    let id = next_id();
    let icon = match &n.icon_png {
        Some(png) => Some(write_icon(png).map_err(NotificationError::Platform)?),
        None => None,
    };
    let labels: Vec<String> = n.actions.iter().map(|a| a.label.clone()).collect();
    let actions: Vec<Owned<dyn Fn()>> = n.actions.into_iter().map(|a| a.cb).collect();
    let req = Request {
        id,
        title: n.title,
        body: n.body,
        icon,
        wants_click: n.on_click.is_some(),
        wants_dismiss: n.on_dismiss.is_some(),
        actions: labels,
        app_id: app_id(),
        app_name: app_name(),
    };
    // Prune entries whose components are gone (a server that never reports
    // a close would otherwise keep them for good).
    CALLBACKS.with(|c| c.borrow_mut().retain(|_, e| !e.is_dead()));
    if n.on_click.is_some() || !actions.is_empty() || n.on_dismiss.is_some() || n.on_error.is_some()
    {
        CALLBACKS.with(|c| {
            c.borrow_mut().insert(
                id,
                Entry {
                    on_click: n.on_click,
                    actions,
                    on_dismiss: n.on_dismiss,
                    on_error: n.on_error,
                },
            )
        });
    }
    if let Err(e) = backend.show(req) {
        CALLBACKS.with(|c| c.borrow_mut().remove(&id));
        return Err(e);
    }
    Ok(NotificationHandle { id })
}

/// Run what `ev` calls for, on the main thread. Every event ends the entry:
/// a click or an action is not followed by a dismissal (the close a Linux server reports
/// after an action finds nothing), and nothing follows a failure.
pub(crate) fn deliver(id: u64, ev: Event) {
    // Clone the callback out before calling it: it may show another
    // notification, which borrows the map.
    enum Call {
        Click(Owned<dyn Fn()>),
        Dismiss(Owned<dyn Fn(DismissReason)>, DismissReason),
        Error(OnError, NotificationError),
        Warn(NotificationError),
    }
    let call = CALLBACKS.with(|c| {
        let mut map = c.borrow_mut();
        match ev {
            Event::Clicked => map.remove(&id)?.on_click.map(Call::Click),
            // An index past the buttons (a platform bug) ends the entry too:
            // a press means the notification is gone either way.
            Event::Action(i) => map.remove(&id)?.actions.into_iter().nth(i).map(Call::Click),
            Event::Dismissed(reason) => map
                .remove(&id)?
                .on_dismiss
                .map(|cb| Call::Dismiss(cb, reason)),
            Event::Failed(err) => match map.remove(&id) {
                Some(Entry {
                    on_error: Some(cb), ..
                }) => Some(Call::Error(cb, err)),
                _ => Some(Call::Warn(err)),
            },
        }
    });
    match call {
        Some(Call::Click(cb)) => {
            cb.invoke(|f| f());
        }
        Some(Call::Dismiss(cb, reason)) => {
            cb.invoke(|f| f(reason));
        }
        Some(Call::Error(cb, err)) => {
            if !cb.invoke(|f| f(&err)) {
                warn_unhandled(id, &err);
            }
        }
        Some(Call::Warn(err)) => warn_unhandled(id, &err),
        None => {}
    }
}

/// An error nobody handles is logged, never dropped.
fn warn_unhandled(id: u64, err: &NotificationError) {
    tracing::warn!("notification {id}: {err}");
    #[cfg(test)]
    UNHANDLED.with(|u| u.set(u.get() + 1));
}

#[cfg(test)]
thread_local! {
    /// How many errors [`warn_unhandled`] logged on this thread.
    pub(crate) static UNHANDLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn registered_count() -> usize {
    CALLBACKS.with(|c| c.borrow().len())
}

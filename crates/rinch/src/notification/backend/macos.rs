//! macOS: the UserNotifications framework (`UNUserNotificationCenter`),
//! spoken through `objc2` messages.
//!
//! Every call here is asynchronous on the system's side — authorisation and
//! delivery answer through completion handlers on a queue of the system's —
//! so `show` never waits. The calls are posted to the event thread
//! (`shell::event_host`), AppKit's main thread.
//!
//! The framework works only for a process with a bundle identifier (an `.app`
//! bundle); unbundled, `currentNotificationCenter` raises an Objective-C
//! exception. So the backend refuses to start without one and `show`
//! answers [`NotificationError::Unsupported`].
//!
//! A click arrives at the center's delegate
//! (`userNotificationCenter:didReceiveNotificationResponse:…`). A user's
//! dismissal is reported there only for a notification whose category has
//! `UNNotificationCategoryOptionCustomDismissAction` (#3374), so a
//! notification with an `on_dismiss` gets a category with that option (one per
//! set of buttons, and one with no buttons), and its dismissal arrives as
//! `on_dismiss(DismissReason::Dismissed)`.
//!
//! A request is added to the center only from a completion handler (once
//! permission is answered, and once its category is written). Until then its
//! id is in [`Pending`], and a
//! [`NotificationHandle::close`](crate::notification::NotificationHandle::close)
//! in that window takes it out, so it is never added (#3377). The add and the
//! close's removal are each sent to the center under that lock, so a close
//! that finds the id gone is sent after the add. That the center then removes
//! what was added relies on it handling one process's requests in order:
//! Apple does not document that, but they share one connection to the
//! notification daemon, as the category confirmation in `write_categories`
//! also assumes.
//!
//! Action buttons (#3307) are `UNNotificationAction`s (identifiers
//! `rinch-action-<index>`, [`super::apple_actions`]) in a
//! `UNNotificationCategory` named for the set of labels. The center keeps one
//! process-wide set of categories, and `setNotificationCategories` replaces
//! all of it, asynchronously, so rinch reads the set first and writes back the
//! categories that are not its own together with every `rinch-` category it
//! has made. Writes go one at a time ([`Registry`]): a notification whose
//! category is not confirmed in the center waits, and a write asked for while
//! one is in flight goes after it, carrying everything wanted by then. At most
//! [`super::apple_actions::MAX_CATEGORIES`] are kept (least recently used
//! dropped).
//!
//! The delegate is installed on the first `show`. So a click that launches
//! (or relaunches) the app reaches no callback, and an app or crate that
//! sets its own `UNUserNotificationCenter` delegate replaces rinch's (or is
//! replaced by it): there is one delegate per process. No sound is asked
//! for, as on the other platforms.

use std::ffi::{CStr, CString, c_char};
use std::sync::{Mutex, Once, OnceLock};

use block2::{Block, RcBlock};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{ClassType, class, define_class, msg_send};

use super::apple_actions::{
    CATEGORY_PREFIX, Category, Registry, Step, action_event, action_identifier, category_for,
};
use super::apple_pending::{Pending, add_unless_closed};
use crate::notification::{
    Backend, Capabilities, DismissReason, Event, NotificationError, Reply, Request, Sink,
};
use crate::shell::event_host::on_event_thread;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// `UNAuthorizationOptionSound | UNAuthorizationOptionAlert`.
const AUTH_OPTIONS: usize = (1 << 1) | (1 << 2);
/// `UNNotificationPresentationOptionSound | …List | …Banner`: show it even
/// while the app is frontmost.
const PRESENT_OPTIONS: usize = (1 << 1) | (1 << 3) | (1 << 4);
const DEFAULT_ACTION: &str = "com.apple.UNNotificationDefaultActionIdentifier";
const DISMISS_ACTION: &str = "com.apple.UNNotificationDismissActionIdentifier";

/// `UNNotificationActionOptionForeground`: a press brings the app forward,
/// as a click does.
const ACTION_FOREGROUND: usize = 1 << 2;
/// `UNNotificationCategoryOptionCustomDismissAction`: the center reports a
/// user's dismissal to the delegate.
const CATEGORY_CUSTOM_DISMISS: usize = 1 << 0;

static SINK: OnceLock<Sink> = OnceLock::new();

pub(crate) struct UserNotificationsBackend;

impl UserNotificationsBackend {
    pub(crate) fn start(sink: Sink) -> Result<Self, NotificationError> {
        if bundle_identifier().is_none() {
            return Err(NotificationError::Unsupported(
                "macOS shows notifications only for an app bundle with a bundle identifier \
                 (CFBundleIdentifier); this executable is not running from one"
                    .into(),
            ));
        }
        let _ = SINK.set(sink);
        Ok(UserNotificationsBackend)
    }
}

fn sink(id: u64, ev: Event) {
    if let Some(s) = SINK.get() {
        s(id, ev);
    }
}

fn bundle_identifier() -> Option<String> {
    autoreleasepool(|_| {
        // SAFETY: `mainBundle` and `bundleIdentifier` are plain getters on
        // NSBundle, answering an object or nil.
        unsafe {
            let bundle: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
            if bundle.is_null() {
                return None;
            }
            let ident: *mut AnyObject = msg_send![bundle, bundleIdentifier];
            to_string(ident)
        }
    })
}

/// An autoreleased `NSString`.
unsafe fn ns_string(s: &str) -> *mut AnyObject {
    let c = CString::new(s.replace('\0', "")).unwrap_or_default();
    // SAFETY: a NUL-terminated UTF-8 string.
    unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
}

unsafe fn to_string(ns: *mut AnyObject) -> Option<String> {
    if ns.is_null() {
        return None;
    }
    // SAFETY: `ns` is an NSString; `UTF8String` lives as long as it does.
    unsafe {
        let p: *const c_char = msg_send![ns, UTF8String];
        (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

unsafe fn error_description(error: *mut AnyObject) -> String {
    // SAFETY: `error` is an NSError or nil.
    unsafe {
        if error.is_null() {
            return "unknown error".into();
        }
        let d: *mut AnyObject = msg_send![error, localizedDescription];
        to_string(d).unwrap_or_else(|| "unknown error".into())
    }
}

fn prefix() -> String {
    format!("rinch-{}-", std::process::id())
}

fn identifier(id: u64) -> String {
    format!("{}{id}", prefix())
}

/// The rinch id a request identifier names, if this process made it.
fn parse_identifier(s: &str) -> Option<u64> {
    s.strip_prefix(&prefix())?.parse().ok()
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class
    // implements no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "RinchUserNotificationsDelegate"]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: *mut AnyObject,
            response: *mut AnyObject,
            handler: &Block<dyn Fn()>,
        ) {
            // SAFETY: `response` is the framework's UNNotificationResponse.
            unsafe {
                let action: *mut AnyObject = msg_send![response, actionIdentifier];
                let notification: *mut AnyObject = msg_send![response, notification];
                let request: *mut AnyObject = msg_send![notification, request];
                let ident: *mut AnyObject = msg_send![request, identifier];
                if let (Some(action), Some(id)) = (
                    to_string(action),
                    to_string(ident).as_deref().and_then(parse_identifier),
                ) {
                    if action == DEFAULT_ACTION {
                        sink(id, Event::Clicked);
                    } else if action == DISMISS_ACTION {
                        sink(id, Event::Dismissed(DismissReason::Dismissed));
                    } else if let Some(ev) = action_event(&action) {
                        sink(id, ev);
                    }
                }
            }
            handler.call(());
        }

        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: *mut AnyObject,
            _notification: *mut AnyObject,
            handler: &Block<dyn Fn(usize)>,
        ) {
            handler.call((PRESENT_OPTIONS,));
        }
    }
);

fn center() -> *mut AnyObject {
    static DELEGATE: Once = Once::new();
    // SAFETY: the process has a bundle identifier (checked at start), so
    // `currentNotificationCenter` does not raise.
    let center: *mut AnyObject =
        unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] };
    DELEGATE.call_once(|| {
        // SAFETY: a plain NSObject subclass; the center holds its delegate
        // weakly, so the instance is leaked to live for the process.
        unsafe {
            let delegate: Retained<Delegate> = msg_send![Delegate::class(), new];
            let delegate = Retained::into_raw(delegate);
            let _: () = msg_send![center, setDelegate: delegate as *mut AnyObject];
        }
    });
    center
}

impl Backend for UserNotificationsBackend {
    fn show(&self, req: Request) -> Result<(), NotificationError> {
        on_event_thread(move |_| show_here(req));
        Ok(())
    }

    fn close(&self, id: u64) {
        on_event_thread(move |_| close_here(id));
    }

    fn capabilities(&self, reply: Reply) {
        reply.send(Ok(Capabilities::with_actions(None)));
    }
}

/// Ask for the permission to show `req`, and show it once it is given.
fn show_here(req: Request) {
    autoreleasepool(|_| {
        let center = center();
        let id = req.id;
        pending().shown(id);
        let block = RcBlock::new(move |granted: Bool, error: *mut AnyObject| {
            if !granted.as_bool() {
                // Closed meanwhile: it is gone, and its callbacks with it.
                if !pending().take(id) {
                    return;
                }
                let err = if error.is_null() {
                    NotificationError::PermissionDenied
                } else {
                    // SAFETY: an NSError from the framework.
                    let code: isize = unsafe { msg_send![error, code] };
                    // UNErrorCodeNotificationsNotAllowed
                    if code == 1 {
                        NotificationError::PermissionDenied
                    } else {
                        NotificationError::Platform(unsafe { error_description(error) })
                    }
                };
                sink(id, Event::Failed(err));
                return;
            }
            match category_for(&req.actions, req.wants_dismiss) {
                None => autoreleasepool(|_| add_request(&req, None)),
                Some(category) => {
                    autoreleasepool(|_| register_category_then_add(req.clone(), category))
                }
            }
        });
        // SAFETY: the center is live; the block is copied by the
        // framework before this returns.
        unsafe {
            let _: () = msg_send![
                center,
                requestAuthorizationWithOptions: AUTH_OPTIONS,
                completionHandler: &*block
            ];
        }
    });
}

fn close_here(id: u64) {
    let was_pending = {
        let mut pending = pending();
        let was_pending = pending.close(id);
        if !was_pending {
            // Added already (or never shown): remove it from the center,
            // under the lock so this follows the add (module docs).
            autoreleasepool(|_| {
                let center = center();
                // SAFETY: an array of one NSString identifier.
                unsafe {
                    let ident = ns_string(&identifier(id));
                    let ids: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: ident];
                    let _: () = msg_send![center, removeDeliveredNotificationsWithIdentifiers: ids];
                    let _: () = msg_send![
                        center,
                        removePendingNotificationRequestsWithIdentifiers: ids
                    ];
                }
            });
        }
        was_pending
    };
    if was_pending {
        // Not added yet: drop it if it waits for its category, so the
        // write neither adds it nor keeps the category for it.
        registry().cancel(|req| req.id == id);
    }
    sink(id, Event::Dismissed(DismissReason::Closed));
}

/// An autoreleased `UNNotificationCategory` for `category`: a button per
/// label, and the custom dismiss option if it asks for it.
unsafe fn make_category(category: &Category) -> *mut AnyObject {
    let Category {
        id: ident,
        labels,
        custom_dismiss,
    } = category;
    let options = if *custom_dismiss {
        CATEGORY_CUSTOM_DISMISS
    } else {
        0
    };
    // SAFETY: plain UserNotifications / Foundation class constructors with
    // live NSString and NSArray arguments.
    unsafe {
        let actions: *mut AnyObject = msg_send![class!(NSMutableArray), array];
        for (i, label) in labels.iter().enumerate() {
            let action: *mut AnyObject = msg_send![
                class!(UNNotificationAction),
                actionWithIdentifier: ns_string(&action_identifier(i)),
                title: ns_string(label),
                options: ACTION_FOREGROUND
            ];
            let _: () = msg_send![actions, addObject: action];
        }
        let intents: *mut AnyObject = msg_send![class!(NSArray), array];
        msg_send![
            class!(UNNotificationCategory),
            categoryWithIdentifier: ns_string(ident),
            actions: actions,
            intentIdentifiers: intents,
            options: options
        ]
    }
}

/// Add `req` under `category`, registering the category first if the center
/// does not have it ([`Registry`] serializes the writes).
fn register_category_then_add(req: Request, category: Category) {
    let ident = category.id.clone();
    let step = registry().request(req, category);
    match step {
        Step::AddNow(req) => add_request(&req, Some(&ident)),
        Step::Queued => {}
        Step::Write(set) => write_categories(set),
    }
}

/// The ids shown and not yet added ([`Pending`], #3377).
fn pending_lock() -> &'static Mutex<Pending> {
    static PENDING: OnceLock<Mutex<Pending>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(Pending::default()))
}

fn pending() -> std::sync::MutexGuard<'static, Pending> {
    pending_lock().lock().unwrap_or_else(|p| p.into_inner())
}

fn registry() -> std::sync::MutexGuard<'static, Registry<Request>> {
    static REGISTRY: OnceLock<Mutex<Registry<Request>>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| Mutex::new(Registry::default()))
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// Write rinch's categories `set` beside the categories that are not rinch's,
/// confirm the center has them (`setNotificationCategories` applies
/// asynchronously; the read after it is answered once it has: Apple does not
/// document that ordering, but the center serializes its category calls on
/// one queue and apps rely on it), then add the
/// notifications that were waiting, and write again if more was asked for.
fn write_categories(set: Vec<Category>) {
    let block = RcBlock::new(move |existing: *mut AnyObject| {
        autoreleasepool(|_| {
            // SAFETY: `existing` is the center's NSSet of categories (or nil);
            // every object made here is autoreleased.
            unsafe {
                let all: *mut AnyObject = msg_send![class!(NSMutableSet), set];
                if !existing.is_null() {
                    let list: *mut AnyObject = msg_send![existing, allObjects];
                    let n: usize = msg_send![list, count];
                    for i in 0..n {
                        let cat: *mut AnyObject = msg_send![list, objectAtIndex: i];
                        let cid: *mut AnyObject = msg_send![cat, identifier];
                        if !to_string(cid).is_some_and(|c| c.starts_with(CATEGORY_PREFIX)) {
                            let _: () = msg_send![all, addObject: cat];
                        }
                    }
                }
                for category in &set {
                    let _: () = msg_send![all, addObject: make_category(category)];
                }
                let center = center();
                let _: () = msg_send![center, setNotificationCategories: all];
            }
        });
        let set = set.clone();
        let confirmed = RcBlock::new(move |_now: *mut AnyObject| {
            let (ready, next) = registry().written(&set);
            autoreleasepool(|_| {
                for req in &ready {
                    let ident = category_for(&req.actions, req.wants_dismiss).map(|c| c.id);
                    add_request(req, ident.as_deref());
                }
            });
            if let Some(next) = next {
                write_categories(next);
            }
        });
        // SAFETY: the center is live; the block is copied by the framework.
        unsafe {
            let center = center();
            let _: () =
                msg_send![center, getNotificationCategoriesWithCompletionHandler: &*confirmed];
        }
    });
    // SAFETY: the center is live; the block is copied by the framework.
    unsafe {
        let center = center();
        let _: () = msg_send![center, getNotificationCategoriesWithCompletionHandler: &*block];
    }
}

/// Add `req` to the center, unless the app closed it meanwhile (#3377).
///
/// The request is built, and its icon copied, before the [`Pending`] lock is
/// taken, so a `close` on the main thread never waits for the copy (#3495).
/// The lock is then held from the last check until the add is sent
/// ([`add_unless_closed`]), so a `close` either finds it pending (and it is
/// not added; the copy is deleted) or sends its removal after the add.
fn add_request(req: &Request, category: Option<&str>) {
    let id = req.id;
    add_unless_closed(
        pending_lock(),
        id,
        // SAFETY (each block): plain UserNotifications / Foundation calls with
        // live objects; objects made with `new` are released through
        // `Retained`.
        || unsafe { build_request(req, category) },
        |(request, _copy)| unsafe {
            let done = RcBlock::new(move |error: *mut AnyObject| {
                if !error.is_null() {
                    let msg = error_description(error);
                    sink(id, Event::Failed(NotificationError::Platform(msg)));
                }
            });
            let center = center();
            let _: () = msg_send![
                center,
                addNotificationRequest: &*request,
                withCompletionHandler: &*done
            ];
        },
        |(_request, copy)| {
            // Closed while it was being built: it is never added, so the
            // system never takes the icon copy into its store.
            if let Some(copy) = copy {
                let _ = std::fs::remove_file(copy);
            }
        },
    );
}

/// The `UNNotificationRequest` for `req`, and the path of the icon copy it
/// attaches (if any).
///
/// # Safety
///
/// Call inside an autorelease pool, with the framework loaded (a bundled
/// process).
unsafe fn build_request(
    req: &Request,
    category: Option<&str>,
) -> (Retained<AnyObject>, Option<std::path::PathBuf>) {
    let id = req.id;
    let mut attached = None;
    // SAFETY: the caller's contract; objects made with `new` are released
    // through `Retained`, the rest are autoreleased.
    unsafe {
        let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
        let _: () = msg_send![&*content, setTitle: ns_string(&req.title)];
        if !req.body.is_empty() {
            let _: () = msg_send![&*content, setBody: ns_string(&req.body)];
        }
        if let Some(category) = category {
            let _: () = msg_send![&*content, setCategoryIdentifier: ns_string(category)];
        }
        if let Some(icon) = &req.icon {
            // The system moves an attachment's file into its own store, so
            // it gets a copy of its own.
            let copy = icon.with_file_name(format!("{}.png", identifier(id)));
            if std::fs::copy(icon, &copy).is_ok() {
                let path = ns_string(&copy.to_string_lossy());
                let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: path];
                let mut error: *mut AnyObject = std::ptr::null_mut();
                let attachment: *mut AnyObject = msg_send![
                    class!(UNNotificationAttachment),
                    attachmentWithIdentifier: ns_string("icon"),
                    URL: url,
                    options: std::ptr::null_mut::<AnyObject>(),
                    error: &mut error
                ];
                if !attachment.is_null() {
                    let list: *mut AnyObject =
                        msg_send![class!(NSArray), arrayWithObject: attachment];
                    let _: () = msg_send![&*content, setAttachments: list];
                    attached = Some(copy);
                } else {
                    tracing::warn!(
                        "notification {id}: the icon was not attached: {}",
                        error_description(error)
                    );
                    // Nothing will take it into the system's store.
                    let _ = std::fs::remove_file(&copy);
                }
            }
        }
        let request: Retained<AnyObject> = msg_send![
            class!(UNNotificationRequest),
            requestWithIdentifier: ns_string(&identifier(id)),
            content: &*content,
            trigger: std::ptr::null_mut::<AnyObject>()
        ];
        (request, attached)
    }
}

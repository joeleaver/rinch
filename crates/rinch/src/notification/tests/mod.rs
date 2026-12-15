//! `rinch::notification`: the main-thread half over a fake backend, the
//! Windows toast XML, and the freedesktop backend against a private D-Bus
//! bus with a fake notification server.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;

use rinch_core::reactive::{Scope, Signal};

use super::*;

/// A backend that records what it is asked, and refuses when told to.
#[derive(Default)]
pub(super) struct Fake {
    pub(super) shown: Mutex<Vec<Request>>,
    closed: Mutex<Vec<u64>>,
    refuse: Option<NotificationError>,
    /// Capability queries, answered when the test says.
    pub(super) queries: Mutex<Vec<Reply>>,
}

impl Backend for Fake {
    fn show(&self, req: Request) -> Result<(), NotificationError> {
        if let Some(e) = &self.refuse {
            return Err(e.clone());
        }
        self.shown.lock().unwrap().push(req);
        Ok(())
    }
    fn close(&self, id: u64) {
        self.closed.lock().unwrap().push(id);
    }
    fn capabilities(&self, reply: Reply) {
        self.queries.lock().unwrap().push(reply);
    }
}

pub(super) fn fake() -> &'static Fake {
    Box::leak(Box::new(Fake::default()))
}

pub(super) fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let n = Rc::new(Cell::new(0));
    let c = n.clone();
    (n, move || c.set(c.get() + 1))
}

#[test]
fn a_click_runs_on_click_and_ends_the_notification() {
    let backend = fake();
    let (clicks, on_click) = counter();
    let dismissed = Rc::new(Cell::new(false));
    let d = dismissed.clone();
    let before = registered_count();
    let handle = show_with(
        Ok(backend),
        Notification::new("Hotkey unavailable")
            .body("Ctrl+Alt+Space is taken.")
            .on_click(on_click)
            .on_dismiss(move |_| d.set(true)),
    )
    .unwrap();
    let shown = backend.shown.lock().unwrap().clone();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].id, handle.id());
    assert_eq!(shown[0].title, "Hotkey unavailable");
    assert_eq!(shown[0].body, "Ctrl+Alt+Space is taken.");
    assert!(shown[0].wants_click);
    assert_eq!(registered_count(), before + 1);

    deliver(handle.id(), Event::Clicked);
    assert_eq!(clicks.get(), 1);
    // The close a Linux server reports after an action is not a dismissal.
    deliver(handle.id(), Event::Dismissed(DismissReason::Closed));
    assert!(!dismissed.get());
    deliver(handle.id(), Event::Clicked);
    assert_eq!(clicks.get(), 1, "a click ends the notification's callbacks");
    assert_eq!(registered_count(), before);
}

#[test]
fn a_dismissal_carries_its_reason() {
    let backend = fake();
    let reason = Rc::new(Cell::new(None));
    let r = reason.clone();
    let h = show_with(
        Ok(backend),
        Notification::new("t").on_dismiss(move |why| r.set(Some(why))),
    )
    .unwrap();
    assert!(!backend.shown.lock().unwrap()[0].wants_click);
    // macOS asks for a category with the dismiss action only then (#3374).
    assert!(backend.shown.lock().unwrap()[0].wants_dismiss);
    deliver(h.id(), Event::Dismissed(DismissReason::Expired));
    assert_eq!(reason.get(), Some(DismissReason::Expired));
}

#[test]
fn a_callback_set_during_a_render_stops_with_its_component() {
    let backend = fake();
    let (clicks, on_click) = counter();
    let scope = Scope::new();
    let n = scope.run(|| Notification::new("owned").on_click(on_click));
    // Shown from outside the render: the owner is the one current when the
    // callback was set (the menu rule), not when `show` ran.
    let h = show_with(Ok(backend), n).unwrap();
    scope.dispose();
    deliver(h.id(), Event::Clicked);
    assert_eq!(
        clicks.get(),
        0,
        "a disposed component's callback must not run"
    );
}

#[test]
fn a_live_owners_callback_runs_inside_it() {
    let backend = fake();
    let scope = Scope::new();
    let made: Rc<RefCell<Option<Signal<u32>>>> = Rc::new(RefCell::new(None));
    let m = made.clone();
    let n = scope.run(|| {
        Notification::new("owned").on_click(move || *m.borrow_mut() = Some(Signal::new(7)))
    });
    let h = show_with(Ok(backend), n).unwrap();
    deliver(h.id(), Event::Clicked);
    let signal = made.borrow().expect("the callback ran");
    assert_eq!(signal.get(), 7);
    scope.dispose();
    assert!(
        !signal.is_alive(),
        "a signal the callback made belongs to the callback's component"
    );
}

#[test]
fn an_ownerless_callback_has_app_lifetime() {
    let backend = fake();
    let (clicks, on_click) = counter();
    let h = show_with(Ok(backend), Notification::new("main").on_click(on_click)).unwrap();
    deliver(h.id(), Event::Clicked);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_failure_reaches_on_error_and_ends_the_notification() {
    let backend = fake();
    let got = Rc::new(RefCell::new(None));
    let g = got.clone();
    let (clicks, on_click) = counter();
    let h = show_with(
        Ok(backend),
        Notification::new("t")
            .on_click(on_click)
            .on_error(move |e| *g.borrow_mut() = Some(e.clone())),
    )
    .unwrap();
    let err = NotificationError::NoService("none".into());
    deliver(h.id(), Event::Failed(err.clone()));
    assert_eq!(got.borrow().clone(), Some(err));
    deliver(h.id(), Event::Clicked);
    assert_eq!(clicks.get(), 0);
}

#[test]
fn a_failure_without_on_error_is_logged_not_dropped_on_the_floor() {
    // Nothing registered for it (no callback at all): the failure still has
    // somewhere to go — the warn branch — and does not panic.
    let backend = fake();
    let before = registered_count();
    let h = show_with(Ok(backend), Notification::new("t")).unwrap();
    assert_eq!(registered_count(), before, "no callback, no entry");
    let warned = UNHANDLED.with(|u| u.get());
    deliver(h.id(), Event::Failed(NotificationError::PermissionDenied));
    assert_eq!(registered_count(), before);
    assert_eq!(
        UNHANDLED.with(|u| u.get()),
        warned + 1,
        "the failure was logged"
    );

    // And one whose on_error belongs to an unmounted component.
    let scope = Scope::new();
    let n =
        scope.run(|| Notification::new("t").on_error(|_| panic!("a dead owner's on_error ran")));
    let h = show_with(Ok(backend), n).unwrap();
    scope.dispose();
    deliver(h.id(), Event::Failed(NotificationError::PermissionDenied));
    assert_eq!(
        UNHANDLED.with(|u| u.get()),
        warned + 2,
        "a dead on_error falls back to the log"
    );
}

#[test]
fn a_refusal_known_at_once_is_shows_err_and_registers_nothing() {
    let backend: &'static Fake = Box::leak(Box::new(Fake {
        refuse: Some(NotificationError::Unsupported("test".into())),
        ..Fake::default()
    }));
    let before = registered_count();
    let r = show_with(Ok(backend), Notification::new("t").on_click(|| {}));
    assert_eq!(r, Err(NotificationError::Unsupported("test".into())));
    assert_eq!(registered_count(), before);

    let r = show_with(
        Err(NotificationError::Unsupported("no backend".into())),
        Notification::new("t").on_click(|| {}),
    );
    assert!(matches!(r, Err(NotificationError::Unsupported(_))));
    assert_eq!(registered_count(), before);
}

#[test]
fn a_callback_may_show_another_notification() {
    let backend = fake();
    let inner = Rc::new(Cell::new(None));
    let i = inner.clone();
    let h = show_with(
        Ok(backend),
        Notification::new("outer").on_click(move || {
            let h = show_with(Ok(fake()), Notification::new("inner").on_click(|| {})).unwrap();
            i.set(Some(h));
        }),
    )
    .unwrap();
    deliver(h.id(), Event::Clicked);
    assert!(inner.get().is_some());
}

#[test]
fn dead_entries_are_pruned_by_the_next_show() {
    let backend = fake();
    let before = registered_count();
    let scope = Scope::new();
    let n = scope.run(|| Notification::new("owned").on_dismiss(|_| {}));
    show_with(Ok(backend), n).unwrap();
    assert_eq!(registered_count(), before + 1);
    scope.dispose();
    show_with(Ok(backend), Notification::new("next")).unwrap();
    assert_eq!(registered_count(), before);
}

#[test]
fn the_icon_is_written_once_per_image_and_handed_over_by_path() {
    let backend = fake();
    // Off any fixed point: two different images give two different files,
    // the same image twice gives one.
    let a = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
    let b = [0x89u8, b'P', b'N', b'G', 4, 5, 6];
    show_with(Ok(backend), Notification::new("a").icon_png(&a)).unwrap();
    show_with(Ok(backend), Notification::new("b").icon_png(&b)).unwrap();
    show_with(Ok(backend), Notification::new("a2").icon_png(&a)).unwrap();
    let shown = backend.shown.lock().unwrap().clone();
    let paths: Vec<PathBuf> = shown.iter().map(|r| r.icon.clone().unwrap()).collect();
    assert_ne!(paths[0], paths[1]);
    assert_eq!(paths[0], paths[2]);
    assert_eq!(std::fs::read(&paths[0]).unwrap(), a);
    assert_eq!(std::fs::read(&paths[1]).unwrap(), b);
}

#[test]
fn close_reaches_the_backend_only_once_one_was_started() {
    // `close` starts no backend of its own.
    let h = NotificationHandle { id: u64::MAX };
    h.close();
}

#[test]
fn an_executable_names_the_app_like_the_window_does() {
    use std::path::Path;
    assert_eq!(
        app_id_from_exe_path(Path::new("/usr/bin/com.example.notes")).as_deref(),
        Some("com.example.notes"),
        "a reverse-DNS name keeps its dots"
    );
    assert_eq!(
        app_id_from_exe_path(Path::new("C:/apps/beardictate.exe")).as_deref(),
        Some("beardictate")
    );
    assert_eq!(
        app_id_from_exe_path(Path::new("C:/apps/Bear.EXE")).as_deref(),
        Some("Bear")
    );
    assert_eq!(
        app_id_from_exe_path(Path::new("/opt/exe")).as_deref(),
        Some("exe")
    );
}

#[test]
fn set_app_id_and_name_override_the_derivation() {
    // Process-global; this is the only test that sets them.
    let derived = app_id();
    assert!(!derived.is_empty());
    set_app_id("com.example.Bear");
    assert_eq!(app_id(), "com.example.Bear");
    assert_eq!(
        app_name(),
        "com.example.Bear",
        "the name defaults to the id"
    );
    set_app_name("Bear Dictate");
    assert_eq!(app_name(), "Bear Dictate");
    *identity::APP_ID.lock().unwrap() = None;
    *identity::APP_NAME.lock().unwrap() = None;
    assert_eq!(app_id(), derived);
}

/// R6 (review-1535): the icon went to a predictable name in a shared
/// temporary directory, and the write followed a symlink planted there. Now
/// the directory must be private, and a planted symlink at the final name is
/// not trusted or written through.
#[test]
#[cfg(unix)]
fn r6_the_icon_write_follows_no_planted_symlink() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("rinch-r6-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let victim = root.join("victim.txt");
    std::fs::write(&victim, b"precious").unwrap();
    let png = b"\x89PNG fake";

    // A directory another user could write (as `/tmp/rinch-notifications`
    // made by someone else would be): refused, nothing written.
    let shared = root.join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    let r = write_icon_in(&shared, png);
    assert!(
        r.is_err(),
        "wrote into a directory open to other users: {r:?}"
    );
    assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 0);

    // A symlink where the directory should be: refused.
    let link = root.join("link");
    std::os::unix::fs::symlink(&shared, &link).unwrap();
    assert!(write_icon_in(&link, png).is_err());

    // A private directory holding a symlink at the final name: the victim
    // is untouched, and the answer is a regular file of our bytes.
    let private = root.join("private");
    let first = write_icon_in(&private, b"other").unwrap();
    assert_eq!(
        std::fs::metadata(&private).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let final_name = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        png.as_slice().hash(&mut h);
        private.join(format!("{:016x}.png", h.finish()))
    };
    std::os::unix::fs::symlink(&victim, &final_name).unwrap();
    let p = write_icon_in(&private, png).unwrap();
    assert_eq!(std::fs::read(&victim).unwrap(), b"precious");
    assert!(std::fs::symlink_metadata(&p).unwrap().file_type().is_file());
    assert_eq!(std::fs::read(&p).unwrap(), png);
    assert_eq!(std::fs::read(&first).unwrap(), b"other");
    let _ = std::fs::remove_dir_all(&root);
}
/// R7: `NotificationHandle::id` says "unique within this process"; the counter
/// is thread-local.
#[test]
fn r7_ids_are_unique_across_threads() {
    let backend = fake();
    let a = show_with(Ok(backend), Notification::new("main"))
        .unwrap()
        .id();
    let b = std::thread::spawn(move || {
        show_with(Ok(backend), Notification::new("other"))
            .unwrap()
            .id()
    })
    .join()
    .unwrap();
    assert_ne!(a, b, "two notifications share id {a}");
}

/// R8 (kills `.all` -> `.any` in `Entry::is_dead`): a live ownerless
/// `on_dismiss` beside a dead `on_click` is not pruned.
#[test]
fn r8_a_live_callback_beside_a_dead_one_is_not_pruned() {
    let backend = fake();
    let scope = Scope::new();
    let dismissed = Rc::new(Cell::new(false));
    let d = dismissed.clone();
    let n = scope.run(|| Notification::new("mixed").on_click(|| {}));
    let n = n.on_dismiss(move |_| d.set(true));
    // on_dismiss was set outside the scope (ownerless)
    let h = show_with(Ok(backend), n).unwrap();
    scope.dispose();
    show_with(Ok(backend), Notification::new("next")).unwrap();
    deliver(h.id(), Event::Dismissed(DismissReason::Expired));
    assert!(
        dismissed.get(),
        "a live on_dismiss was pruned with its dead sibling"
    );
}

/// R9 (kills dropping the batch in `Owned::invoke`): two writes in a
/// callback wake an observing effect once.
#[test]
fn r9_a_callback_runs_in_one_batch() {
    let backend = fake();
    let a = Signal::new(0);
    let b = Signal::new(0);
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let _e = rinch_core::reactive::Effect::new(move || {
        let _ = (a.get(), b.get());
        r.set(r.get() + 1);
    });
    let base = runs.get();
    let h = show_with(
        Ok(backend),
        Notification::new("t").on_click(move || {
            a.set(1);
            b.set(1);
        }),
    )
    .unwrap();
    deliver(h.id(), Event::Clicked);
    assert_eq!(
        runs.get() - base,
        1,
        "the effect ran once per write, not once per batch"
    );
}

// ── Shared by the backend tests ─────────────────────────────────────────────

pub(super) fn request(title: &str, body: &str, icon: Option<&str>) -> Request {
    Request {
        id: 1,
        title: title.into(),
        body: body.into(),
        icon: icon.map(PathBuf::from),
        wants_click: true,
        wants_dismiss: false,
        actions: Vec::new(),
        app_id: "bear".into(),
        app_name: "Bear".into(),
    }
}

mod actions;
mod apple_pending;
mod apple_registry;
#[cfg(target_os = "linux")]
mod freedesktop_bus;
mod toast_xml;

/// Issue #1032: a notification callback runs under the document and in the
/// context root current where it was set, not where the report is delivered
/// (the main-thread queue, from the backend's thread, under no document).
/// Delivered from inside root 4 / document 2, off the fixed point.
#[test]
fn a_callback_runs_under_the_document_and_root_it_was_set_in() {
    type Seen = Rc<RefCell<Vec<(u64, Option<u64>)>>>;
    use rinch_core::{
        current_context_root, current_dispatching_doc, push_context_root, push_dispatching_doc,
    };
    let backend = fake();
    let seen: Seen = Rc::default();
    let s = seen.clone();
    let n = {
        let _root = push_context_root(9);
        let _doc = push_dispatching_doc(7);
        Notification::new("framed").on_click(move || {
            s.borrow_mut()
                .push((current_context_root(), current_dispatching_doc()))
        })
    };
    let h = show_with(Ok(backend), n).unwrap();
    {
        let _root = push_context_root(4);
        let _doc = push_dispatching_doc(2);
        deliver(h.id(), Event::Clicked);
        assert_eq!(
            (current_context_root(), current_dispatching_doc()),
            (4, Some(2))
        );
    }
    assert_eq!(*seen.borrow(), [(9, Some(7))]);
}

//! The asynchronous dialog's own life (#3146): shown without blocking the
//! caller, answered once, on the thread that asked, with its window's input
//! held until then. The backend is a fake; no real dialog is opened.

use super::*;
use crate::dialogs::request::FileDialogKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::Wake;
use std::time::{Duration, Instant};

/// A waker that counts its wakes.
#[derive(Default)]
struct Count(AtomicUsize);

impl Wake for Count {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn poll(pending: &mut Pending, waker: &Arc<Count>) -> Poll<Answer> {
    let waker = Waker::from(waker.clone());
    Pin::new(pending).poll(&mut Context::from_waker(&waker))
}

/// A fake backend whose dialog stays open until the test sends its answer,
/// and which counts the dialogs it was asked to show.
fn fake() -> (backend::Guard, mpsc::Sender<Answer>, Arc<AtomicUsize>) {
    let (tx, rx) = mpsc::channel::<Answer>();
    let rx = Arc::new(Mutex::new(Some(rx)));
    let shown = Arc::new(AtomicUsize::new(0));
    let counted = shown.clone();
    let guard = backend::set(move |_request| {
        counted.fetch_add(1, Ordering::SeqCst);
        let rx = rx.lock().unwrap().take().expect("one dialog per fake");
        // Blocks its `rinch-dialog` thread, as a native dialog does.
        Box::pin(async move { rx.recv().ok().flatten() })
    });
    (guard, tx, shown)
}

/// Run this thread's main-thread callbacks until the dialog thread has sent
/// back `doc`'s answer: the window's input comes back in that callback.
fn deliver(doc: u64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while modal::is_open(doc) {
        assert!(Instant::now() < deadline, "the answer never came back");
        std::thread::sleep(Duration::from_millis(1));
        rinch_core::drain_main_callbacks();
    }
}

fn request() -> Request {
    let mut request = Request::new(FileDialogKind::PickFile);
    request.title = Some("Open".into());
    request
}

#[test]
fn a_shown_dialog_returns_at_once_and_answers_once_on_the_asking_thread() {
    rinch_core::mark_host_thread();
    let (_guard, tx, shown) = fake();
    let doc = 0x3146_0001;
    let (ticket, mut pending) = Ticket::new(request());
    let waker = Arc::new(Count::default());

    // Returns with the dialog still open: the caller's loop goes on.
    ticket.show(None, Some(doc));
    assert_eq!(shown.load(Ordering::SeqCst), 1);
    assert!(modal::is_open(doc), "its window ignores input meanwhile");
    assert!(poll(&mut pending, &waker).is_pending());
    assert!(ticket.request().is_none(), "shown: no longer waiting");

    // Shown once only.
    ticket.show(None, Some(doc));
    assert!(!ticket.answer(None), "a shown ticket takes no other answer");
    assert_eq!(shown.load(Ordering::SeqCst), 1);

    tx.send(Some(vec![PathBuf::from("/a.txt")])).unwrap();
    deliver(doc);
    assert_eq!(waker.0.load(Ordering::SeqCst), 1, "woken once");
    assert_eq!(
        poll(&mut pending, &waker),
        Poll::Ready(Some(vec![PathBuf::from("/a.txt")]))
    );
}

#[test]
fn the_answer_is_not_run_on_another_thread() {
    rinch_core::mark_host_thread();
    let (_guard, tx, _shown) = fake();
    let doc = 0x3146_0002;
    let (ticket, mut pending) = Ticket::new(request());
    let waker = Arc::new(Count::default());
    ticket.show(None, Some(doc));
    tx.send(None).unwrap();
    // Another host thread's drain leaves this thread's answer alone.
    std::thread::spawn(|| {
        rinch_core::mark_host_thread();
        std::thread::sleep(Duration::from_millis(50));
        rinch_core::drain_main_callbacks();
    })
    .join()
    .unwrap();
    assert!(modal::is_open(doc));
    deliver(doc);
    assert_eq!(poll(&mut pending, &waker), Poll::Ready(None));
}

#[test]
fn a_ticket_answered_without_showing_shows_nothing() {
    let (_guard, _tx, shown) = fake();
    let (ticket, mut pending) = Ticket::new(request());
    let waker = Arc::new(Count::default());
    assert_eq!(
        ticket.request().map(|r| r.kind),
        Some(FileDialogKind::PickFile)
    );
    assert!(ticket.answer(Some(vec![PathBuf::from("/b")])));
    assert!(!ticket.answer(None), "only the first answer counts");
    ticket.show(None, None);
    assert_eq!(shown.load(Ordering::SeqCst), 0);
    assert_eq!(
        poll(&mut pending, &waker),
        Poll::Ready(Some(vec![PathBuf::from("/b")]))
    );
}

#[test]
fn a_ticket_dropped_unshown_answers_cancelled() {
    let (ticket, mut pending) = Ticket::new(request());
    let clone = ticket.clone();
    let waker = Arc::new(Count::default());
    drop(ticket);
    assert!(
        poll(&mut pending, &waker).is_pending(),
        "a clone still holds it"
    );
    drop(clone);
    assert_eq!(waker.0.load(Ordering::SeqCst), 1);
    assert_eq!(poll(&mut pending, &waker), Poll::Ready(None));
}

#[test]
fn a_dialog_that_panics_answers_cancelled_and_gives_the_window_back() {
    rinch_core::mark_host_thread();
    let _guard = backend::set(|_| Box::pin(async { panic!("the dialog broke") }));
    let doc = 0x3146_0003;
    let (ticket, mut pending) = Ticket::new(request());
    let waker = Arc::new(Count::default());
    ticket.show(None, Some(doc));
    deliver(doc);
    assert!(!modal::is_open(doc));
    assert_eq!(poll(&mut pending, &waker), Poll::Ready(None));
}

#[test]
fn a_dialog_that_panics_as_it_begins_answers_cancelled_and_holds_nothing() {
    // rfd's macOS backend panics while it begins a dialog asked for off the
    // main thread with no app running.
    rinch_core::mark_host_thread();
    let _guard = backend::set(|_| panic!("no main thread"));
    let doc = 0x3146_0005;
    let (ticket, mut pending) = Ticket::new(request());
    let waker = Arc::new(Count::default());
    ticket.show(None, Some(doc));
    assert!(!modal::is_open(doc), "no window held");
    assert_eq!(poll(&mut pending, &waker), Poll::Ready(None));
}

#[test]
fn an_unheld_dialog_resolves_on_a_thread_that_drains_nothing() {
    // A worker (not a host thread) shows a dialog with no window to hold, as
    // `start` does with no event loop: nothing there drains the main-thread
    // callbacks, so the answer may not wait for a drain.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _signal = rinch_core::Signal::new(0); // a tag, as a worker's
        let _guard = backend::set(|_| Box::pin(async { Some(vec![PathBuf::from("/w")]) }));
        let (ticket, pending) = Ticket::new(request());
        ticket.show(None, None);
        tx.send(pollster::block_on(pending)).unwrap();
    });
    let answer = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("resolved without a drain");
    assert_eq!(answer, Some(vec![PathBuf::from("/w")]));
}

#[test]
fn input_is_held_only_while_a_dialog_is_open_and_releases_go_through() {
    use rinch_platform::{MouseButton, PlatformEvent};
    let doc = 0x3146_0004;
    let press = PlatformEvent::MouseDown {
        x: 1.0,
        y: 1.0,
        button: MouseButton::Left,
    };
    let release = PlatformEvent::MouseUp {
        x: 1.0,
        y: 1.0,
        button: MouseButton::Left,
    };
    assert!(!modal::drops(doc, &press));
    modal::begin(doc);
    modal::begin(doc);
    assert!(modal::drops(doc, &press));
    assert!(
        !modal::drops(doc + 1, &press),
        "another window's input goes on"
    );
    assert!(!modal::drops(doc, &release), "a release ends the press");
    let down = PlatformEvent::KeyDown {
        key: rinch_platform::KeyCode::Other,
        logical_key: None,
        text: None,
        modifiers: Default::default(),
        repeat: Default::default(),
    }
    .with_code("Comma");
    let up = PlatformEvent::KeyUp {
        key: rinch_platform::KeyCode::Other,
        logical_key: None,
        modifiers: Default::default(),
    }
    .with_code("Comma");
    assert!(modal::drops(doc, &down), "a key that carries its code");
    assert!(!modal::drops(doc, &up));
    assert!(!modal::drops(doc, &PlatformEvent::AboutToWait));
    modal::end(doc);
    assert!(modal::drops(doc, &press), "one of two dialogs still open");
    modal::end(doc);
    assert!(!modal::drops(doc, &press));
}

/// A dialog with a parent is begun where the parent's real window is, its
/// answer still coming back to the thread that asked.
#[cfg(feature = "windowing")]
#[test]
fn a_parented_dialog_is_begun_on_the_event_thread() {
    use crate::shell::event_host::ask_event_thread;
    use crate::shell::event_host::test_host::{TestHost, os_window};
    use crate::shell::event_host::test_window::TestWindow;

    rinch_core::mark_host_thread();
    let _host = TestHost::start();
    let begun_on = Arc::new(Mutex::new(Vec::new()));
    let begun = begun_on.clone();
    let event_thread = ask_event_thread(move |_| {
        // For as long as that thread lives.
        std::mem::forget(backend::set(move |_| {
            begun.lock().unwrap().push(std::thread::current().id());
            Box::pin(async { Some(vec![PathBuf::from("/b.txt")]) })
        }));
        std::thread::current().id()
    })
    .unwrap();
    let window = os_window(Box::new(TestWindow::default()));
    let doc = 0x3893_0001;
    for parent in [Some(WinitParent(&*window)), None] {
        let (ticket, mut pending) = Ticket::new(request());
        ticket.show(parent.as_ref().map(|p| p as &dyn Parent), Some(doc));
        assert_eq!(*begun_on.lock().unwrap(), [event_thread]);
        begun_on.lock().unwrap().clear();
        deliver(doc);
        assert_eq!(
            poll(&mut pending, &Arc::default()),
            Poll::Ready(Some(vec![PathBuf::from("/b.txt")]))
        );
    }
}

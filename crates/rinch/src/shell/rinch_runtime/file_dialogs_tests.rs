//! The runtime shows a file dialog for the window that asked, which ignores
//! input until it closes (#3146). The backend is a fake; no real dialog opens.

use super::*;
use crate::dialogs::pending::{Ticket, backend, modal};
use crate::dialogs::request::{FileDialogKind, Request};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

/// A fake dialog that stays open until the test answers it.
fn fake() -> (
    backend::Guard,
    mpsc::Sender<Option<Vec<std::path::PathBuf>>>,
) {
    let (tx, rx) = mpsc::channel();
    let rx = Arc::new(Mutex::new(Some(rx)));
    let guard = backend::set(move |_| {
        let rx: mpsc::Receiver<_> = rx.lock().unwrap().take().expect("one dialog");
        Box::pin(async move { rx.recv().ok().flatten() })
    });
    (guard, tx)
}

#[test]
fn the_asking_window_ignores_input_until_its_dialog_answers() {
    rinch_core::mark_host_thread();
    let (_guard, tx) = fake();
    let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    let doc = runtime.main.app.doc_key();
    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::PickFile));

    runtime.show_file_dialog(EventFor::Sender(Some(doc)), &ticket);
    assert!(modal::is_open(doc), "held while the dialog is up");
    assert!(ticket.request().is_none(), "shown");

    tx.send(None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while modal::is_open(doc) {
        assert!(Instant::now() < deadline, "the answer never came back");
        std::thread::sleep(Duration::from_millis(1));
        rinch_core::drain_main_callbacks();
    }
}

#[test]
fn with_its_window_closed_a_dialog_holds_no_window() {
    rinch_core::mark_host_thread();
    let (_guard, tx) = fake();
    let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    let doc = runtime.main.app.doc_key();
    runtime.main_closed = true;
    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::SaveFile));

    runtime.show_file_dialog(EventFor::Sender(None), &ticket);
    assert!(ticket.request().is_none(), "shown all the same");
    assert!(!modal::is_open(doc));
    tx.send(None).unwrap();
}

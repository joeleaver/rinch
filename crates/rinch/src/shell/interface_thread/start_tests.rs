//! What the event thread answers before it has a loop (#3893). No event loop
//! is made here: each app's thread ends before it asks for one.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::thread::{ThreadId, current};

use super::*;
use crate::shell::event_host::{ask_event_thread, on_event_thread};

/// An app whose `build` is `f` and then a panic, which comes back here.
fn build_only(f: impl FnOnce() + Send + 'static) {
    /// [`is_anywhere`] is the process's.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let ended = catch_unwind(AssertUnwindSafe(|| {
        try_run_on_interface_thread(move || -> App<fn(&mut RenderScope) -> NodeHandle, ()> {
            f();
            std::panic::panic_any("built")
        })
    }));
    let panic = ended.expect_err("the interface's panic is resumed here");
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"built"));
}

fn ids(from: Receiver<ThreadId>) -> Vec<ThreadId> {
    from.iter().collect()
}

#[test]
fn what_build_sends_runs_on_the_main_thread_in_order() {
    let (posted, order) = channel();
    build_only(move || {
        let first = posted.clone();
        on_event_thread(move |_| first.send((1, current().id())).unwrap());
        let asked = ask_event_thread(|side| (side.in_loop(), current().id())).unwrap();
        assert!(!asked.0, "there is no loop yet");
        posted.send((2, asked.1)).unwrap();
        on_event_thread(move |_| posted.send((3, current().id())).unwrap());
    });
    let main = current().id();
    let ran: Vec<_> = order.iter().collect();
    assert_eq!(ran, [(1, main), (2, main), (3, main)]);
}

/// A tray icon in a thread-local goes with the thread, and waits to be gone.
#[test]
fn a_thread_local_dropped_at_the_end_is_still_answered() {
    struct Late(std::sync::mpsc::Sender<ThreadId>);
    impl Drop for Late {
        fn drop(&mut self) {
            if let Ok(id) = ask_event_thread(|_| current().id()) {
                let _ = self.0.send(id);
            }
        }
    }
    thread_local!(static KEPT: RefCell<Option<Late>> = const { RefCell::new(None) });
    let (ran_on, heard) = channel();
    build_only(move || KEPT.with(|k| *k.borrow_mut() = Some(Late(ran_on))));
    assert_eq!(ids(heard), [current().id()]);
}

/// A worker of the app must know too: its dialogs may not stop the event
/// thread either.
#[test]
fn every_thread_knows_of_the_interface_thread_while_it_runs() {
    let (said, heard) = channel();
    build_only(move || {
        let worker = std::thread::spawn(is_anywhere);
        said.send(worker.join().unwrap()).unwrap();
    });
    assert_eq!(heard.recv(), Ok(true));
}

#[cfg(feature = "file-dialogs")]
#[test]
fn a_workers_message_dialog_spares_the_main_thread_on_macos() {
    use crate::dialogs::blocking::spares_on;
    let (said, heard) = channel();
    build_only(move || {
        let worker = std::thread::spawn(|| (spares_on(true), spares_on(false)));
        said.send(worker.join().unwrap()).unwrap();
    });
    assert_eq!(heard.recv(), Ok((true, false)));
}

/// What was sent while the loop was made is looked for once it runs, and what
/// is sent later wakes it.
#[test]
fn the_waker_turns_to_the_loop() {
    #[derive(Debug)]
    struct Woken(std::sync::mpsc::Sender<()>);
    impl EventLoopProxyProvider for Woken {
        fn wake_up(&self) {
            self.0.send(()).unwrap();
        }
    }
    let (main, asked) = channel();
    let (woken, wakes) = channel();
    let waker = start::Waker::new(main);
    waker.wake();
    assert!(matches!(asked.try_recv(), Ok(start::FromInterface::Look)));
    waker.wakes_loop(EventLoopProxy::new(Arc::new(Woken(woken))));
    assert_eq!(wakes.try_iter().count(), 1);
    waker.wake();
    assert_eq!(wakes.try_iter().count(), 1);
    assert!(asked.try_recv().is_err(), "nobody listens there any more");
}

/// The native bar is built before the loop, and must be on the thread that
/// attaches it.
#[cfg(feature = "native-menus")]
#[test]
fn a_menu_bar_is_built_where_it_is_attached() {
    let (said, heard) = channel();
    build_only(move || {
        let bar = crate::menu::build_native_menu_bar(vec![(
            "File",
            crate::menu::Menu::new().item(crate::menu::MenuItem::new("Open")),
        )]);
        let key = bar.key();
        let there = ask_event_thread(move |_| crate::menu::host::menu(key).is_some()).unwrap();
        said.send((there, crate::menu::host::menu(key).is_some()))
            .unwrap();
        drop(bar);
        let gone = ask_event_thread(move |_| crate::menu::host::menu(key).is_none()).unwrap();
        said.send((gone, true)).unwrap();
    });
    let said: Vec<_> = heard.iter().collect();
    assert_eq!(said, [(true, false), (true, true)]);
}

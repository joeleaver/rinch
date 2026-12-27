//! A backend that lives on the event thread, as macOS's does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::hotkey::backend::fake::{self, FakeState};
use crate::hotkey::{self, HotkeyError, Permission};
use crate::shell::event_host::ask_event_thread;
use crate::shell::event_host::test_host::TestHost;

thread_local! {
    pub(super) static FORCED: Cell<bool> = const { Cell::new(false) };
    /// The event thread's fake backend.
    static FAKE: RefCell<Option<Rc<RefCell<FakeState>>>> = const { RefCell::new(None) };
}

/// What the event thread's backend was asked: the ids registered, and how
/// many keys were taken back.
fn asked() -> (Vec<String>, usize) {
    ask_event_thread(|_| {
        FAKE.with_borrow(|f| {
            let state = f.as_ref().expect("installed").borrow();
            let ids = state.registered.iter().map(|(_, _, id)| id.clone());
            (ids.collect(), state.unregistered.len())
        })
    })
    .expect("the event thread runs")
}

#[test]
fn a_backend_on_the_event_thread_is_asked_there() {
    FORCED.set(true);
    let mut host = TestHost::start();
    ask_event_thread(|_| FAKE.set(Some(fake::install()))).unwrap();
    // On this thread there is none: a call that stayed here would have to
    // start the system's own.
    let hk = hotkey::register("F8", |_| {}).expect("registered over there");
    assert_eq!(hk.shortcut().unwrap().to_string(), "F8");
    assert_eq!(asked(), (vec!["hotkey-F8".to_string()], 0));
    assert_eq!(hotkey::permission(), Permission::NotNeeded);
    drop(hk);
    assert_eq!(asked().1, 1, "a drop is posted, before this question");

    let late = hotkey::register("F9", |_| {}).unwrap();
    host.end();
    let refused = hotkey::register("F10", |_| {});
    assert!(matches!(refused, Err(HotkeyError::Platform(_))));
    drop(late); // nothing left to take it back from, and nothing waits
    FORCED.set(false);
}

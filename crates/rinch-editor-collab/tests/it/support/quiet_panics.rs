//! Silencing the panic messages of one thread, for a fuzz loop that catches
//! its trials' panics and reports them itself.
//!
//! The panic hook is the process's, and every test of this program runs in a
//! thread of one process: a test that set a no-op hook (as these loops used to)
//! silenced every other test's panic message while it ran, and one that put
//! back the hook it had taken could leave another test's no-op hook installed.
//! Here the hook is replaced once, by one that asks a thread-local flag, so a
//! [`QuietPanics`] guard quiets its own thread and no other.

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::Once;

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// While alive, panics on this thread print nothing; dropped, the thread
/// prints them again. Not `Send`: the flag it clears is this thread's.
pub struct QuietPanics {
    was: bool,
    _thread: PhantomData<*const ()>,
}

/// Quiet this thread's panic messages until the guard drops.
pub fn quiet_panics() -> QuietPanics {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if heard() {
                previous(info);
            }
        }));
    });
    QuietPanics {
        was: QUIET.replace(true),
        _thread: PhantomData,
    }
}

/// Whether a panic on this thread now reaches the hook that was there before.
fn heard() -> bool {
    // `try_with`: a thread being torn down can still panic.
    !QUIET.try_with(Cell::get).unwrap_or(false)
}

impl Drop for QuietPanics {
    fn drop(&mut self) {
        QUIET.set(self.was);
    }
}

/// The guard quiets its own thread only, and only while it lives (a nested
/// guard's drop leaves the outer one's quiet); another thread meanwhile, and
/// this one after the drop, reach the hook that was there before.
#[test]
fn a_quiet_thread_leaves_the_others_heard() {
    let outer = quiet_panics();
    assert!(!heard());
    let inner = quiet_panics();
    drop(inner);
    assert!(!heard(), "the inner guard's drop keeps the outer's quiet");
    // A quieted panic still unwinds and is caught as before.
    assert!(std::panic::catch_unwind(|| panic!("quiet")).is_err());
    assert!(
        std::thread::spawn(heard).join().unwrap(),
        "another thread is heard"
    );
    drop(outer);
    assert!(heard());
}

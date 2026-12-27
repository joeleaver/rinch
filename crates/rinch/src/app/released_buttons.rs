//! The desktop shell's proof, carried by one pointer move, that no mouse
//! button is held while a press gesture still waits for its release (issue
//! #381).
//!
//! The shell asks the OS (`shell::held_buttons`) and confirms the answer
//! against the event stream (`rinch_runtime::release_watch`) before it says
//! so; the move it says it on then ends every press gesture of the document
//! the way a press or a blur does ([`RinchApp::heal_missed_release`]), before
//! the move itself is handled as a plain hover move. A thread-local beside the
//! event rather than a field of `PlatformEvent::MouseMove`, as the pointer a
//! move comes from is (`render_surface::set_current_pointer`): the shell is
//! the only source, and an embed host's or Android's moves never carry it.
//!
//! [`RinchApp::heal_missed_release`]: super::RinchApp

use std::cell::Cell;

thread_local! {
    static REPORTED: Cell<bool> = const { Cell::new(false) };
}

/// The next `MouseMove` handed to an app proves the mouse's press was
/// released; the report is forgotten when the guard drops, taken or not.
#[cfg(any(feature = "windowing", test))]
pub(crate) fn report() -> Reported {
    REPORTED.with(|r| r.set(true));
    Reported
}

/// Whether the move being handled carries the proof; taken, so the proof
/// heals once however many documents look.
pub(super) fn take() -> bool {
    REPORTED.with(|r| r.replace(false))
}

/// Whether the move being handled carries the proof, left in place.
pub(super) fn reported() -> bool {
    REPORTED.with(Cell::get)
}

/// Forgets an untaken report when dropped.
#[cfg(any(feature = "windowing", test))]
pub(crate) struct Reported;

#[cfg(any(feature = "windowing", test))]
impl Drop for Reported {
    fn drop(&mut self) {
        REPORTED.with(|r| r.set(false));
    }
}

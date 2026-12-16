//! The windows a Windows precision touchpad's DirectManipulation could not
//! be set up for (#3658), so that `windows_touchpad::ensure` does not try
//! them again on every event.
//!
//! A window that failed never gets the module's subclass, so no
//! `WM_NCDESTROY` tells the module it is gone. The shell forgets it instead
//! when it drops the window ([`WinitWindow`]'s `Drop`, the one place every
//! window rinch made goes through: a close, a hide, the shutdown). Before
//! #3686 a failed window stayed listed after it closed, and a later window
//! that Windows gave the same handle got no DirectManipulation: its touchpad
//! scrolled by wheel messages, a line at a time.
//!
//! Windows are named by their `WindowId`, which on win32 is the window's
//! handle (`WindowId::from_raw(hwnd)`, as the module's events are queued).
//! The list is plain bookkeeping, so it is built, and tested, on every
//! platform under `cfg(test)`.
//!
//! [`WinitWindow`]: crate::shell::window::WinitWindow

use std::cell::RefCell;

use winit::window::WindowId;

thread_local! {
    // Windows live on the thread that made them, rinch's main thread.
    static FAILED: RefCell<Vec<WindowId>> = const { RefCell::new(Vec::new()) };
}

/// Whether setting `id` up failed, and it is still open.
pub(in crate::shell) fn failed(id: WindowId) -> bool {
    FAILED.with_borrow(|f| f.contains(&id))
}

/// Setting `id` up failed: it keeps its wheel messages until it closes.
pub(in crate::shell) fn note_failed(id: WindowId) {
    FAILED.with_borrow_mut(|f| {
        if !f.contains(&id) {
            f.push(id);
        }
    });
}

/// The shell dropped `id`: a later window with its handle is tried afresh.
pub(in crate::shell) fn forget(id: WindowId) {
    FAILED.with_borrow_mut(|f| f.retain(|&h| h != id));
}

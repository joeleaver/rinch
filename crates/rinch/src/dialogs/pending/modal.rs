//! A window with a file dialog open ignores input (#3146).
//!
//! The dialog is modal to its window: on macOS a sheet and on Windows an owned
//! dialog already keep input from the window, but a portal or zenity dialog on
//! Linux is another process's window, and the compositor may still deliver
//! input to ours. So rinch itself drops the window's input while a dialog it
//! parented there is open, on every platform alike, and the window keeps
//! painting, animating and running timers.
//!
//! Counted per document, on the main thread: [`begin`] when the dialog is
//! shown, [`end`] in the same main-thread callback that delivers its answer.

#[cfg(any(test, feature = "windowing"))]
use rinch_platform::{ImeEvent, PlatformEvent};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Open dialogs per document key.
    static OPEN: RefCell<HashMap<u64, u32>> = RefCell::new(HashMap::new());
}

/// A dialog modal to `doc`'s window opened.
pub(crate) fn begin(doc: u64) {
    OPEN.with(|o| *o.borrow_mut().entry(doc).or_default() += 1);
}

/// One of `doc`'s dialogs closed.
pub(crate) fn end(doc: u64) {
    let _ = OPEN.try_with(|o| {
        let mut open = o.borrow_mut();
        if let Some(n) = open.get_mut(&doc) {
            *n -= 1;
            if *n == 0 {
                open.remove(&doc);
            }
        }
    });
}

/// Whether `doc`'s window has a dialog open.
#[cfg(any(test, feature = "windowing"))]
pub(crate) fn is_open(doc: u64) -> bool {
    OPEN.try_with(|o| o.borrow().contains_key(&doc))
        .unwrap_or(false)
}

/// Whether `event` is input `doc`'s window drops now: a press, a move, a
/// wheel, a key going down, typed or composed text, a file dragged in.
///
/// What ends something already started still goes through (a button or key
/// release, a pointer cancel, the pointer leaving, a drag hover cancelled,
/// modifiers), so the press that opened the dialog is not left held; and so
/// does everything that is not input (resizes, focus, redraws, timers).
///
/// Asked by the windows' dispatch: the desktop shell's and `TestApp`'s.
#[cfg(any(test, feature = "windowing"))]
pub(crate) fn drops(doc: u64, event: &PlatformEvent) -> bool {
    let input = matches!(
        event.without_code(),
        PlatformEvent::MouseMove { .. }
            | PlatformEvent::MouseDown { .. }
            | PlatformEvent::MouseWheel { .. }
            | PlatformEvent::MouseWheelLines { .. }
            | PlatformEvent::KeyDown { .. }
            | PlatformEvent::PointerMotion { .. }
            | PlatformEvent::FileHoverEnter { .. }
            | PlatformEvent::FileDragMoved { .. }
            | PlatformEvent::FileDropped { .. }
            | PlatformEvent::Ime(
                ImeEvent::Preedit { .. } | ImeEvent::Commit(_) | ImeEvent::DeleteSurrounding { .. }
            )
    );
    input && is_open(doc)
}

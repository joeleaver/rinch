//! The dialogs that block their caller until they close.

use crate::shell::event_host::ask_event_thread;

/// Whether the dialog is made by the process's main thread for whoever asks:
/// macOS, where rfd hands a file dialog to the main run loop and waits for it.
/// Without that loop it would panic, or wait for ever.
const NEEDS_THE_LOOP: bool = cfg!(target_os = "macos");

/// Show `dialog` and wait for its answer, inside the portal runtime (#1526).
/// `None` when the event loop it needs is over.
///
/// It is called on the caller's own thread, which with an interface thread is
/// that one: the event thread is inside winit's handler when it runs what the
/// interface sends, and a dialog's nested loop there would keep winit from
/// delivering an event until the dialog closes (macOS: winit panics at the
/// first). On Windows rfd shows a dialog from any thread, on Linux and the
/// BSDs it is a request to the desktop portal or a `zenity` process, and on
/// macOS the main run loop shows it, outside winit's handler.
pub(super) fn show<R>(dialog: impl FnOnce() -> R) -> Option<R> {
    show_on(NEEDS_THE_LOOP, dialog)
}

fn show_on<R>(needs_the_loop: bool, dialog: impl FnOnce() -> R) -> Option<R> {
    // An interface that waits for the user is not stuck.
    #[cfg(feature = "windowing")]
    let _waits = crate::shell::event_host::dialogs::BlockingDialog::open();
    if needs_the_loop {
        ask_event_thread(|_| ()).ok()?;
    }
    Some(super::portal_runtime::run(dialog))
}

/// Whether a message dialog must not take the process's main thread: on macOS
/// rfd's own blocking one stops it until the user answers, run loop and all,
/// and with it the event thread.
pub(super) fn spares_the_main_thread() -> bool {
    #[cfg(feature = "windowing")]
    return cfg!(target_os = "macos") && crate::shell::event_host::is_interface_thread();
    #[cfg(not(feature = "windowing"))]
    false
}

#[cfg(all(test, feature = "windowing"))]
mod tests {
    use super::*;
    use crate::shell::event_host::test_host::TestHost;

    /// A dialog is waited for where it was asked, and the event thread goes on
    /// answering meanwhile.
    #[test]
    fn a_dialog_leaves_the_event_thread_free() {
        let here = std::thread::current().id();
        let shown_on = |needs_the_loop| show_on(needs_the_loop, || std::thread::current().id());
        assert_eq!(shown_on(true), Some(here));
        assert_eq!(shown_on(false), Some(here));

        let mut host = TestHost::start();
        assert_eq!(shown_on(true), Some(here));
        assert_eq!(shown_on(false), Some(here));
        let answered = show_on(true, || ask_event_thread(|side| side.dialogs().are_open()));
        assert_eq!(answered, Some(Ok(true)));
        host.end();
        assert_eq!(shown_on(true), None, "no loop is left to show it");
    }
}

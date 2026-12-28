//! The dialogs that block their caller until they close.

use crate::shell::event_host::ask_event_thread;

/// Whether the platform shows its dialogs on the event thread only. Windows
/// and macOS run the dialog's own nested event loop there, which goes on
/// dispatching the windows' events. On Linux and the BSDs a dialog is a request
/// to the desktop portal, or a `zenity` process, that any thread may wait for:
/// waiting on the event thread would stop its loop instead.
const ON_EVENT_THREAD: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// Show `dialog` and wait for its answer, inside the portal runtime (#1526).
/// `None` when the event loop it needs is over.
pub(super) fn show<R: Send + 'static>(dialog: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    show_on(ON_EVENT_THREAD, dialog)
}

fn show_on<R: Send + 'static>(
    event_thread: bool,
    dialog: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    let show = move || super::portal_runtime::run(dialog);
    // An interface that waits for the user is not stuck.
    #[cfg(feature = "windowing")]
    let _waits = crate::shell::event_host::dialogs::BlockingDialog::open();
    if event_thread {
        ask_event_thread(move |_| show()).ok()
    } else {
        Some(show())
    }
}

#[cfg(all(test, feature = "windowing"))]
mod tests {
    use super::*;
    use crate::shell::event_host::test_host::TestHost;

    /// Windows' and macOS's dialogs are shown by the event thread and the
    /// caller waits; a portal's are waited for where they were asked.
    #[test]
    fn a_dialog_is_shown_on_the_thread_its_platform_needs() {
        let here = std::thread::current().id();
        let shown_on = |event_thread| show_on(event_thread, || std::thread::current().id());
        // One thread: always the caller's own.
        assert_eq!(shown_on(true), Some(here));
        assert_eq!(shown_on(false), Some(here));

        let mut host = TestHost::start();
        let event_thread = ask_event_thread(|_| std::thread::current().id()).unwrap();
        assert_eq!(shown_on(true), Some(event_thread));
        assert_eq!(shown_on(false), Some(here));
        host.end();
        assert_eq!(shown_on(true), None, "no loop is left to show it");
    }
}

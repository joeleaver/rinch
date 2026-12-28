//! The dialogs that block their caller until they close.

#[cfg(feature = "windowing")]
use crate::shell::event_host::ask_event_thread;

/// Whether the dialog is made by the process's main thread for whoever asks:
/// macOS, where rfd hands a file dialog to the main run loop and waits for it.
/// Without that loop it would panic, or wait for ever.
const NEEDS_THE_LOOP: bool = cfg!(target_os = "macos");

/// Show `dialog` and wait for its answer, inside the portal runtime (#1526).
/// `None` when the event loop it needs is over. Before that loop runs, the
/// main thread shows it itself, as before `App::run`.
///
/// It is called on the caller's own thread, which with an interface thread is
/// that one: the event thread is inside winit's handler when it runs what the
/// interface sends, and a dialog's nested loop there would keep winit from
/// delivering an event until the dialog closes (macOS: winit panics at the
/// first). On Windows rfd shows a dialog from any thread, on Linux and the
/// BSDs it is a request to the desktop portal or a `zenity` process, and on
/// macOS the main run loop shows it, outside winit's handler.
pub(super) fn show<R: Send + 'static>(dialog: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    show_on(NEEDS_THE_LOOP, dialog)
}

fn show_on<R: Send + 'static>(
    needs_the_loop: bool,
    dialog: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    // An interface that waits for the user is not stuck.
    #[cfg(feature = "windowing")]
    let _waits = crate::shell::event_host::dialogs::BlockingDialog::open();
    let shown_here = super::portal_runtime::run;
    #[cfg(feature = "windowing")]
    if needs_the_loop {
        // Handed back when the loop runs: it is then shown from here.
        let asked = ask_event_thread(move |side| match side.in_loop() {
            true => Err(dialog),
            false => Ok(super::portal_runtime::run(dialog)),
        });
        return Some(asked.ok()?.unwrap_or_else(shown_here));
    }
    #[cfg(not(feature = "windowing"))]
    let _ = needs_the_loop;
    Some(shown_here(dialog))
}

/// Whether a message dialog must not take the process's main thread: on macOS
/// rfd's own blocking one stops it until the user answers, run loop and all,
/// and with it the event thread.
pub(super) fn spares_the_main_thread() -> bool {
    spares_on(cfg!(target_os = "macos"))
}

pub(crate) fn spares_on(macos: bool) -> bool {
    #[cfg(feature = "windowing")]
    let apart = crate::shell::interface_thread::is_anywhere();
    #[cfg(not(feature = "windowing"))]
    let apart = false;
    macos && apart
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

        let mut host = TestHost::with_fake_loop();
        assert_eq!(shown_on(true), Some(here));
        assert_eq!(shown_on(false), Some(here));
        let answered = show_on(true, || ask_event_thread(|side| side.dialogs().are_open()));
        assert_eq!(answered, Some(Ok(true)));
        host.end();
        assert_eq!(shown_on(true), None, "no loop is left to show it");
    }

    /// No loop runs yet, so nothing would show it for the caller: the event
    /// thread does.
    #[test]
    fn a_dialog_before_the_loop_is_the_event_threads() {
        let _host = TestHost::start();
        let event_thread = ask_event_thread(|_| std::thread::current().id()).unwrap();
        assert_eq!(
            show_on(true, || std::thread::current().id()),
            Some(event_thread)
        );
    }
}

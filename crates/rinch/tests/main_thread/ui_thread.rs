//! The one "UI" thread every test of this program runs its body on.
//!
//! The thread registers itself as the process's main thread
//! (`register_main_thread`, a process-wide `OnceLock`) with a queue-only
//! cross-thread dispatcher, before any test runs, exactly what
//! `RinchContext::new` does on its first call (`set_cross_thread_dispatcher_if_unset`,
//! then `register_main_thread`). libtest gives each `#[test]` a thread of its
//! own, and `Signal::set` panics on any thread but the registered one, so every
//! body is marshalled here (which also runs the bodies one at a time). A
//! worker's `run_on_main_thread` is then queued for this thread, the only one
//! in the process that drains the queue.
//!
//! Thread-local reactive state is shared by the tests that run here, one after
//! another, so each test drops what it made (contexts, players, workers).
//!
//! With `clipboard`, the clipboard is the in-memory test backend, for every
//! module (`editor_paste_hook`, `embed_input_paste`): the backend is
//! process-wide, and no test of this program may reach the system clipboard.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;

/// Run `f` on the shared UI thread and propagate its panic (if any) back to
/// the calling test thread.
pub fn on_ui_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    static SENDER: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("rinch-test-ui".into())
            .spawn(move || {
                // Dispatcher first, as `RinchContext::new` does: a worker's
                // send between the two would otherwise find a main thread
                // registered and no dispatcher, and panic.
                rinch_core::set_cross_thread_dispatcher_if_unset(|f| {
                    rinch_core::queue_main_callback(f);
                });
                rinch_core::register_main_thread();
                #[cfg(feature = "clipboard")]
                rinch_clipboard::use_in_memory_clipboard();
                for job in rx {
                    job();
                }
            })
            .expect("spawn ui worker");
        Mutex::new(tx)
    });

    let (result_tx, result_rx) = mpsc::channel();
    let job: Job = Box::new(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        let _ = result_tx.send(result);
    });
    sender
        .lock()
        .expect("ui sender lock")
        .send(job)
        .expect("ui worker alive");
    match result_rx.recv().expect("ui worker responded") {
        Ok(v) => v,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

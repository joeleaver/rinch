//! A stand-in for the rinch runtime: a registered main thread, a cross-thread
//! dispatcher that queues closures on rinch's own main-thread queue, and the
//! test thread a host of its own that pumps it.
//!
//! Native `fetch` parks the callback on the thread that called it and sends
//! the result back to that thread with a `HostThread` (#3201), so each test
//! thread, made a host by [`init`] ([`rinch_core::mark_host_thread`]), drains
//! its own completions and no other test's: the tests run in parallel. (Until
//! #3201 a result named no thread, and every test that pumped took a turn at a
//! process-wide lock, since a test pumping beside another could run, and so
//! drop, the other's completion.)

use std::sync::Once;

use rinch_core::{
    drain_main_callbacks, mark_host_thread, queue_main_callback, register_main_thread,
    set_cross_thread_dispatcher,
};

/// The runtime's dispatcher, as the desktop shell's: it queues on rinch's
/// main-thread queue, for the thread the closure was routed to.
fn dispatcher(f: Box<dyn FnOnce() + Send>) {
    queue_main_callback(f);
}

/// Make this test thread a host thread of the (simulated) runtime.
pub fn init() {
    static SETUP: Once = Once::new();
    // A registered main thread and a dispatcher, as an app has: which thread
    // is the main one does not matter once the test thread is a host.
    SETUP.call_once(|| {
        register_main_thread();
        set_cross_thread_dispatcher(dispatcher);
    });
    mark_host_thread();
}

/// Run the main-thread callbacks queued for this thread, as the runtime's
/// event loop does at each wake.
pub fn pump() {
    drain_main_callbacks();
}

/// What comes through `rx`, with this thread playing the runtime until then.
#[track_caller]
pub fn pumped<T>(rx: &std::sync::mpsc::Receiver<T>) -> T {
    let began = std::time::Instant::now();
    loop {
        pump();
        if let Ok(it) = rx.try_recv() {
            return it;
        }
        assert!(
            began.elapsed() < std::time::Duration::from_secs(20),
            "nothing came"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

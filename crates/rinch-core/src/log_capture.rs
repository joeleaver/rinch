//! Capturing the `tracing` events one thread emits, for tests that assert a
//! log line.
//!
//! [`capture_events`] collects the message of every event emitted on the
//! calling thread while its closure runs. Tests run on many threads of one
//! process, and since integration tests share a binary, many of them emit
//! and capture at once; captures here stay per thread, and an event inside a
//! capture is never skipped because of what another thread did.
//!
//! # Why one process-wide subscriber, not a scoped one
//!
//! The obvious helper, `tracing::subscriber::with_default` around the closure,
//! loses events. `tracing` caches each callsite's
//! [`Interest`](tracing::subscriber::Interest) in a process-wide static the
//! first time any thread reaches it, and while only one dispatcher is alive it
//! asks **the registering thread's** default, not every scoped dispatcher. So a
//! test thread with no subscriber that reaches the callsite first caches
//! `Interest::never`, and the macro then skips the event on every thread,
//! including the one capturing. Rebuilding the cache inside the capture
//! (`tracing::callsite::rebuild_interest_cache`) only narrows the window: a
//! registration on another thread can store `never` after the rebuild. That
//! dropped `rinch-ws`'s prune line in a `develop` landing run (run
//! 47205478751); a local stress loop lost it in 15 of 9,000 runs (three runs of
//! 3,000, which failed 4, 5 and 6 times).
//!
//! Here one subscriber is the global default for the whole test binary, set
//! **before `main`**, by a constructor that
//! [`install_log_capture!`](crate::install_log_capture) adds to the binary. Every thread that has no
//! scoped default resolves to it, so every interest computation asks it, and
//! it answers [`Interest::sometimes`](tracing::subscriber::Interest::sometimes):
//! "ask [`enabled`](tracing::Subscriber::enabled) per event". `enabled` and
//! `event` then consult a thread-local buffer that only [`capture_events`]
//! turns on.
//!
//! Setting it before `main` is what makes it race-free. `tracing` registers a
//! callsite by adding it to the list, computing its interest from the current
//! default, and then storing that interest. Had the subscriber been set lazily,
//! inside the first capture, a thread that computed `never` against the no-op
//! default just before could store it just after the capture rebuilt the cache,
//! and the capture would miss its event. Before `main` no test thread exists
//! and no callsite has been reached, so every registration in the binary
//! computes its interest against this subscriber, and none can be `never`.
//!
//! # Rules for a test binary that uses it
//!
//! - **Invoke [`install_log_capture!`](crate::install_log_capture) once**, at
//!   the top level of the binary (an integration test file, or the library's
//!   test module). Without it, [`capture_events`] panics and names the macro:
//!   the failure is deterministic rather than a flake.
//! - **No scoped subscribers** (`with_default`, `set_default`) anywhere in the
//!   binary: while one is alive, interest is again asked of single threads'
//!   defaults, which is the race above.
//! - **No other global subscriber.** Only one can ever be set; if something
//!   else set it first, [`capture_events`] panics rather than capture nothing.
//! - Only events emitted **on the calling thread** are captured; an event a
//!   spawned thread emits is not. To capture on another thread, call
//!   [`capture_events`] there.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, Ordering};

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};

/// What one thread is capturing: the quietest level it keeps, and the
/// messages kept so far.
struct Buffer {
    min: Level,
    messages: Vec<String>,
}

thread_local! {
    /// The calling thread's capture, while [`capture_events`] runs. `None`
    /// means this thread is not capturing and every event is disabled.
    static BUFFER: RefCell<Option<Buffer>> = const { RefCell::new(None) };
}

/// The process-wide subscriber. Stateless: everything it keeps is in
/// [`BUFFER`], per thread.
struct ThreadCapture;

/// Reads an event's `message` field.
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for ThreadCapture {
    fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
        // Never `never` and never `always`: whether an event is wanted depends
        // on the thread it is emitted on, so `enabled` decides each time.
        Interest::sometimes()
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        // Any thread may capture at any level; a lower hint would let the
        // macros skip an event before `enabled` is asked.
        Some(LevelFilter::TRACE)
    }

    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // `try_with`: an event emitted while this thread's locals are being
        // destroyed is simply not captured.
        BUFFER
            .try_with(|b| {
                b.try_borrow()
                    .is_ok_and(|b| b.as_ref().is_some_and(|b| *metadata.level() <= b.min))
            })
            .unwrap_or(false)
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        // Spans are not recorded; any non-zero id will do.
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        // Formatted before the buffer is borrowed: a field's `Debug` may itself
        // log, which re-enters here.
        let mut message = Message(String::new());
        event.record(&mut message);
        let _ = BUFFER.try_with(|b| {
            if let Ok(mut b) = b.try_borrow_mut()
                && let Some(b) = b.as_mut()
                && *event.metadata().level() <= b.min
            {
                b.messages.push(message.0);
            }
        });
    }

    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

/// `ctor`, for [`install_log_capture!`](crate::install_log_capture)'s
/// expansion, so a crate using the macro needs no dependency of its own.
#[doc(hidden)]
pub use ctor as __ctor;

/// Whether the process-start install ran, and how it went: one of
/// [`NOT_INSTALLED`], [`INSTALLED`] or [`ANOTHER_WAS_SET`].
static STATE: AtomicU8 = AtomicU8::new(NOT_INSTALLED);
const NOT_INSTALLED: u8 = 0;
const INSTALLED: u8 = 1;
const ANOTHER_WAS_SET: u8 = 2;

/// Add a constructor to this test binary that sets the capture subscriber as
/// the global default before `main`, which [`capture_events`] needs. Invoke it
/// once per test binary, at the top level of a module:
///
/// ```ignore
/// rinch_core::install_log_capture!();
/// ```
///
/// The [module docs](crate::log_capture) say why it must happen before `main`
/// rather than on the first capture.
#[macro_export]
macro_rules! install_log_capture {
    () => {
        $crate::log_capture::__ctor::declarative::ctor! {
            // SAFETY (the `unsafe` marker `ctor` asks for): the constructor
            // runs before `main`, where the standard library's runtime is not
            // set up. It only calls `__install_at_process_start`, which
            // allocates, takes `tracing`'s registry locks and stores an
            // atomic; it never panics, prints or touches thread-locals.
            #[ctor(unsafe)]
            fn __rinch_core_install_log_capture() {
                $crate::log_capture::__install_at_process_start();
            }
        }
    };
}

/// The body of [`install_log_capture!`]'s constructor: set [`ThreadCapture`]
/// as the global default and record how that went.
///
/// Runs before `main`, so it must not panic (a panic there cannot be caught,
/// and may abort without a message); a failure is recorded in [`STATE`] and
/// reported by [`capture_events`] instead. Idempotent, so a binary that ends up
/// with the constructor twice still installs once.
#[doc(hidden)]
pub fn __install_at_process_start() {
    if STATE.load(Ordering::SeqCst) == INSTALLED {
        return;
    }
    let state = if tracing::subscriber::set_global_default(ThreadCapture).is_ok() {
        INSTALLED
    } else {
        ANOTHER_WAS_SET
    };
    STATE.store(state, Ordering::SeqCst);
}

/// Panic unless the process-start install set our subscriber.
///
/// # Panics
///
/// If [`install_log_capture!`](crate::install_log_capture) is missing from
/// this test binary, or another global subscriber was set first: a capture
/// could then miss its events, and a test asserting that nothing was logged
/// would pass for the wrong reason.
fn assert_installed() {
    match STATE.load(Ordering::SeqCst) {
        INSTALLED => {}
        ANOTHER_WAS_SET => panic!(
            "another global tracing subscriber was set in this test binary before \
             `rinch_core::install_log_capture!` ran, so `capture_events` cannot see \
             any event"
        ),
        _ => panic!(
            "`capture_events` needs `rinch_core::install_log_capture!();` once in this \
             test binary, to set its subscriber before `main` (see \
             `rinch_core::log_capture`'s docs)"
        ),
    }
}

/// Run `f`, and return its result with the message of every event at `min`
/// or louder that this thread emitted while it ran, in order.
///
/// The test binary must invoke
/// [`install_log_capture!`](crate::install_log_capture) once; read the
/// [module docs](self) for what else it must not do.
///
/// # Panics
///
/// If the binary does not invoke `install_log_capture!`, or another global
/// subscriber was set before it ran.
/// A capture inside a capture collects into the inner one only, and the outer
/// one resumes after it.
pub fn capture_events<R>(min: Level, f: impl FnOnce() -> R) -> (R, Vec<String>) {
    assert_installed();

    /// Restores the enclosing capture (or none) when the closure returns or
    /// unwinds, so a panicking `f` leaves the thread as it found it.
    struct Restore(Option<Buffer>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let outer = self.0.take();
            BUFFER.with(|b| *b.borrow_mut() = outer);
        }
    }

    let outer = BUFFER.with(|b| {
        b.borrow_mut().replace(Buffer {
            min,
            messages: Vec::new(),
        })
    });
    let restore = Restore(outer);
    let result = f();
    let captured = BUFFER.with(|b| b.borrow_mut().take()).map(|b| b.messages);
    drop(restore);
    (result, captured.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    crate::install_log_capture!();

    #[test]
    fn the_subscriber_is_set_before_any_test_runs() {
        assert_eq!(STATE.load(Ordering::SeqCst), INSTALLED);
        assert!(tracing::dispatcher::has_been_set());
    }

    #[test]
    fn captures_this_threads_events_at_or_above_the_level() {
        let ((), lines) = capture_events(Level::DEBUG, || {
            tracing::trace!("too quiet");
            tracing::debug!("kept {}", 1);
            tracing::warn!("kept too");
        });
        assert_eq!(lines, ["kept 1", "kept too"]);
    }

    #[test]
    fn another_threads_events_are_not_captured() {
        let ((), lines) = capture_events(Level::TRACE, || {
            std::thread::spawn(|| tracing::warn!("elsewhere"))
                .join()
                .unwrap();
            tracing::warn!("here");
        });
        assert_eq!(lines, ["here"]);
    }

    #[test]
    fn a_nested_capture_takes_its_own_events_and_the_outer_one_resumes() {
        let (inner, outer) = capture_events(Level::TRACE, || {
            tracing::info!("before");
            let ((), inner) = capture_events(Level::TRACE, || tracing::info!("inner"));
            tracing::info!("after");
            inner
        });
        assert_eq!(inner, ["inner"]);
        assert_eq!(outer, ["before", "after"]);
    }

    /// A callsite first reached on a thread that is not capturing still
    /// reaches a capture afterwards: its interest was computed against the
    /// capture subscriber, which never answers `never`. With the old scoped
    /// subscriber inside the capture, the registration here cached `never`
    /// and the capture came back empty.
    #[test]
    fn a_callsite_first_reached_outside_any_capture_is_still_captured() {
        fn emit() {
            tracing::debug!("first reached elsewhere");
        }
        std::thread::spawn(emit).join().unwrap();
        let ((), lines) = capture_events(Level::DEBUG, emit);
        assert_eq!(lines, ["first reached elsewhere"]);
    }

    /// Many threads at one callsite at once, some capturing and some not:
    /// each capture holds exactly its own thread's events, none of another
    /// capture's and none of a non-capturing thread's.
    #[test]
    fn concurrent_captures_at_one_callsite_each_keep_only_their_own_events() {
        fn emit(thread: u32, i: u32) {
            tracing::debug!("{thread}:{i}");
        }
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(16));
        let threads: Vec<_> = (0..16)
            .map(|thread| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    let run = || (0..200).for_each(|i| emit(thread, i));
                    if thread % 2 == 0 {
                        Some(capture_events(Level::DEBUG, run).1)
                    } else {
                        run();
                        None
                    }
                })
            })
            .collect();
        for (thread, t) in (0u32..).zip(threads) {
            if let Some(lines) = t.join().unwrap() {
                let expected: Vec<_> = (0..200).map(|i| format!("{thread}:{i}")).collect();
                assert_eq!(lines, expected, "thread {thread}");
            }
        }
    }
}

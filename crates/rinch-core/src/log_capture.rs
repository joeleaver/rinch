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
//! 47205478751); a local stress loop lost it in 9 of 6,000 runs.
//!
//! Here one subscriber is the global default for the whole test binary,
//! installed once. Every thread that has no scoped default resolves to it, so
//! every interest computation asks it, and it answers
//! [`Interest::sometimes`](tracing::subscriber::Interest::sometimes): "ask
//! [`enabled`](tracing::Subscriber::enabled) per event". `enabled` and `event`
//! then consult a thread-local buffer that only [`capture_events`] turns on.
//! No thread can make a callsite `never`.
//!
//! # Rules for a test binary that uses it
//!
//! - **No scoped subscribers** (`with_default`, `set_default`) anywhere in the
//!   binary: while one is alive, interest is again asked of single threads'
//!   defaults, which is the race above.
//! - **No other global subscriber.** Only one can ever be set; if something
//!   else set it first, [`capture_events`] panics rather than capture nothing.
//! - Only events emitted **on the calling thread** are captured; an event a
//!   spawned thread emits is not. To capture on another thread, call
//!   [`capture_events`] there.

use std::cell::RefCell;
use std::sync::OnceLock;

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

/// Install [`ThreadCapture`] as the global default, once per process.
///
/// # Panics
///
/// If another global subscriber was set first: captures could then never
/// see an event, and a test asserting that nothing was logged would pass
/// for the wrong reason.
fn install() {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    let ours = *INSTALLED.get_or_init(|| {
        let ok = tracing::subscriber::set_global_default(ThreadCapture).is_ok();
        // Callsites reached before this point were registered with no
        // subscriber at all and cached `never`; recompute them against this
        // one. A registration that starts from here on finds it already.
        tracing::callsite::rebuild_interest_cache();
        ok
    });
    assert!(
        ours,
        "another global tracing subscriber was installed in this test binary, \
         so `capture_events` cannot see any event"
    );
}

/// Run `f`, and return its result with the message of every event at `min`
/// or louder that this thread emitted while it ran, in order.
///
/// Read the [module docs](self) for what a test binary using it must not do.
/// A capture inside a capture collects into the inner one only, and the outer
/// one resumes after it.
pub fn capture_events<R>(min: Level, f: impl FnOnce() -> R) -> (R, Vec<String>) {
    install();
    // Recomputed on every capture, not only at install: a callsite whose
    // registration began on another thread before the subscriber existed may
    // finish after the rebuild in `install` and store `never`. Once it has
    // finished, this pass corrects it.
    tracing::callsite::rebuild_interest_cache();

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

    /// The race this module exists for: threads with no capture reach the
    /// callsite a capturing thread is emitting from, starting with its first
    /// registration, which the five threads of round 0 contend for.
    #[test]
    fn a_capture_sees_its_event_while_other_threads_reach_the_same_callsite() {
        fn emit(round: u32) {
            tracing::debug!("round {round}");
        }
        for round in 0..200 {
            let others: Vec<_> = (0..4)
                .map(|_| std::thread::spawn(move || emit(round)))
                .collect();
            let ((), lines) = capture_events(Level::DEBUG, || emit(round));
            for t in others {
                t.join().unwrap();
            }
            assert_eq!(lines, [format!("round {round}")]);
        }
    }
}

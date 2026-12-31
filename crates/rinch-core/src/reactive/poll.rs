//! Polled signals: bridge high-frequency external sources into the reactive graph
//! without spawning a dedicated thread per source.
//!
//! See [`poll_signal`] for the typical entry point. The runtime drains the registry
//! once per frame via [`drain_polls`].

use std::cell::{Cell, RefCell};
use web_time::Instant;

use super::Signal;
use super::is_main_thread;

/// How often a polled signal should sample its source.
#[derive(Clone, Copy, Debug)]
pub enum PollRate {
    /// Sample on every render frame. Suitable for sources cheap enough that
    /// you don't care about extra reads (e.g., a single atomic load).
    EveryFrame,
    /// Sample at approximately this many times per second. Internally rounded
    /// down to a millisecond interval (e.g., `Hz(60)` becomes ~16ms).
    Hz(u32),
    /// Sample no more often than this interval in milliseconds.
    Millis(u64),
}

impl PollRate {
    fn interval_ms(self) -> u64 {
        match self {
            PollRate::EveryFrame => 0,
            PollRate::Hz(hz) => 1000 / hz.max(1) as u64,
            PollRate::Millis(ms) => ms,
        }
    }
}

/// Takes one sample; `false` when its signal is gone.
type Sample = Box<dyn FnMut(&Cell<bool>) -> bool>;

struct PollEntry {
    interval_ms: u64,
    last_fired: Instant,
    /// Fires the poll. Returns `false` once the driven signal is gone, which is
    /// [`drain_polls`]'s signal to drop this entry (issue #141, SD3). Sets the flag it
    /// is given while the app's source runs.
    run: Sample,
    /// Whether the source is running; still set after a panic that cut it.
    sampling: Cell<bool>,
    /// Whether the source is known to be [`Fn`]; see [`PollEntry::after_cut`].
    is_fn: bool,
    /// Its source was cut by a panic on the web, so it is never dropped.
    cut: bool,
    /// Whether the driven signal is still live, *without* firing the poll.
    ///
    /// Separate from `run` so an entry that is not due this frame can still be
    /// reaped. Judging liveness only on a fire would tie reclamation latency to
    /// the poll's own interval — a `PollRate::Millis(60_000)` entry would sit on
    /// its dead signal, and its captured closure, for a minute.
    alive: Box<dyn Fn() -> bool>,
}

impl PollEntry {
    /// After a panic in a drain on the web ([`crate::leftovers`]). Whether this entry
    /// can go on: if its own source was running, only one known to be [`Fn`] can, as an
    /// `FnMut` may have been cut while it changed what it owns.
    fn after_cut(&mut self) -> bool {
        self.cut |= self.sampling.take();
        !self.cut || self.is_fn
    }

    /// Drop the entry, or leak it if its source was cut.
    fn retire(self) {
        if self.cut {
            std::mem::forget(self);
        }
    }
}

thread_local! {
    static POLL_REGISTRY: RefCell<Vec<PollEntry>> = const { RefCell::new(Vec::new()) };
    /// Called after every [`poll_signal`] registration; see [`set_poll_waker`].
    static POLL_WAKER: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// Install the function a host with no frame loop of its own uses to schedule
/// [`drain_polls`].
///
/// The desktop, Android and embed hosts drain once per frame and need none.
/// The browser has no rinch frame loop — it repaints on its own — so the web
/// runtime (`rinch::install_web_runtime`, called by every `rinch_web` mount;
/// not by `RinchContext::new`, whose `update()` drains) installs a waker that
/// schedules a drain (`requestAnimationFrame` for an
/// [`EveryFrame`](PollRate::EveryFrame) poll, `setTimeout` for a timed one) and
/// keeps scheduling while polls are registered. [`poll_signal`] calls the
/// waker after each registration, so a new poll is sampled promptly.
///
/// A backend entry point, not app API.
#[doc(hidden)]
pub fn set_poll_waker(waker: fn()) {
    POLL_WAKER.with(|w| w.set(Some(waker)));
}

/// Whether any registered poll asks to be sampled on every frame
/// ([`PollRate::EveryFrame`]). With [`next_poll_due`], what a host that
/// schedules its own drains (`rinch-web`) needs to pick its next wake.
#[doc(hidden)]
pub fn polls_want_every_frame() -> bool {
    POLL_REGISTRY.with(|reg| reg.borrow().iter().any(|entry| entry.interval_ms == 0))
}

/// Bridge a high-frequency external source (audio-thread atomic, network status flag,
/// hardware sensor, …) into a `Signal<T>` without a dedicated polling thread.
///
/// The source closure is invoked on the **main thread** at most every
/// `rate.interval_ms()` milliseconds, immediately before each frame is painted.
/// The signal is only notified when the value actually changes
/// (uses [`Signal::set_if_changed`]), so subscribers don't re-run on idle reads.
///
/// `poll_signal` itself must be called from the main thread; the source closure
/// also runs on the main thread, so it does not need `Send`. It typically captures
/// an `Arc<AtomicU64>` (or similar `Send + Sync` shared state) updated from a
/// background thread.
///
/// # Example
///
/// ```ignore
/// use std::sync::Arc;
/// use std::sync::atomic::{AtomicU64, Ordering};
/// use rinch_core::reactive::{poll_signal, PollRate};
///
/// // Sample clock written from the audio thread.
/// let sample_clock: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
///
/// // 60Hz mirror into the UI without a polling thread.
/// let sc = Arc::clone(&sample_clock);
/// let playhead = poll_signal(move || sc.load(Ordering::Relaxed), PollRate::Hz(60));
///
/// // Use `playhead` like any other Signal in rsx.
/// ```
///
/// # Lifetime
///
/// **A poll lives exactly as long as the signal it drives.** [`drain_polls`]
/// drops the entry on the first drain after the signal is gone — whether or not
/// the poll was due to fire — so the registry self-prunes and the source
/// closure, along with everything it captures, is released with it.
///
/// Registering at startup therefore still gives application lifetime, because a
/// signal created outside any render has no owning scope and is never freed.
/// Registering inside a component ties the poll to that component's scope: when
/// it is removed from the tree, its signal is freed and the poll stops on the
/// next drain. Neither case needs an external flag.
pub fn poll_signal<T, F>(mut source: F, rate: PollRate) -> Signal<T>
where
    T: PartialEq + Clone + 'static,
    F: FnMut() -> T + 'static,
{
    assert!(
        is_main_thread(),
        "poll_signal must be called from the main thread; the source closure runs \
         on the main thread and is not Send"
    );

    let initial = source();
    let signal = Signal::new(initial);

    let run = move |sampling: &Cell<bool>| {
        // Check first so a dead signal never runs the source — the source may
        // have observable side effects, and a lenient `set_if_changed` on a
        // freed signal would otherwise warn on every frame forever.
        if !signal.is_alive() {
            return false;
        }
        sampling.set(true);
        let value = source();
        sampling.set(false);
        signal.set_if_changed(value);
        // Re-check: the source (or an effect it woke) may have disposed the
        // scope that owned the signal.
        signal.is_alive()
    };

    POLL_REGISTRY.with(|reg| {
        reg.borrow_mut().push(PollEntry {
            interval_ms: rate.interval_ms(),
            // Start `last_fired` in the past so the first frame fires immediately
            // if the source has already changed before paint runs.
            last_fired: crate::timer::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap_or_else(crate::timer::now),
            run: Box::new(run),
            sampling: Cell::new(false),
            is_fn: crate::__holds!(F, T: Fn() -> T),
            cut: false,
            alive: Box::new(move || signal.is_alive()),
        });
    });

    if let Some(waker) = POLL_WAKER.with(|w| w.get()) {
        waker();
    }

    signal
}

/// How long until the soonest timed poll is due, if any is.
///
/// **Why a shell needs to ask.** Card K37 stopped the Android frame loop
/// waking sixty-two times a second on a still screen: it now sleeps on the
/// looper until something happens. [`drain_polls`] runs once per iteration of
/// that loop, so a loop that never iterates never drains, and a
/// `PollRate::Hz(60)` bridge over an audio thread's atomic — a playhead, a
/// level meter, a network-status flag — would stop being sampled the moment
/// the user took their finger off the screen. That is not a hypothetical
/// consequence of the change; it is the direct one, and the loop cannot see it
/// from outside this module because the registry is a thread-local `Vec` here.
///
/// So the loop asks, and caps its sleep at the answer. `None` means nothing
/// timed is registered and the loop is free to sleep until an event, which is
/// the case for every app that has never called [`poll_signal`] — including,
/// today, every app in this repository. The cost of the question is a walk of a
/// list that is almost always empty.
///
/// **`PollRate::EveryFrame` is deliberately not counted.** It means what it
/// says: sample on every frame that is painted. A still screen paints no
/// frames, so there is nothing for it to be late for, and treating it as a
/// zero-length deadline would turn it into a busy-wait — the exact failure K37
/// exists to remove, reintroduced by the fix for it.
pub fn next_poll_due() -> Option<std::time::Duration> {
    if !is_main_thread() {
        return None;
    }
    let now = crate::timer::now();
    POLL_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter(|entry| entry.interval_ms > 0)
            .map(|entry| {
                let due = std::time::Duration::from_millis(entry.interval_ms);
                due.saturating_sub(now.duration_since(entry.last_fired))
            })
            .min()
    })
}

/// Fire any polls whose interval has elapsed, dropping those whose signal has
/// been freed.
///
/// Called by the rinch runtime once per painted frame, before
/// [`drain_main_queue`](super) and layout resolution. Application code should not
/// need to invoke this directly.
///
/// The registry is moved out for the duration of the drain, so source closures
/// run with **no borrow held**. That makes re-entrancy safe: a source that calls
/// [`poll_signal`], or that wakes an effect which does, registers into the empty
/// registry and is spliced back in afterwards instead of panicking with a
/// `BorrowMutError`. A re-entrant `drain_polls` sees an empty registry and is a
/// no-op, so no poll can fire twice in a frame.
///
/// The splice-back runs even if a source panics, on the web too, so one bad poll
/// cannot take the whole registry with it. On the web a source that panicked itself
/// goes on only if its closure is known to be an [`Fn`]; see [`Effect`](super::Effect), "After a
/// panic".
pub fn drain_polls() {
    if !is_main_thread() {
        return;
    }
    let now = crate::timer::now();

    let mut entries = POLL_REGISTRY.with(|reg| std::mem::take(&mut *reg.borrow_mut()));
    if entries.is_empty() {
        return;
    }
    // `attempt`, not a `Drop` that splices back: on the web none runs after a panic,
    // and every poll of the thread would be gone.
    let drained = crate::attempt::attempt(|| {
        let mut next = 0;
        while let Some(entry) = entries.get_mut(next) {
            let elapsed_ms = now.duration_since(entry.last_fired).as_millis() as u64;
            let keep = if entry.interval_ms == 0 || elapsed_ms >= entry.interval_ms {
                entry.last_fired = now;
                (entry.run)(&entry.sampling)
            } else {
                // Not due this frame, but still reap it if its signal has died —
                // otherwise reclamation latency would be the poll's own interval.
                (entry.alive)()
            };
            if keep {
                next += 1;
            } else {
                entries.remove(next).retire();
            }
        }
    });
    if crate::leftovers::PANIC_IS_TRAP && drained.is_err() {
        for entry in entries.extract_if(.., |entry| !entry.after_cut()) {
            tracing::error!(
                "rinch: the source of a `poll_signal` panicked and is not asked again: it is \
                 an `FnMut`, and the panic may have left what it owns half changed. Bind it \
                 with `let` before the call and keep its state in a `Cell` or a `RefCell`, \
                 and it is asked again"
            );
            entry.retire();
        }
    }
    POLL_REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        // Anything registered re-entrantly during the drain landed in `reg`; keep
        // it, ordered after the survivors.
        entries.append(&mut reg);
        *reg = entries;
    });
    if let Err(cut) = drained {
        cut.resume();
    }
}

/// Number of registered polls on this thread. Test-only: the self-pruning
/// contract is about entries *disappearing*, which is otherwise unobservable.
#[cfg(test)]
pub(crate) fn registry_len_for_tests() -> usize {
    POLL_REGISTRY.with(|reg| reg.borrow().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_signal_initial_value() {
        let counter = std::cell::Cell::new(0i32);
        let signal = poll_signal(move || counter.get(), PollRate::EveryFrame);
        assert_eq!(signal.get(), 0);
    }

    #[test]
    fn drain_polls_propagates_changes() {
        let counter = std::rc::Rc::new(std::cell::Cell::new(0i32));
        let c = std::rc::Rc::clone(&counter);
        let signal = poll_signal(move || c.get(), PollRate::EveryFrame);
        assert_eq!(signal.get(), 0);

        counter.set(42);
        drain_polls();
        assert_eq!(signal.get(), 42);

        // No change → set_if_changed no-ops, value stays the same.
        drain_polls();
        assert_eq!(signal.get(), 42);

        counter.set(7);
        drain_polls();
        assert_eq!(signal.get(), 7);
    }

    /// The three answers the Android frame loop asks this for, on one slide.
    ///
    /// Card K37 made that loop sleep with no timeout when nothing is moving,
    /// and this is the one thing that can still be owed work while it sleeps:
    /// a timed `poll_signal` is *read* by the loop rather than written to it,
    /// so no producer exists to ring the waker. Answering `None` when a `Hz`
    /// or `Millis` poll is registered would stop that poll dead the moment the
    /// user lifted a finger; answering `Some(ZERO)` for an `EveryFrame` poll
    /// would turn the idle loop into a spin.
    #[test]
    fn next_poll_due_reports_only_the_polls_that_have_a_clock() {
        assert_eq!(
            next_poll_due(),
            None,
            "an app with no polls at all must leave the loop free to sleep"
        );

        let every_frame = poll_signal(|| 0i32, PollRate::EveryFrame);
        assert_eq!(
            next_poll_due(),
            None,
            "`EveryFrame` means every frame that is painted, and a still \
             screen paints none — it is not a deadline, and treating it as \
             one would be a busy-wait"
        );

        let timed = poll_signal(|| 0i32, PollRate::Millis(500));
        assert_eq!(
            next_poll_due(),
            Some(std::time::Duration::ZERO),
            "a poll is registered with `last_fired` in the past so its first \
             sample happens immediately; the loop must not sleep past it"
        );

        drain_polls();
        let left = next_poll_due().expect("the timed poll is still registered");
        assert!(
            left > std::time::Duration::from_millis(400)
                && left <= std::time::Duration::from_millis(500),
            "having just been sampled it is next due in about its own \
             interval, got {left:?}"
        );

        // A *second* timed poll. **Do not simplify this back to one.**
        // Everything above holds with a single entry, and with a single entry
        // `min` and `max` are the same function — so nothing so far can tell
        // "the soonest deadline", which is the word in this function's name,
        // from "the latest one". Answering the latest is how a 50Hz bridge gets
        // sampled at the rate of whatever slow poll happens to share the app
        // with it: silent, and only on a still screen.
        //
        // This is the arity trap, and the fixture has to sit off it: a
        // reduction over one element cannot distinguish which reduction it is,
        // exactly as a `dt` at the nominal frame time cannot distinguish
        // per-frame from per-second. Verified by mutation — `.min()` -> `.max()`
        // survives the assertions above and dies against the one below.
        let fast = poll_signal(|| 0i32, PollRate::Hz(50));
        let soonest = next_poll_due().expect("two timed polls are still registered");
        assert!(
            soonest <= std::time::Duration::from_millis(20),
            "the 50Hz poll is due within 20ms and the 500ms one is not due for \
             most of half a second; the loop must sleep for the sooner, got \
             {soonest:?}"
        );

        // Keep both signals alive to here: `drain_polls` reaps an entry whose
        // signal has been freed, and a reaped entry would make the assertion
        // above pass for the wrong reason.
        let _ = (every_frame, timed, fast);
    }

    #[test]
    fn rate_interval_ms() {
        assert_eq!(PollRate::EveryFrame.interval_ms(), 0);
        assert_eq!(PollRate::Hz(60).interval_ms(), 16);
        assert_eq!(PollRate::Hz(1000).interval_ms(), 1);
        assert_eq!(PollRate::Millis(33).interval_ms(), 33);
    }
}

#[cfg(test)]
mod lifetime_tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn a_poll_is_dropped_once_its_signal_is_freed() {
        let reads = Rc::new(Cell::new(0));
        let r = Rc::clone(&reads);
        let signal = poll_signal(
            move || {
                r.set(r.get() + 1);
                r.get()
            },
            PollRate::EveryFrame,
        );

        assert_eq!(registry_len_for_tests(), 1);
        drain_polls();
        let reads_while_alive = reads.get();
        assert!(
            reads_while_alive >= 2,
            "the source ran while the signal lived"
        );

        signal.free_for_tests();

        drain_polls();
        assert_eq!(
            registry_len_for_tests(),
            0,
            "a poll whose signal is gone must be removed, not left spinning"
        );
        assert_eq!(
            reads.get(),
            reads_while_alive,
            "the source must not run for a freed signal"
        );

        // Still gone, and still no work, on later frames.
        drain_polls();
        assert_eq!(registry_len_for_tests(), 0);
        assert_eq!(reads.get(), reads_while_alive);
    }

    #[test]
    fn a_live_poll_registered_beside_a_dead_one_survives() {
        let doomed = poll_signal(|| 1, PollRate::EveryFrame);
        let survivor_ticks = Rc::new(Cell::new(0));
        let t = Rc::clone(&survivor_ticks);
        let _survivor = poll_signal(
            move || {
                t.set(t.get() + 1);
                t.get()
            },
            PollRate::EveryFrame,
        );
        assert_eq!(registry_len_for_tests(), 2);

        doomed.free_for_tests();
        drain_polls();

        assert_eq!(registry_len_for_tests(), 1, "only the dead entry is reaped");
        let after = survivor_ticks.get();
        drain_polls();
        assert!(survivor_ticks.get() > after, "the survivor keeps firing");
    }

    #[test]
    fn a_poll_source_may_register_another_poll() {
        // Pre-fix this was a BorrowMutError: `drain_polls` held
        // `POLL_REGISTRY.borrow_mut()` across the source closure, and
        // `poll_signal` takes `borrow_mut()` to push.
        //
        // The nested registration must happen on call #2. Call #1 is
        // `poll_signal`'s own initial read, which runs *before* it touches the
        // registry — registering from there would exercise nothing.
        let calls = Rc::new(Cell::new(0));
        let c = Rc::clone(&calls);
        let _outer = poll_signal(
            move || {
                c.set(c.get() + 1);
                if c.get() == 2 {
                    let _inner = poll_signal(|| 0u8, PollRate::EveryFrame);
                }
                0u8
            },
            PollRate::EveryFrame,
        );
        assert_eq!(calls.get(), 1, "registration read the source once");
        assert_eq!(registry_len_for_tests(), 1);

        drain_polls();

        assert_eq!(calls.get(), 2, "the drain fired the outer poll");
        assert_eq!(
            registry_len_for_tests(),
            2,
            "the poll registered during the drain is spliced back in"
        );

        // And the newcomer participates from the next frame on.
        drain_polls();
        assert_eq!(registry_len_for_tests(), 2);
    }

    #[test]
    fn a_reentrant_drain_is_a_no_op_rather_than_a_double_fire() {
        let ticks = Rc::new(Cell::new(0));
        let t = Rc::clone(&ticks);
        let _p = poll_signal(
            move || {
                t.set(t.get() + 1);
                // Re-entering the drain must not re-fire this very poll.
                drain_polls();
                t.get()
            },
            PollRate::EveryFrame,
        );
        // Registration itself invokes the source once for the initial value.
        let after_register = ticks.get();

        drain_polls();

        assert_eq!(
            ticks.get(),
            after_register + 1,
            "the poll fired exactly once for this frame"
        );
        assert_eq!(registry_len_for_tests(), 1);
    }
}

#[cfg(test)]
mod resilience_tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn a_panicking_source_does_not_destroy_the_registry() {
        // `drain_polls` moves the registry out with `mem::take`. Without a
        // splice-back on the unwind path, a single panicking source would drop
        // the moved-out Vec and silently unregister every poll on the thread.
        let survivor_ticks = Rc::new(Cell::new(0));
        let t = Rc::clone(&survivor_ticks);
        let _survivor = poll_signal(
            move || {
                t.set(t.get() + 1);
                t.get()
            },
            PollRate::EveryFrame,
        );

        // Panic on call #2. Call #1 is `poll_signal`'s own initial read, which
        // happens before the registry is ever moved out — panicking there would
        // exercise nothing.
        let calls = Rc::new(Cell::new(0));
        let c = Rc::clone(&calls);
        let _bad = poll_signal(
            move || {
                c.set(c.get() + 1);
                // Exactly one panic: the follow-up drain below must be able to
                // fire this entry again to prove the registry still works.
                if c.get() == 2 {
                    panic!("poll source blew up");
                }
                0u8
            },
            PollRate::EveryFrame,
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(registry_len_for_tests(), 2);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(drain_polls));
        assert!(result.is_err(), "the panic propagates to the caller");

        assert_eq!(
            registry_len_for_tests(),
            2,
            "both polls are still registered after the unwind"
        );

        // And the registry is still functional.
        let before = survivor_ticks.get();
        drain_polls();
        assert!(survivor_ticks.get() > before, "the survivor still fires");
    }

    #[test]
    fn a_not_due_poll_is_still_reaped_once_its_signal_dies() {
        // Liveness must not be judged only on a fire, or a slow poll would hold
        // its dead signal's closure for a whole interval.
        let signal = poll_signal(|| 0u8, PollRate::Millis(60_000));
        assert_eq!(registry_len_for_tests(), 1);

        // Registration backdates `last_fired` by 1s, so at a 60s interval this
        // entry is definitively not due.
        signal.free_for_tests();
        drain_polls();

        assert_eq!(
            registry_len_for_tests(),
            0,
            "reclamation must not wait for the poll's own interval"
        );
    }
}

#[cfg(test)]
mod waker_tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static WAKES: Cell<u32> = const { Cell::new(0) };
    }

    fn count_wake() {
        WAKES.with(|w| w.set(w.get() + 1));
    }

    /// A host with no frame loop (`rinch-web`) learns of each registration, so
    /// a poll is sampled without anything else waking the page (#1773).
    #[test]
    fn every_registration_wakes_the_installed_waker() {
        set_poll_waker(count_wake);
        let a = poll_signal(|| 0u8, PollRate::Millis(100));
        assert_eq!(WAKES.with(|w| w.get()), 1);
        assert!(
            !polls_want_every_frame(),
            "a timed poll alone wants no frames"
        );

        let b = poll_signal(|| 0u8, PollRate::EveryFrame);
        assert_eq!(WAKES.with(|w| w.get()), 2);
        assert!(polls_want_every_frame());

        b.free_for_tests();
        drain_polls();
        assert!(
            !polls_want_every_frame(),
            "the every-frame poll was reaped with its signal"
        );
        let _ = a;
    }
}

//! Each frame's performance counters: the `RinchApp` accumulators behind
//! `RINCH_PERF` and `perf_stats`, and the `ReRender` event counts a frame or a
//! pass line folds in (#2798).

use super::*;

/// `ReRender` native events queued to the desktop event loop for no counted
/// document (sent from outside any document, or from another thread),
/// process-wide and monotonic. Bumped by the shell's `send_native_event`; one
/// sent by a document this thread counts is that document's
/// ([`count_doc_rerender`], #2798). Folded into a frame's
/// `rerender_events_queued` by [`RinchApp::end_perf_frame`] when the thread
/// has one document, else into the pass's (`window_perf::end_pass`).
pub(crate) static RERENDER_EVENTS_QUEUED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

rinch_core::doc_keyed! {
    /// `ReRender` events each counted document of this thread queued (#2798).
    static DOC_RERENDERS: rinch_core::DocMap<u64> = rinch_core::DocMap::new();
}

thread_local! {
    /// The work under no counted document (the reactive runtime's, and
    /// [`RERENDER_EVENTS_QUEUED`]) already folded into a frame or a pass
    /// line, so each unit of it is counted once (#2798).
    static UNATTRIBUTED_SEEN: std::cell::Cell<(rinch_core::reactive::ReactiveCounters, u64)> =
        std::cell::Cell::new(Default::default());
}

/// Count one queued `ReRender` for the document `doc` names. A document this
/// thread counts takes it; anything else (no document, a document of another
/// thread or one nobody counts) is the pass's, in [`RERENDER_EVENTS_QUEUED`].
#[cfg_attr(not(feature = "windowing"), allow(dead_code))]
pub(crate) fn count_doc_rerender(doc: Option<u64>) {
    // The entry is made at the mount (`count_doc_rerenders`), which joins
    // the registry to the sweep's inventory; this only bumps it.
    if let Some(doc) = doc
        && DOC_RERENDERS
            .try_with_mut(|m| m.get_mut(doc).map(|n| *n += 1))
            .flatten()
            .is_some()
    {
        return;
    }
    RERENDER_EVENTS_QUEUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Count document `doc`'s `ReRender`s on their own from now on (its mount).
pub(super) fn count_doc_rerenders(doc: u64) {
    if doc != 0 {
        DOC_RERENDERS.with_mut(|m| {
            m.get_or_insert_with(doc, || 0);
        });
    }
}

/// The `ReRender`s document `doc` has queued since it was counted.
pub(super) fn doc_rerenders(doc: u64) -> u64 {
    DOC_RERENDERS
        .try_with(|m| m.get(doc).copied())
        .flatten()
        .unwrap_or(0)
}

/// The work under no counted document since it was last taken: effect runs,
/// signal writes and `ReRender`s, in that order. Taken by the frame of a
/// thread's only document, else by the pass line.
pub(crate) fn take_unattributed_perf() -> [(rinch_dom::perf::Counter, u64); 3] {
    use rinch_dom::perf::Counter;
    let now = (
        rinch_core::reactive::unattributed_reactive_counters(),
        RERENDER_EVENTS_QUEUED.load(std::sync::atomic::Ordering::Relaxed),
    );
    let (seen, rerender_seen) = UNATTRIBUTED_SEEN.with(|c| c.replace(now));
    [
        (
            Counter::EffectRuns,
            now.0.effect_runs.wrapping_sub(seen.effect_runs),
        ),
        (
            Counter::SignalNotifies,
            now.0.signal_notifies.wrapping_sub(seen.signal_notifies),
        ),
        (
            Counter::RerenderEventsQueued,
            now.1.wrapping_sub(rerender_seen),
        ),
    ]
}

/// Whether the work under no counted document belongs on a document's own
/// frame: when the thread counts at most one document, that document and the
/// thread are the same, and its line reads as the thread's (#2798).
pub(super) fn unattributed_is_the_documents() -> bool {
    rinch_core::reactive::counted_doc_count() <= 1
}

/// Held by every test that writes [`RERENDER_EVENTS_QUEUED`] and asserts an
/// exact delta on it, so two such tests on different threads of one test
/// binary cannot land inside each other's window.
#[cfg(all(test, any(feature = "windowing", feature = "android")))]
pub(crate) static RERENDER_EVENTS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl RinchApp {
    /// Add `n` to one of the document's performance counters (no-op before a
    /// document is mounted). See [`rinch_dom::perf`].
    pub fn perf_add(&self, counter: rinch_dom::perf::Counter, n: u64) {
        if let Some(doc) = &self.doc {
            doc.borrow().tree.perf.add(counter, n);
        }
    }

    /// The window label of the document's `RINCH_PERF` lines (`window 3`;
    /// `None` for the main window, and before a document is mounted).
    #[cfg(feature = "windowing")]
    pub(crate) fn perf_label(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        doc.borrow().tree.perf.label().map(str::to_owned)
    }

    /// End the current performance frame: fold in the document's own
    /// reactive work since the last call (its effects' runs, the signal
    /// writes made under it, the `ReRender`s it queued; #2798), then roll the
    /// document's counters over (see
    /// [`rinch_dom::perf::PerfCounters::end_frame`], which also prints the
    /// `RINCH_PERF` line). The work under no document is folded in too when
    /// this is the only document its thread counts, so a single window's
    /// frames read as the thread's; with several, it is the pass's
    /// (`[PERF] pass N`). The desktop shell calls this after each present and
    /// the embed context after each `update`. Returns the frame that ended.
    pub fn end_perf_frame(&mut self) -> Option<rinch_dom::perf::FrameStats> {
        use rinch_dom::perf::Counter;
        let doc = self.doc.as_ref()?;
        let key = doc.borrow().doc_key();
        let reactive = rinch_core::reactive::doc_reactive_counters(key);
        let rerender = doc_rerenders(key);
        let seen = std::mem::replace(&mut self.perf_reactive_seen, reactive);
        let rerender_seen = std::mem::replace(&mut self.perf_rerender_seen, rerender);
        let mut d = doc.borrow_mut();
        // The `font-size-adjust` searches made since layout and paint last
        // counted theirs, by the document's contexts and by the field text
        // the app shapes for hit testing, in the frame they were made in
        // (#3835).
        d.count_size_adjust_searches();
        d.tree
            .perf
            .count_size_adjust_searches(&mut self.hit_test_layout_cx);
        let perf = &mut d.tree.perf;
        perf.add(
            Counter::EffectRuns,
            reactive.effect_runs.wrapping_sub(seen.effect_runs),
        );
        perf.add(
            Counter::SignalNotifies,
            reactive.signal_notifies.wrapping_sub(seen.signal_notifies),
        );
        perf.add(
            Counter::RerenderEventsQueued,
            rerender.wrapping_sub(rerender_seen),
        );
        if unattributed_is_the_documents() {
            for (counter, n) in take_unattributed_perf() {
                perf.add(counter, n);
            }
        }
        Some(perf.end_frame())
    }

    /// The last completed performance frame (see [`Self::end_perf_frame`]).
    pub fn last_frame_perf(&self) -> rinch_dom::perf::FrameStats {
        self.doc
            .as_ref()
            .map(|d| d.borrow().tree.perf.last_frame())
            .unwrap_or_default()
    }

    /// Every counter since the last reset, the current frame included.
    pub fn total_perf(&self) -> rinch_dom::perf::FrameStats {
        self.doc
            .as_ref()
            .map(|d| d.borrow().tree.perf.total())
            .unwrap_or_default()
    }

    /// Zero the document's performance counters (current frame, last frame,
    /// total and frame count).
    pub fn reset_perf(&mut self) {
        let key = self.doc_key();
        self.perf_reactive_seen = rinch_core::reactive::doc_reactive_counters(key);
        self.perf_rerender_seen = doc_rerenders(key);
        if unattributed_is_the_documents() {
            let _ = take_unattributed_perf();
        }
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.perf.reset();
        }
    }
}

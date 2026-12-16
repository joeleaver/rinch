//! The background threads: the shared checking thread and the suggestion
//! thread.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use crate::SpellChecker;

type Job = Box<dyn FnOnce() + Send>;

static WORKER: Mutex<Option<mpsc::Sender<Job>>> = Mutex::new(None);

thread_local! {
    static INLINE_JOBS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `job` on the shared checking thread (`rinch-spellcheck`, started
/// by the first call), in the order sent. Under [`set_inline_jobs`] it
/// runs here, at once.
pub fn spawn(job: impl FnOnce() + Send + 'static) {
    // No threads on wasm32: the job runs here (the web editor slices its
    // checks across tasks itself, `rinch-editor-view`'s spellcheck).
    if cfg!(target_family = "wasm") || INLINE_JOBS.with(|i| i.get()) {
        job();
        return;
    }
    let mut worker = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    let job: Job = Box::new(job);
    let job = match worker.as_ref() {
        Some(tx) => match tx.send(job) {
            Ok(()) => return,
            Err(mpsc::SendError(job)) => job,
        },
        None => job,
    };
    let (tx, rx) = mpsc::channel::<Job>();
    let started = std::thread::Builder::new()
        .name("rinch-spellcheck".into())
        .spawn(move || {
            for job in rx {
                // A panicking checker must not take the thread (and every
                // later check) with it.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        });
    if started.is_ok() && tx.send(job).is_ok() {
        *worker = Some(tx);
    }
}

/// Runs [`spawn`]ed jobs on this thread, synchronously (tests, and hosts
/// that want checking to be deterministic).
pub fn set_inline_jobs(inline: bool) {
    INLINE_JOBS.with(|i| i.set(inline));
}

/// Whether [`set_inline_jobs`] is on for this thread (always on wasm32,
/// which has no threads).
pub fn inline_jobs() -> bool {
    cfg!(target_family = "wasm") || INLINE_JOBS.with(|i| i.get())
}

type SuggestJob = (u64, Box<dyn FnOnce() + Send>);

static SUGGEST_WORKER: Mutex<Option<mpsc::Sender<SuggestJob>>> = Mutex::new(None);
static SUGGEST_LATEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Asks `checker` for up to `max` suggestions for `word` on the one
/// suggestion thread (`rinch-spell-suggest`, started by the first call;
/// apart from the checking thread, which may be busy with a whole
/// document), and calls `done` there with them. Each call **supersedes**
/// the ones before it: a request still queued when a newer one is made is
/// dropped unrun (its `done` is never called), so repeated presses never
/// pile up. A request already running finishes. Under
/// [`set_inline_jobs`] (and on wasm32), and for a checker whose
/// [`SpellChecker::suggest_on_calling_thread`] says so (macOS's
/// `NSSpellChecker`, bound to the main thread), it runs here, at once.
pub fn suggest(
    checker: Arc<dyn SpellChecker>,
    word: String,
    max: usize,
    done: impl FnOnce(Vec<String>) + Send + 'static,
) {
    let here = checker.suggest_on_calling_thread();
    let job = move || done(checker.suggest(&word, max));
    if inline_jobs() {
        job();
        return;
    }
    let id = SUGGEST_LATEST.fetch_add(1, Ordering::AcqRel) + 1;
    if here {
        // Bound to the calling (main) thread: from the worker it would
        // only wait for this thread. Queued older requests are dropped
        // by the bump above.
        job();
        return;
    }
    let mut worker = SUGGEST_WORKER.lock().unwrap_or_else(|e| e.into_inner());
    let job: SuggestJob = (id, Box::new(job));
    let job = match worker.as_ref() {
        Some(tx) => match tx.send(job) {
            Ok(()) => return,
            Err(mpsc::SendError(job)) => job,
        },
        None => job,
    };
    let (tx, rx) = mpsc::channel::<SuggestJob>();
    let started = std::thread::Builder::new()
        .name("rinch-spell-suggest".into())
        .spawn(move || {
            for (id, job) in rx {
                if id != SUGGEST_LATEST.load(Ordering::Acquire) {
                    continue; // superseded while it waited
                }
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        });
    if started.is_ok() && tx.send(job).is_ok() {
        *worker = Some(tx);
    }
}

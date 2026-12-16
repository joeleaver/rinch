//! The clipboard worker: one thread owning the backend, the jobs posted to it,
//! and the blocking, async and rich-probe paths that post them.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::backend::{ArboardBackend, Backend, UnavailableBackend};
use crate::{ClipboardError, ClipboardResult, RichPaste};

// ── The worker ───────────────────────────────────────────────────────────────

/// One unit of clipboard work, run on the worker thread with the backend.
///
/// A closure rather than a request enum: every operation (blocking, timed,
/// async, and the combined rich probe) is "do this with the clipboard, then
/// deliver the answer yourself", and the worker never needs to know which.
pub(crate) type Job = Box<dyn FnOnce(&mut dyn Backend) + Send>;

/// A handle on a running clipboard worker.
pub(crate) struct Worker {
    tx: Sender<Job>,
}

impl Worker {
    /// Spawn a worker that builds its backend with `make`, lazily and retried
    /// per job until it succeeds.
    pub(crate) fn spawn(
        mut make: impl FnMut() -> ClipboardResult<Box<dyn Backend>> + Send + 'static,
    ) -> Worker {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("rinch-clipboard".into())
            .spawn(move || {
                ON_WORKER.with(|f| f.set(true));
                let mut backend: Option<Box<dyn Backend>> = None;
                // Ends when the last `Sender` is dropped, i.e. at process exit or
                // when a dead worker is replaced.
                while let Ok(job) = rx.recv() {
                    if backend.is_none() {
                        backend = Some(match make() {
                            Ok(b) => b,
                            Err(e) => Box::new(UnavailableBackend(e.to_string())),
                        });
                    }
                    // Retry the real backend next time if this one is the
                    // stand-in for a failed creation.
                    let mut b = backend.take().expect("backend created above");
                    job(b.as_mut());
                    if !b.is_stand_in() {
                        backend = Some(b);
                    }
                }
            })
            .expect("failed to spawn the clipboard worker thread");
        Worker { tx }
    }

    /// Post `job`. On failure the job is handed **back**, so the caller can
    /// re-post it to a replacement worker instead of losing it.
    pub(super) fn submit(&self, job: Job) -> Result<(), Job> {
        self.tx.send(job).map_err(|e| e.0)
    }
}

thread_local! {
    /// Set on the clipboard worker thread. A *blocking* call made from a job
    /// would wait on the very thread running it, so it is reported instead.
    pub(super) static ON_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The process-wide worker, spawned on first use.
///
/// `Mutex<Option<..>>` rather than a `OnceLock`: if the worker thread ever dies
/// (an arboard panic), the next call clears the slot and spawns a fresh one
/// instead of leaving the clipboard permanently dead.
pub(super) static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

/// Post `job` to the shared worker, spawning it if needed.
///
/// Returns whether it was accepted. `false` means the worker was dead *and* a
/// freshly spawned replacement would not take it either — nothing will run the
/// job, so the caller must answer its own request.
pub(super) fn submit(job: Job) -> bool {
    fn spawn_arboard_worker() -> Worker {
        Worker::spawn(|| {
            Ok(Box::new(ArboardBackend(arboard::Clipboard::new()?)) as Box<dyn Backend>)
        })
    }

    let mut guard = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    let worker = guard.get_or_insert_with(spawn_arboard_worker);
    match worker.submit(job) {
        Ok(()) => true,
        // The worker died (an arboard panic). Replace it and re-post the job we
        // got back, so one dead thread costs one clipboard operation, not all of
        // them for the rest of the process's life.
        Err(job) => guard.insert(spawn_arboard_worker()).submit(job).is_ok(),
    }
}

pub(super) fn worker_gone<T>() -> ClipboardResult<T> {
    Err(ClipboardError::AccessFailed(
        "clipboard worker unavailable".into(),
    ))
}

/// Run `op` on the worker and wait for its answer, at most `timeout`.
///
/// On timeout the job is **not** cancelled — it runs to completion on the worker
/// and its reply is dropped — so it never blocks the requests behind it.
pub(super) fn run_blocking<T: Send + 'static>(
    op: impl FnOnce(&mut dyn Backend) -> ClipboardResult<T> + Send + 'static,
    timeout: Option<Duration>,
) -> ClipboardResult<T> {
    if ON_WORKER.with(|f| f.get()) {
        return Err(ClipboardError::AccessFailed(
            "a blocking clipboard call was made from inside a clipboard callback, \
             which would wait on the worker running it; use the *_async variants"
                .into(),
        ));
    }
    let (tx, rx) = mpsc::channel();
    if !submit(Box::new(move |backend| {
        // The receiver is gone after a timeout; the send failing is the normal,
        // intended outcome there.
        let _ = tx.send(op(backend));
    })) {
        return worker_gone();
    }
    match timeout {
        None => rx.recv().unwrap_or_else(|_| worker_gone()),
        Some(d) => match rx.recv_timeout(d) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err(ClipboardError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => worker_gone(),
        },
    }
}

/// Post `op` to the worker and hand its result to `on_done` **on the worker
/// thread**. Never blocks the caller.
pub(super) fn run_async<T: Send + 'static>(
    op: impl FnOnce(&mut dyn Backend) -> ClipboardResult<T> + Send + 'static,
    on_done: impl FnOnce(ClipboardResult<T>) + Send + 'static,
) {
    // The callback lives in a slot both paths can claim, so it is invoked
    // exactly once whether the job ran or could not be posted at all. A dropped
    // callback would leave an async consumer waiting forever with nothing to
    // observe — the one outcome worse than an error.
    type Slot<T> = Arc<Mutex<Option<Box<dyn FnOnce(ClipboardResult<T>) + Send>>>>;
    let slot: Slot<T> = Arc::new(Mutex::new(Some(Box::new(on_done))));
    let claimed = slot.clone();
    let posted = submit(Box::new(move |backend| {
        let result = op(backend);
        let cb = claimed.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(cb) = cb {
            cb(result);
        }
    }));
    if !posted {
        let cb = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(cb) = cb {
            cb(worker_gone());
        }
    }
}

/// The `text/html` → bitmap → `text/plain` probe, as **one** worker job.
///
/// Chaining `paste_html`, then `has_image`/`paste_image`, then `paste_text` from
/// the caller costs one queue round-trip *and one worst-case stall* apiece; done
/// here they share a single job.
pub(super) fn rich_probe(backend: &mut dyn Backend) -> ClipboardResult<RichPaste> {
    if let Ok(html) = backend.get_html() {
        if !html.trim().is_empty() {
            return Ok(RichPaste::Html(html));
        }
    }
    if let Ok(image) = backend.get_image() {
        return Ok(RichPaste::Image(image));
    }
    match backend.get_text() {
        Ok(text) if !text.is_empty() => Ok(RichPaste::Text(text)),
        Ok(_) => Err(ClipboardError::ContentTypeMismatch),
        Err(e) => Err(e),
    }
}

/// [`rich_probe`], plus the `text/plain` flavour offered beside an html answer —
/// still **one** worker job, so the text costs no second trip (and no second
/// worst-case stall: the owner has just answered the html read).
pub(super) fn rich_with_text_probe(
    backend: &mut dyn Backend,
) -> ClipboardResult<(RichPaste, Option<String>)> {
    let rich = rich_probe(backend)?;
    let text = match rich {
        RichPaste::Html(_) => backend.get_text().ok().filter(|t| !t.is_empty()),
        RichPaste::Image(_) | RichPaste::Text(_) => None,
    };
    Ok((rich, text))
}

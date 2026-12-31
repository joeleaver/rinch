//! Starting loads and taking their answers in: the queue of answers each
//! document drains, the wasm32 queue of loads to run, and a document's purge.

use super::*;

/// A completed image load result, pending insertion into the main cache.
pub struct PendingImage {
    /// Identity of the requesting document (`RinchDocument::doc_key`) — the
    /// queue is process-global, so entries must be tagged so each document
    /// drains only its own decodes (issue #137).
    pub doc_key: u64,
    pub src: String,
    /// The picture (shared by every document that asked for it, #2757) or
    /// why there is none.
    pub result: Result<Arc<DecodedImage>, String>,
}

/// Thread-safe queue for completed image loads from background threads.
///
/// Background threads push into this; the main thread drains it during layout.
/// Entries are tagged with the requesting document's `doc_key` — each
/// document's [`ImageCache::drain_pending`] removes only its own entries.
pub(super) static PENDING_IMAGES: Mutex<Vec<PendingImage>> = Mutex::new(Vec::new());

/// The loads [`request_image_load`] started on wasm32, waiting for
/// [`run_queued_loads`]: `(flight, src, loader)`.
#[cfg(target_arch = "wasm32")]
pub(super) type QueuedLoad = (u64, String, Arc<dyn ImageLoader>);
#[cfg(target_arch = "wasm32")]
pub(super) static QUEUED_LOADS: Mutex<Vec<QueuedLoad>> = Mutex::new(Vec::new());

/// Load `src` for document `doc_key` through `loader` (the document's own;
/// an app scheme loader takes over for its scheme), and queue the answer for
/// the document's next [`ImageCache::drain_pending`].
///
/// The load is shared (#2757): a picture another document shows from the same
/// source and loader is answered at once with that picture, and a request
/// while a load of it is running waits for that load. Only otherwise does a
/// load start.
///
/// On native targets the load runs on a background thread. `wasm32` has no OS
/// threads (`std::thread::spawn` panics on `wasm32-unknown-unknown` and fails
/// on `wasm32-wasip1`), so a load runs on the UI thread. Not here, though:
/// this is reached from inside the document's borrow
/// (`NodeHandle::set_attribute`, `resolve_layout`), and a loader is app code
/// that may write a signal, whose effects write the DOM and would borrow the
/// document again (review of #2107). The host runs the queue between its
/// borrows ([`run_queued_loads`]): `RinchContext::update` and
/// `RinchContext::new` do. Before #2100 this was a no-op there: no scheme
/// loader was asked and no `background-image` loaded in an embedded context
/// in the browser.
pub fn request_image_load(doc_key: u64, src: String, loader: Arc<dyn ImageLoader>) {
    request_image_load_at(doc_key, src, loader, u32::MAX);
}

/// [`request_image_load`] for a draw that needs file level `max_level` or
/// larger (#3234): a smaller reduced level another document holds does not
/// answer it, and the file is decoded again.
pub(crate) fn request_image_load_at(
    doc_key: u64,
    src: String,
    loader: Arc<dyn ImageLoader>,
    max_level: u32,
) {
    let loader = effective_loader(&src, &loader);
    let flight = match request_shared(doc_key, &src, &loader, max_level) {
        Request::Ready(image) => {
            wake_homes(queue_answer(doc_key, src, Ok(image)).into_iter().collect());
            return;
        }
        Request::Joined => return,
        Request::Start(flight) => flight,
    };
    start_load(flight, src, loader);
}

#[cfg(target_arch = "wasm32")]
pub(super) fn start_load(flight: u64, src: String, loader: Arc<dyn ImageLoader>) {
    QUEUED_LOADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((flight, src, loader));
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn start_load(flight: u64, src: String, loader: Arc<dyn ImageLoader>) {
    // 8 MB of stack, not the 2 MB a spawned thread gets: a decoder recurses
    // over its input (#2111's review: a nested SVG overflowed 2 MB, and a
    // stack overflow aborts the process). The SVG limits keep well inside it.
    let thread_src = src.clone();
    let thread_loader = loader.clone();
    let spawned = std::thread::Builder::new()
        .name("rinch-image-load".into())
        .stack_size(8 << 20)
        .spawn(move || {
            let result = load_and_decode(&thread_src, &*thread_loader);
            wake_homes(finish_load(flight, &thread_src, thread_loader, result));
        });
    if let Err(e) = spawned {
        tracing::warn!("image load thread not started: {e}");
        // Every load produces exactly one answer, or its waiters would stay
        // "loading" for good.
        finish_load(
            flight,
            &src,
            loader,
            Err(format!("image load thread not started: {e}")),
        );
    }
}

/// Run every image load requested since the last call, on this thread, and
/// queue each answer for the documents waiting for it. Returns whether any
/// ran.
///
/// On wasm32 a load is not run where it is requested (see
/// [`request_image_load`]): a host that drives a [`RinchDocument`](crate::RinchDocument)
/// itself calls this **with no document borrowed**, before the layout that
/// should show the pictures, and lays out again when it returns `true` and
/// the layout requested more (a background's URL is requested by the cascade
/// inside layout). `RinchContext` does this in `new` and every `update`, so a
/// loader that answers at once is shown in the frame that asked.
///
/// The loader (the app's scheme loader, else the document's) and the decode
/// run here, so the cost is the frame's: a loader must answer from memory, and
/// a large picture is decoded inside the frame. A loader may write signals.
///
/// On native targets loads run on their own threads and this does nothing.
pub fn run_queued_loads() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let mut ran = false;
        loop {
            // Taken before running: a loader may (through an effect) request
            // another load, which waits for the next round.
            let loads =
                std::mem::take(&mut *QUEUED_LOADS.lock().unwrap_or_else(|e| e.into_inner()));
            if loads.is_empty() {
                return ran;
            }
            for (flight, src, loader) in loads {
                let result = load_and_decode(&src, &*loader);
                finish_load(flight, &src, loader, result);
                ran = true;
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// Whether any decode is queued for this document, or anything else its next
/// layout has to do for its image cache (a reload, a requested release).
///
/// A completed image load dirties no DOM node — the decoding thread has no idea
/// which nodes reference the source, and [`ImageCache::drain_pending`] is what
/// works that out — so a frame loop that short-circuits on "nothing is dirty"
/// skips the drain and the image never gets its intrinsic size. Anything that
/// gates layout on dirtiness has to ask this too.
pub fn has_pending(doc_key: u64) -> bool {
    // A load still queued for the host to run (wasm32) that this document
    // waits for, possibly one another document started.
    #[cfg(target_arch = "wasm32")]
    {
        let shared = shared_images();
        let waits = shared.by_src.values().flatten().any(|slot| {
            matches!(&slot.state, SlotState::Loading { waiters, .. } if waiters.contains(&doc_key))
        }) || shared.superseded.values().any(|w| w.contains(&doc_key));
        if waits {
            return true;
        }
    }
    PENDING_IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|item| item.doc_key == doc_key)
        || PENDING_RELOADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&doc_key)
        || super::release_now::release_requested(doc_key)
}

/// Remove all queued entries for a document that is being torn down.
///
/// Without this, decodes that land after a document is dropped would strand in
/// the process-global queue forever (nothing drains a dead doc_key). Called
/// from `RinchDocument::drop` (issue #137).
pub fn purge_pending(doc_key: u64) {
    purge_document(doc_key, || ());
}

/// [`purge_pending`] for a document that is dropping: `let_go` drops the
/// pictures it holds.
///
/// The pictures and the store's slots of those nobody else held go in one step
/// under the store's lock (#4022). Between the two a slot would be dead, and
/// another document's purge on another thread could take it, and with it the
/// loader it holds, to drop some time after this returned. No app code runs
/// for a picture's drop, so it is safe there.
pub(crate) fn purge_document(doc_key: u64, let_go: impl FnOnce()) {
    // The live list first: a load thread that finishes from here on finds the
    // document gone and queues nothing; one that queued before is purged below.
    LIVE_DOCUMENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&doc_key);
    PENDING_RELOADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&doc_key);
    super::release_now::forget_release_request(doc_key);
    // No longer waiting for any load (one still running answers the others,
    // or nobody), and the slots of pictures nobody holds any more go.
    let mut graveyard = Vec::new();
    let mut guard = shared_images();
    let_go();
    // An answer not drained yet holds its picture too.
    PENDING_IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|item| item.doc_key != doc_key);
    let shared = &mut *guard;
    shared.by_src.retain(|_, slots| {
        for slot in slots.iter_mut() {
            if let SlotState::Loading { waiters, .. } = &mut slot.state {
                waiters.retain(|&w| w != doc_key);
            }
        }
        bury_dead(slots, &mut graveyard);
        !slots.is_empty()
    });
    shared.superseded.retain(|_, waiters| {
        waiters.retain(|&w| w != doc_key);
        !waiters.is_empty()
    });
    // On wasm32 a load the host has not run yet, which nobody waits for any
    // more, is not run: its slot goes with it (a request from here on starts
    // a load of its own). A native load is already running on its thread.
    #[cfg(target_arch = "wasm32")]
    {
        let mut queued = QUEUED_LOADS.lock().unwrap_or_else(|e| e.into_inner());
        let orphaned: HashSet<u64> = queued
            .iter()
            .map(|load| load.0)
            .filter(|flight| {
                !shared.superseded.contains_key(flight)
                    && !shared.by_src.values().flatten().any(|slot| {
                        matches!(&slot.state, SlotState::Loading { flight: f, waiters }
                            if f == flight && !waiters.is_empty())
                    })
            })
            .collect();
        if !orphaned.is_empty() {
            let gone: Vec<QueuedLoad> = queued
                .extract_if(.., |load| orphaned.contains(&load.0))
                .collect();
            drop(queued);
            shared.by_src.retain(|_, slots| {
                graveyard.extend(slots.extract_if(.., |slot| {
                    matches!(&slot.state, SlotState::Loading { flight, .. } if orphaned.contains(flight))
                }));
                !slots.is_empty()
            });
            drop(guard);
            drop(gone);
            drop(graveyard);
            return;
        }
    }
    drop(guard);
    drop(graveyard);
}

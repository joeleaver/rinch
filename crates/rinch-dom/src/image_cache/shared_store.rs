//! The process-wide store of decoded pictures (#2757).

use super::*;

// ---------------------------------------------------------------------------
// The process-wide store of decoded pictures (#2757).
//
// Each document keeps its own [`ImageCache`]: what it asked for, what is in
// flight for it, its reload marks. The pixels are not its own. A load is keyed
// by its source **and the loader that answers it** (by the loader's identity,
// the `Arc`'s address), and every document asking the same loader for the same
// source while a decode of it is alive gets that one decode: an
// `Arc<DecodedImage>`, so its premultiplied copy, its GPU blob and its mipmap
// levels (keyed by its id, `image_minify`) are shared too.
//
// - **Ready**: the store holds a `Weak`; the documents' caches hold the `Arc`s.
//   When the last document lets go the picture is freed, and the slot is
//   dropped at the next request for that source or the next document drop.
// - **Loading**: one load is running; a document that asks meanwhile is added
//   to its waiters and gets the same answer (in-flight dedup). Failures are
//   handed to the waiters but not kept: a later request asks again, as it did
//   before the store.
// - **Reload** ([`reload_image`], or one document's own
//   [`RinchDocument::reload_image`](crate::RinchDocument::reload_image)): the
//   source's slots are forgotten, so the next request loads it fresh. A load in
//   flight still answers the documents that were waiting for it (each
//   document's cache then discards an answer that predates its reload, as
//   before), but nobody joins it any more and its answer is not kept.
//
// - **Levels** (#3234, `draw_size`): a document that holds a reduced level of
//   the picture in place of the file's pixels records it in the slot
//   ([`note_reduced`]), weakly too. A document asking for the source while
//   the file's pixels are gone takes the largest level still held (and
//   decodes the file again only if it draws it larger); one asking for a
//   larger size than every level held starts a load, the levels kept.
//
// A document whose loader is its own (an app that set
// `tree.image_loader` per window) shares only with documents holding the same
// `Arc`: a loader that could answer differently per document is never asked
// once for two of them. Scheme loaders are process-wide by construction, and
// the default file loader is one instance ([`default_file_loader`]).
// ---------------------------------------------------------------------------

/// One loader's state for one source.
pub(super) struct Slot {
    /// The loader this slot is keyed by. Held so its address cannot be
    /// reused by another loader while the slot exists.
    pub(super) loader: Arc<dyn ImageLoader>,
    pub(super) state: SlotState,
    /// Reduced levels of the picture documents hold (#3234), in any state.
    pub(super) levels: Vec<Weak<DecodedImage>>,
}

pub(super) enum SlotState {
    Loading { flight: u64, waiters: Vec<u64> },
    Ready(Weak<DecodedImage>),
}

impl Slot {
    fn is_for(&self, loader: &Arc<dyn ImageLoader>) -> bool {
        std::ptr::addr_eq(Arc::as_ptr(&self.loader), Arc::as_ptr(loader))
    }

    fn is_dead(&self) -> bool {
        matches!(&self.state, SlotState::Ready(w) if w.strong_count() == 0)
            && self.levels.iter().all(|w| w.strong_count() == 0)
    }

    /// The picture a request that can draw file level `max_level` takes: the
    /// file's pixels when a document holds them, else the largest level held
    /// that is no smaller than `max_level` asks.
    fn best(&self, max_level: u32) -> Option<Arc<DecodedImage>> {
        if let SlotState::Ready(weak) = &self.state
            && let Some(image) = weak.upgrade()
        {
            return Some(image);
        }
        self.levels
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|level| level.level() <= max_level)
            .min_by_key(|level| level.level())
    }
}

#[derive(Default)]
pub(super) struct SharedImages {
    /// The slots by source; a source shown through several loaders has one
    /// slot per loader.
    pub(super) by_src: HashMap<String, Vec<Slot>>,
    /// The waiters of loads in flight whose source was reloaded meanwhile:
    /// they still get its answer, which is not kept.
    pub(super) superseded: HashMap<u64, Vec<u64>>,
    pub(super) next_flight: u64,
}

impl SharedImages {
    /// The live picture `loader` gave for `src`, if a document still holds it
    /// (the file's pixels, or the largest reduced level held, #3234).
    fn ready(&self, src: &str, loader: &Arc<dyn ImageLoader>) -> Option<Arc<DecodedImage>> {
        self.by_src
            .get(src)?
            .iter()
            .find(|slot| slot.is_for(loader))
            .and_then(|slot| slot.best(u32::MAX))
    }
}

pub(super) static SHARED_IMAGES: LazyLock<Mutex<SharedImages>> =
    LazyLock::new(|| Mutex::new(SharedImages::default()));

pub(super) fn shared_images() -> std::sync::MutexGuard<'static, SharedImages> {
    SHARED_IMAGES.lock().unwrap_or_else(|e| e.into_inner())
}

/// How many loads the store has started, process-wide (a test's count).
pub(super) static LOADS_STARTED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// How many image loads have been started in this process: one per source and
/// loader however many documents ask at once or while it is shown (#2757).
#[doc(hidden)]
pub fn loads_started() -> u64 {
    LOADS_STARTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The decoded pictures the store knows to be alive, and the bytes of their
/// pixels: what all documents together hold, each picture counted once.
#[doc(hidden)]
pub fn shared_images_held() -> (usize, usize) {
    let shared = shared_images();
    let mut seen = HashSet::new();
    let mut bytes = 0;
    for slot in shared.by_src.values().flatten() {
        let file = match &slot.state {
            SlotState::Ready(weak) => Some(weak),
            SlotState::Loading { .. } => None,
        };
        for image in file
            .into_iter()
            .chain(&slot.levels)
            .filter_map(Weak::upgrade)
        {
            if seen.insert(image.id()) {
                bytes += image.data.len();
            }
        }
    }
    (seen.len(), bytes)
}

/// The picture another document already shows for `src` through the loader
/// that answers it for a document whose own loader is `doc_loader`, if any:
/// a document asking for it takes this instead of loading it again (#2757).
///
/// A document takes it through [`ImageCache::take_shared`], which records the
/// source first: a picture looked up here and put in a cache afterwards misses
/// a reload that lands in between.
///
/// A `data:` URL is not shared: it is decoded in place, per document, and
/// none is ever in the store.
pub fn shared_image(src: &str, doc_loader: &Arc<dyn ImageLoader>) -> Option<Arc<DecodedImage>> {
    if src.starts_with("data:") {
        return None;
    }
    let loader = effective_loader(src, doc_loader);
    shared_images().ready(src, &loader)
}

/// The answer for `src` now, when the built-in [`register_rgba`] registry is
/// what answers it (#2857): its pixels are decoded and in memory already, so a
/// document takes them in the frame that names the source, with no load
/// thread and no wait for the next drain. An element whose picture moves from
/// one registered name to another then draws the new picture in the frame that
/// applies the change, and an unknown or unregistered name fails in that frame
/// too. `None` for any other source, and for a `rinch-image:` source an app's
/// own scheme loader has taken over: those load as before.
///
/// The picture goes through the shared store as a load's would (#2757): a
/// picture another document already shows under `src` is that one, and one
/// made here is kept for the next document that asks, while one shows it. A
/// load of `src` still in flight (a reload) keeps its slot; this answer is
/// then the document's own until that load lands.
///
/// The caller marks `src` loading in its cache before it calls this
/// ([`ImageCache::mark_loading`]), and starts an ordinary load
/// ([`request_image_load`]) when this answers `None`.
///
/// [`register_rgba`]: rinch_core::image::register_rgba
pub(crate) fn resolve_registered(src: &str) -> Option<Result<Arc<DecodedImage>, String>> {
    let mut graveyard = Vec::new();
    let result = {
        // The registry is read under the store's lock, as a load's answer is
        // kept under it (`finish_load`): a reload of `src` from another
        // thread (`register_rgba`, `unregister_rgba`) forgets the store's
        // slot (`forget_shared`) either before this read, which then sees
        // the new pixels, or after the slot is pushed. The caller has
        // recorded the source in its cache first (`ImageCache::mark_loading`),
        // so a reload that comes after finds this document holding it and
        // queues one for it (review of #2860, as #2760's was for
        // `take_shared`). Both are needed: with the record after the read,
        // the reload's `forget_shared` and its scan of `LIVE_DOCUMENTS` can
        // fall between this push and the record, and miss the document; with
        // the read before the lock, a whole `register_rgba` can fall between
        // the read and the push, and its reload, queued for the document,
        // finds the stale slot pushed after its `forget_shared` and serves it
        // again.
        //
        // Lock order: store, then registry; never the reverse. This holds the
        // store's lock while `registered_rgba_answer` takes `SCHEME_LOADERS`
        // and `RGBA_IMAGES` for reading. `register_rgba` and
        // `unregister_rgba` let go of `RGBA_IMAGES` before `reload_image`,
        // which copies the reloaders out of `RELOADERS` before calling them;
        // the reloader here takes the store's lock (`forget_shared`) and,
        // after letting it go, `LIVE_DOCUMENTS` and `PENDING_RELOADS`.
        // `register_image_scheme` takes `SCHEME_LOADERS` alone. No path holds
        // the registry's lock or the app loaders' while taking the store's
        // (`registered_rgba_two_threads_2860_tests` would hang on one).
        let mut shared = shared_images();
        let (loader, answer) = rinch_core::image::registered_rgba_answer(src)?;
        let slots = shared.by_src.entry(src.to_string()).or_default();
        bury_dead(slots, &mut graveyard);
        let held = slots.iter().find(|slot| slot.is_for(&loader));
        if let Some(Slot {
            state: SlotState::Ready(weak),
            ..
        }) = held
            && let Some(image) = weak.upgrade()
        {
            return Some(Ok(image));
        }
        let in_flight = held.is_some();
        let result = match answer {
            ImageLoadResult::Decoded {
                width,
                height,
                rgba,
            } => decoded_rgba_image(width, height, rgba).map(Arc::new),
            ImageLoadResult::Failed(error) => Err(error),
            ImageLoadResult::Loaded(_) => Err(format!("the {src} registry answered encoded bytes")),
        };
        if let Ok(image) = &result
            && !in_flight
        {
            slots.push(Slot {
                loader,
                state: SlotState::Ready(Arc::downgrade(image)),
                levels: Vec::new(),
            });
        }
        if slots.is_empty() {
            shared.by_src.remove(src);
        }
        result
    };
    // Dead slots (and the loaders they hold) drop outside the store's lock.
    drop(graveyard);
    Some(result)
}

/// Record `level`, a reduced level of the picture `src` through the loader
/// that answers it for a document whose own loader is `doc_loader`, which a
/// document now holds in place of the file's pixels (#3234): a document asking
/// for the source later takes it rather than decoding the file again. Nothing
/// is recorded when the store has no slot for it (the source was reloaded
/// since, and the level is of the old picture).
pub(crate) fn note_reduced(
    src: &str,
    doc_loader: &Arc<dyn ImageLoader>,
    level: &Arc<DecodedImage>,
) {
    let loader = effective_loader(src, doc_loader);
    let mut shared = shared_images();
    let Some(slot) = shared
        .by_src
        .get_mut(src)
        .and_then(|slots| slots.iter_mut().find(|slot| slot.is_for(&loader)))
    else {
        return;
    };
    slot.levels.retain(|w| w.strong_count() > 0);
    if !slot
        .levels
        .iter()
        .any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(level)))
    {
        slot.levels.push(Arc::downgrade(level));
    }
    drop(shared);
    // The loader (app code) drops outside the store's lock.
    drop(loader);
}

/// Forget what the store knows of `src`, through every loader, so that the
/// next request loads it fresh: the store's half of a reload. Documents keep
/// the pictures they hold until their own reload replaces them.
pub(crate) fn forget_shared(src: &str) {
    let mut shared = shared_images();
    let Some(mut slots) = shared.by_src.remove(src) else {
        return;
    };
    for slot in &mut slots {
        if let SlotState::Loading { flight, waiters } = &mut slot.state {
            shared.superseded.insert(*flight, std::mem::take(waiters));
        }
    }
    drop(shared);
    // The slots (and the loaders they hold, app code) drop outside the lock.
    drop(slots);
}

/// Move `slots`' dead ones into `graveyard`, to be dropped once the store's
/// lock is released (a slot holds a loader, app code whose drop may run
/// anything).
pub(super) fn bury_dead(slots: &mut Vec<Slot>, graveyard: &mut Vec<Slot>) {
    graveyard.extend(slots.extract_if(.., |slot| slot.is_dead()));
}

/// Drop the store's dead slots for `released`, sources a document's sweep
/// lets go of (`ImageCache::sweep`), and `pictures`, its holds on them: a
/// picture no document holds any more is freed, and its slot (with the loader
/// it holds) goes now rather than at the next request for a source that may
/// never be asked for again. In one step under the store's lock, as for a
/// dropping document ([`purge_document`]).
pub(super) fn bury_released(released: &[String], pictures: impl Sized) {
    let mut graveyard = Vec::new();
    {
        let mut shared = shared_images();
        drop(pictures);
        for src in released {
            if let Some(slots) = shared.by_src.get_mut(src.as_str()) {
                bury_dead(slots, &mut graveyard);
                if slots.is_empty() {
                    shared.by_src.remove(src.as_str());
                }
            }
        }
    }
    // Dead slots (and the loaders they hold) drop outside the store's lock.
    drop(graveyard);
}

/// Whether the store has a slot for `src` under any loader, live or dead: a
/// test's check that a source let go of leaves no key behind (a `data:` URL's
/// key is its whole payload).
#[doc(hidden)]
pub fn shared_store_has_slot(src: &str) -> bool {
    shared_images().by_src.contains_key(src)
}

/// What a request for a source found in the store.
pub(super) enum Request {
    /// A document shows it: here it is.
    Ready(Arc<DecodedImage>),
    /// A load of it is running; the requester waits for it.
    Joined,
    /// Nothing: this load, numbered, is to be started.
    Start(u64),
}

/// Ask the store for `src` through `loader` on behalf of `doc_key`, for a draw
/// that needs file level `max_level` or larger (`u32::MAX`: any picture will
/// do, a first request; a regrow asks for its draw's level, #3234).
pub(super) fn request_shared(
    doc_key: u64,
    src: &str,
    loader: &Arc<dyn ImageLoader>,
    max_level: u32,
) -> Request {
    let mut graveyard = Vec::new();
    let request = request_shared_locked(doc_key, src, loader, max_level, &mut graveyard);
    drop(graveyard);
    request
}

pub(super) fn request_shared_locked(
    doc_key: u64,
    src: &str,
    loader: &Arc<dyn ImageLoader>,
    max_level: u32,
    graveyard: &mut Vec<Slot>,
) -> Request {
    let mut shared = shared_images();
    let SharedImages {
        by_src,
        next_flight,
        ..
    } = &mut *shared;
    let flight = *next_flight;
    let slots = by_src.entry(src.to_string()).or_default();
    bury_dead(slots, graveyard);
    let start = Request::Start(flight);
    let loading = SlotState::Loading {
        flight,
        waiters: vec![doc_key],
    };
    let request = match slots.iter_mut().find(|slot| slot.is_for(loader)) {
        Some(slot) => match (slot.best(max_level), &mut slot.state) {
            (Some(image), _) => return Request::Ready(image),
            (None, SlotState::Loading { waiters, .. }) => {
                waiters.push(doc_key);
                return Request::Joined;
            }
            // Only levels smaller than the draw needs are held (the slot is
            // alive, so dead ones were dropped above): the file is loaded
            // again, and the levels are kept for the documents they fit.
            (None, state @ SlotState::Ready(_)) => {
                *state = loading;
                start
            }
        },
        None => {
            slots.push(Slot {
                loader: loader.clone(),
                state: loading,
                levels: Vec::new(),
            });
            start
        }
    };
    *next_flight += 1;
    LOADS_STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    request
}

/// A load numbered `flight` of `src` through `loader` has answered: keep the
/// picture (unless the source was reloaded meanwhile) and queue the answer for
/// every document that was waiting for it. Returns those documents' threads,
/// for the caller to wake ([`wake_homes`]) once the locks are let go.
///
/// The load lets go of what it holds before the store's lock is let go
/// (#3836). The picture: the last answer queued takes the load's `Arc`
/// ([`hand_out`]), and with no document to take it, it is dropped there. The
/// loader: while the slot holds it too, the load's `Arc` is dropped there as
/// well (not the last, so no loader's `Drop` runs under the lock). An answer
/// is reached only behind this lock, drained from the queue or upgraded from
/// the slot's `Weak` by another request, so from then on the only strong
/// references to the picture are the queued answers and the documents'
/// caches, and to the loader the slot's and the documents'. When every
/// document has let go of a picture it is freed then, deterministically.
///
/// Before, the answer was cloned into the queue and the load's thread kept
/// its own `Arc` (and its loader) until it returned: a document could drain
/// the answer, show the picture, let go of it and sweep it while that thread
/// had not yet run its last line, and the picture outlived the sweep that
/// dropped it (`removing_a_src_lets_go_of_its_picture` failed once in CI).
///
/// Lock order: the store, then `LIVE_DOCUMENTS`, then `PENDING_IMAGES`
/// ([`queue_answer`]). No path takes the store's lock while holding either of
/// the other two.
pub(super) fn finish_load(
    flight: u64,
    src: &str,
    loader: Arc<dyn ImageLoader>,
    result: Result<DecodedImage, String>,
) -> HashSet<rinch_core::HostThread> {
    finish_load_in(shared_images(), flight, src, loader, result)
}

/// [`finish_load`] with the store already locked, which it unlocks. The tests
/// call it to set a load up and finish it with nothing in between: any
/// document that drops, on any thread, buries every source's dead slots.
pub(super) fn finish_load_in(
    mut shared: std::sync::MutexGuard<'static, SharedImages>,
    flight: u64,
    src: &str,
    loader: Arc<dyn ImageLoader>,
    result: Result<DecodedImage, String>,
) -> HashSet<rinch_core::HostThread> {
    let answer = result.map(Arc::new);
    let mut graveyard = Vec::new();
    // The load's loader, when the slot no longer holds it (the source was
    // reloaded meanwhile): it may be the last, so it drops after the lock.
    let mut unheld_loader = Some(loader);
    let homes = {
        let mut waiters = None;
        if let Some(slots) = shared.by_src.get_mut(src)
            && let Some(at) = slots.iter().position(|slot| {
                unheld_loader.as_ref().is_some_and(|l| slot.is_for(l))
                    && matches!(slot.state, SlotState::Loading { flight: f, .. } if f == flight)
            })
        {
            // The slot holds the same loader: this one is not the last.
            unheld_loader = None;
            let slot = &mut slots[at];
            let state = match &answer {
                // Kept for the next document that asks, while one shows it.
                Ok(image) => SlotState::Ready(Arc::downgrade(image)),
                // Not kept: a later request asks again.
                Err(_) => SlotState::Ready(Weak::new()),
            };
            if let SlotState::Loading { waiters: w, .. } = std::mem::replace(&mut slot.state, state)
            {
                waiters = Some(w);
            }
            bury_dead(slots, &mut graveyard);
            if slots.is_empty() {
                shared.by_src.remove(src);
            }
        }
        let waiters = waiters
            .or_else(|| shared.superseded.remove(&flight))
            .unwrap_or_default();
        let homes = hand_out(src, answer, waiters);
        drop(shared);
        homes
    };
    // Dead slots (and the loaders they hold) drop outside the store's lock,
    // and before this load's own loader: `image_cache::tests`'s
    // `a_finished_load_holds_nothing_once_its_answer_is_queued` probes the
    // counts from a buried slot's loader `Drop`, while the load holds its own.
    drop(graveyard);
    drop(unheld_loader);
    homes
}

/// Queue `answer` for each of `waiters`, the last one taking it, so none of
/// it is left with the caller (with no waiter it is dropped here). Returns the
/// threads of the documents one was queued for, to wake once no lock is held
/// ([`wake_homes`]).
fn hand_out(
    src: &str,
    answer: Result<Arc<DecodedImage>, String>,
    waiters: Vec<u64>,
) -> HashSet<rinch_core::HostThread> {
    let mut homes = HashSet::new();
    let Some((&last, rest)) = waiters.split_last() else {
        return homes;
    };
    for &doc_key in rest {
        homes.extend(queue_answer(doc_key, src.to_string(), answer.clone()));
    }
    homes.extend(queue_answer(last, src.to_string(), answer));
    homes
}

/// Queue a load's answer for `doc_key`'s next drain, if the document is still
/// there: an answer queued for a dropped one is never drained. The live list
/// is held across the push, and [`purge_pending`] leaves it first, so a
/// document that drops meanwhile either purges this answer or stops it here.
/// Answers the thread to wake for it: the document's, `None` when it is gone.
pub(super) fn queue_answer(
    doc_key: u64,
    src: String,
    result: Result<Arc<DecodedImage>, String>,
) -> Option<rinch_core::HostThread> {
    let live = LIVE_DOCUMENTS.lock().unwrap_or_else(|e| e.into_inner());
    let home = live.get(&doc_key)?.home;
    PENDING_IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(PendingImage {
            doc_key,
            src,
            result,
        });
    Some(home)
}

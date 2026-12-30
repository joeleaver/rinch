//! A document's own record of the pictures it asked for: [`ImageCache`].

use super::*;

/// State of an image in the cache.
pub(super) enum ImageState {
    /// Image is currently being loaded/decoded on a background thread.
    ///
    /// `reload` is set when [`reload_image`] named this source while the load
    /// was in flight: the answer on its way was asked for *before* the app
    /// said the source changed, so it is discarded when it lands and the
    /// source is asked for once more.
    Loading { reload: bool },
    /// Image has been decoded and is ready to paint. Shared: every document
    /// showing the same source through the same loader holds this one image
    /// (#2757, [`shared_image`]).
    Decoded(Arc<DecodedImage>),
    /// Image loading or decoding failed.
    #[allow(dead_code)]
    Failed(String),
}

/// One source's entry in an [`ImageCache`]: its state, and what the sweep
/// that lets go of unused pictures ([`super::retention`]) needs to know of it.
pub(super) struct Entry {
    pub(super) state: ImageState,
    /// Put there by the app ([`ImageCache::insert_decoded`],
    /// [`ImageCache::insert_shared`]): no loader is known to answer the
    /// source, so the entry is never swept.
    pub(super) pinned: bool,
    /// No node used the source at the last sweep, which kept the entry for
    /// one more: the next sweep drops it if still no node uses it.
    pub(super) idle: bool,
    /// The smallest file level a regrow of this picture was for
    /// (`u32::MAX`: none): it is never reduced past it again, so a picture
    /// drawn at two sizes by turns is not decoded again at each turn
    /// (`draw_size`, #3234).
    pub(super) floor: u32,
    /// When the last node using the source let go of it, as a stamp of the
    /// cache's release clock (`0`: never noted): of the pictures no node
    /// uses, the ones let go of longest ago are dropped first when they are
    /// over [`UNUSED_BUDGET_BYTES`]
    /// (`retention`).
    pub(super) released_at: u64,
    /// The last regrow of the picture held failed (its loader answered an
    /// error, or there is none): it is not decoded again for a larger draw
    /// until the entry's picture is replaced (a reload's answer), so a
    /// failing loader is not asked again at every paint (`draw_size`).
    pub(super) regrow_failed: bool,
}

/// Cache of loaded images, keyed by source string (file path or URL).
pub struct ImageCache {
    pub(super) entries: HashMap<String, Entry>,
    /// The document this cache belongs to (`0`: none, as for a cache made on
    /// its own), whose entry in [`LIVE_DOCUMENTS`] records each source the
    /// cache comes to hold, so that [`reload_image`] reaches it.
    pub(super) doc_key: u64,
    /// Sources whose in-flight answer was discarded by [`Self::drain_pending`]
    /// because a reload was asked for meanwhile: the document starts them again.
    pub(super) retries: Vec<String>,
    /// The **decoded** sources whose reload is in flight (the entry stays
    /// `Decoded`, so the picture stays on screen). The value is the mark
    /// `Loading { reload }` carries for a source with no picture: a further
    /// reload was asked for while this one was out, so its answer is discarded
    /// when it lands and the source asked for once more. Removed when the
    /// reload's answer is taken.
    pub(super) reloading: HashMap<String, bool>,
    /// Sources whose load [`Self::drain_pending`] found failed (and with no
    /// picture to keep): their `<img>`s now show a placeholder (#2309).
    pub(super) newly_failed: Vec<String>,
    /// Failed sources whose reload is in flight ([`Self::shows_failure`]).
    /// Removed when the reload's answer is taken.
    pub(super) retrying_failed: HashSet<String>,
    /// How many load answers (a picture, or a failure) [`Self::drain_pending`]
    /// has taken into the cache. A shell compares it to see that pictures
    /// arrived since it last painted a document it does not present: a hidden
    /// window it prepared (#2633).
    answers_taken: u64,
    /// When this cache lets go of the pictures nothing uses any more, and
    /// what it has let go of (`retention`).
    pub(super) retention: super::retention::Retention,
    /// The draws paint noted for a size the level held does not fit
    /// (`draw_size`, #3234).
    pub(super) noted: super::draw_size::NotedDraws,
    /// The decoded sources whose load in flight decodes their file again at
    /// a larger size than the level held (`draw_size`): each is in
    /// `reloading` too, which keeps the picture on screen meanwhile.
    pub(super) regrowing: HashSet<String>,
    /// Regrow answers [`Self::drain_pending`] took in, for the document to
    /// repaint their users ([`Self::take_regrown`]).
    pub(super) regrown: Vec<String>,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageCache {
    /// Create a new empty image cache.
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            doc_key: 0,
            retries: Vec::new(),
            reloading: HashMap::new(),
            newly_failed: Vec::new(),
            retrying_failed: HashSet::new(),
            answers_taken: 0,
            retention: super::retention::Retention::default(),
            noted: Default::default(),
            regrowing: HashSet::new(),
            regrown: Vec::new(),
        }
    }

    /// How many load answers this cache has taken in ([`Self::drain_pending`]),
    /// a shown picture taken away by `unregister_rgba` counted as one.
    pub fn answers_taken(&self) -> u64 {
        self.answers_taken
    }

    /// Bind the cache to its document, so [`reload_image`] reaches the
    /// sources it comes to hold.
    pub(crate) fn set_doc_key(&mut self, doc_key: u64) {
        self.doc_key = doc_key;
    }

    /// Record `src` in `state`. Every entry is made here, so that a source
    /// new to the cache is noted in [`LIVE_DOCUMENTS`] for [`reload_image`].
    /// An entry replaced stays pinned if it was, keeps its floor, and is no
    /// longer idle.
    pub(super) fn put(&mut self, src: String, state: ImageState) {
        self.put_entry(src, state, false);
    }

    /// [`Self::put`], pinning the entry when `pin` is set.
    fn put_entry(&mut self, src: String, state: ImageState, pin: bool) {
        if self.doc_key != 0 && !src.starts_with("data:") && !self.entries.contains_key(&src) {
            let mut live = LIVE_DOCUMENTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(doc) = live.get_mut(&self.doc_key)
                && !doc.held.contains(src.as_str())
            {
                doc.held.insert(Arc::from(src.as_str()));
            }
        }
        self.retention.note_put(&state);
        match self.entries.entry(src) {
            std::collections::hash_map::Entry::Occupied(mut held) => {
                let held = held.get_mut();
                self.retention.note_dropped(&held.state);
                held.state = state;
                held.pinned |= pin;
                held.idle = false;
                held.regrow_failed = false;
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(Entry {
                    state,
                    pinned: pin,
                    idle: false,
                    floor: u32::MAX,
                    regrow_failed: false,
                    released_at: 0,
                });
            }
        }
    }

    /// Get a decoded image if available.
    pub fn get(&self, src: &str) -> Option<&DecodedImage> {
        self.get_shared(src).map(|img| &**img)
    }

    /// [`Self::get`] as the shared handle the cache holds: the same `Arc` in
    /// every document showing `src` through the same loader (#2757).
    pub fn get_shared(&self, src: &str) -> Option<&Arc<DecodedImage>> {
        match self.entries.get(src).map(|e| &e.state) {
            Some(ImageState::Decoded(img)) => Some(img),
            _ => None,
        }
    }

    /// Check if a source is already in the cache (in any state).
    pub fn contains(&self, src: &str) -> bool {
        self.entries.contains_key(src)
    }

    /// Mark a source as currently loading.
    pub fn mark_loading(&mut self, src: String) {
        self.put(src, ImageState::Loading { reload: false });
    }

    /// Whether loading or decoding `src` failed (and nothing has asked for it
    /// again since).
    pub fn is_failed(&self, src: &str) -> bool {
        matches!(
            self.entries.get(src).map(|e| &e.state),
            Some(ImageState::Failed(_))
        )
    }

    /// Whether `src` has no picture because its load failed, including while
    /// a reload of that failure is in flight: an `<img>` naming it keeps its
    /// placeholder (#2309) until the reload's answer lands, rather than
    /// blanking it for the reload (whose answer may well be another failure).
    pub fn shows_failure(&self, src: &str) -> bool {
        self.is_failed(src) || self.retrying_failed.contains(src)
    }

    /// Forget what is known about `src` so that it is asked for again: the
    /// cache half of [`reload_image`]. Returns whether the caller should start
    /// a load for it now.
    ///
    /// - A **failed** source goes back to loading: `true`.
    /// - A **decoded** one keeps its pixels on screen until the new answer
    ///   replaces them (no flash of an empty box): `true`. If the new load
    ///   fails, the pixels it had are kept.
    /// - One whose load is **in flight** — a first load, or the reload of a
    ///   failed or decoded source that has not been answered yet — is marked,
    ///   so the answer on its way is discarded and the source asked for once
    ///   more ([`Self::take_retries`]): `false`, nothing to start yet. However
    ///   many reloads are asked for while one load is out, one load follows
    ///   it, so the last answer taken was asked for after the last reload.
    /// - A source nothing has asked for has nothing to forget: `false`. It is
    ///   loaded fresh when an element first names it.
    ///
    /// A caller that gets `true` must start the load
    /// ([`request_image_load`]): the source counts as in flight until that
    /// load's answer is drained.
    pub fn begin_reload(&mut self, src: &str) -> bool {
        match self.entries.get_mut(src).map(|e| &mut e.state) {
            Some(state @ ImageState::Failed(_)) => {
                *state = ImageState::Loading { reload: false };
                self.retrying_failed.insert(src.to_string());
                true
            }
            Some(ImageState::Decoded(_)) => match self.reloading.get_mut(src) {
                // A reload or a regrow (`draw_size`) is out: its answer
                // predates the reload, so it is dropped and the source asked
                // for once more, as a reload's (and a box may change).
                Some(again) => {
                    *again = true;
                    self.regrowing.remove(src);
                    false
                }
                None => {
                    self.reloading.insert(src.to_string(), false);
                    true
                }
            },
            Some(ImageState::Loading { reload }) => {
                *reload = true;
                false
            }
            None => false,
        }
    }

    /// The sources [`Self::drain_pending`] discarded an answer for because a
    /// reload was asked for while it was in flight. They are marked loading;
    /// the caller starts their loads.
    pub fn take_retries(&mut self) -> Vec<String> {
        std::mem::take(&mut self.retries)
    }

    /// The sources [`Self::drain_pending`] recorded as failed since the last
    /// call, each once per answer: what an `<img>` naming one draws changed
    /// from nothing to its placeholder (#2309).
    pub fn take_newly_failed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.newly_failed)
    }

    /// Insert a decoded image into the cache.
    ///
    /// The app's own picture: the cache keeps it for the document's life,
    /// used or not, since no loader may know the source (the sweep that lets
    /// go of unused pictures, in `image_cache/retention.rs`, passes it by). A
    /// load the document later takes in for the source replaces the pixels
    /// and keeps it so.
    pub fn insert_decoded(&mut self, src: String, image: DecodedImage) {
        self.insert_shared(src, Arc::new(image));
    }

    /// A picture the document can get again from its source (a `data:` URL
    /// decoded in place, a `register_rgba` picture resolved in place): put in
    /// the cache as a load's answer is, so the sweep may drop it once no node
    /// uses it.
    pub(crate) fn insert_reloadable(&mut self, src: String, image: Arc<DecodedImage>) {
        self.put(src, ImageState::Decoded(image));
    }

    /// Take the picture another document shows for `src` (through the loader
    /// that answers it for a document whose own loader is `doc_loader`), if
    /// any: `true`, and it is in the cache now (#2757). `false` leaves `src`
    /// marked loading, and the caller starts its load ([`request_image_load`]).
    ///
    /// The source is recorded (and so noted in `LIVE_DOCUMENTS`) **before**
    /// the store is asked: a [`reload_image`] from another thread that lands
    /// after the lookup has found this document holding the source and queued
    /// a reload for it, which its next drain applies to the picture taken
    /// here. Looked up first, such a reload saw no holder and queued nothing,
    /// and the picture it replaced was kept for good (review of #2760).
    pub fn take_shared(&mut self, src: &str, doc_loader: &Arc<dyn ImageLoader>) -> bool {
        self.mark_loading(src.to_string());
        match shared_image(src, doc_loader) {
            Some(image) => {
                self.put(src.to_string(), ImageState::Decoded(image));
                true
            }
            None => false,
        }
    }

    /// Drop every entry: what a document lets go of as it is torn down, so
    /// that [`purge_pending`] finds the shared pictures only it held already
    /// dead and drops their slots (and loaders) with it.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.noted.0.get_mut().clear();
        self.regrowing.clear();
        self.regrown.clear();
        self.retention.note_cleared();
    }

    /// [`Self::insert_decoded`] for a picture another document may hold too.
    /// Kept for the document's life, as that is.
    pub fn insert_shared(&mut self, src: String, image: Arc<DecodedImage>) {
        self.put_entry(src, ImageState::Decoded(image), true);
    }

    /// Mark a source as failed.
    pub fn mark_failed(&mut self, src: String, error: String) {
        self.put(src, ImageState::Failed(error));
    }

    /// Whether a load's answer for `src` is still on its way: a first load, or
    /// a reload or regrow of a failed or decoded source.
    pub(crate) fn load_out(&self, src: &str) -> bool {
        self.reloading.contains_key(src)
            || matches!(
                self.entries.get(src).map(|e| &e.state),
                Some(ImageState::Loading { .. })
            )
    }

    /// The `register_rgba` name `src` was unregistered, and no load for it is
    /// out: let go of its picture with no load to find that out (#3026).
    /// While `named` (a node shows `src`) it is recorded as an unknown name
    /// is, failed and newly so, so its `<img>`s get their placeholder and a
    /// later registration reloads it; otherwise its entry goes.
    pub(crate) fn take_away(&mut self, src: &str, named: bool) {
        self.reloading.remove(src);
        self.retrying_failed.remove(src);
        self.regrowing.remove(src);
        if named {
            // What was painted with the picture is stale, as after an answer.
            self.answers_taken += 1;
            self.newly_failed.push(src.to_string());
            let error = "the image was unregistered".to_string();
            self.put(src.to_string(), ImageState::Failed(error));
        } else if let Some(entry) = self.entries.remove(src) {
            self.retention.note_dropped(&entry.state);
            let released = [src.to_string()];
            forget_held(self.doc_key, &released);
            bury_released(&released);
        }
    }

    /// Take in an answer resolved in place ([`resolve_registered`]), as
    /// [`Self::drain_pending`] takes a load's: a picture is in the cache now; a
    /// failure is recorded and listed among the newly failed, so an `<img>`
    /// naming it shows its placeholder at the next drain (#2309), which comes
    /// before this frame's layout.
    pub(crate) fn take_resolved(&mut self, src: &str, answer: Result<Arc<DecodedImage>, String>) {
        match answer {
            Ok(image) => self.insert_reloadable(src.to_string(), image),
            Err(error) => {
                log_failure(src, &error);
                self.newly_failed.push(src.to_string());
                self.put(src.to_string(), ImageState::Failed(error));
            }
        }
    }

    /// Drain this document's entries from the pending images queue and insert
    /// them into this cache. Entries tagged with a different `doc_key` are left
    /// queued for their own document (issue #137).
    ///
    /// Returns the list of source strings that were newly decoded (for re-layout).
    pub fn drain_pending(&mut self, doc_key: u64) -> Vec<String> {
        let pending: Vec<PendingImage> = PENDING_IMAGES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extract_if(.., |item| item.doc_key == doc_key)
            .collect();
        let mut newly_decoded = Vec::new();
        for item in pending {
            // A reload was asked for while this load was in flight: its answer
            // predates whatever changed, so it is dropped and asked for again.
            if let Some(ImageState::Loading { reload }) =
                self.entries.get_mut(&item.src).map(|e| &mut e.state)
                && *reload
            {
                *reload = false;
                self.retries.push(item.src);
                continue;
            }
            // The same for the reload of a picture that is on screen: a
            // further reload was asked for while this one was out. The retry
            // is the reload now in flight, with nothing asked for behind it.
            if let Some(again) = self.reloading.get_mut(&item.src) {
                if *again {
                    *again = false;
                    self.retries.push(item.src);
                    continue;
                }
                self.reloading.remove(&item.src);
            }
            self.retrying_failed.remove(&item.src);
            self.answers_taken += 1;
            let regrow = self.take_regrow_answer(&item.src);
            match item.result {
                // The same picture at a larger size (`draw_size`): no box
                // changes, its users only repaint.
                Ok(img) if regrow => {
                    self.regrown.push(item.src.clone());
                    self.put(item.src, ImageState::Decoded(img));
                }
                Ok(img) => {
                    newly_decoded.push(item.src.clone());
                    self.put(item.src, ImageState::Decoded(img));
                }
                Err(e) => {
                    log_failure(&item.src, &e);
                    if regrow {
                        self.note_regrow_failed(&item.src);
                    }
                    // A reload of a picture that is on screen keeps it there,
                    // unless the picture was taken away: a `register_rgba`
                    // name unregistered draws nothing, not a stale picture.
                    if !matches!(
                        self.entries.get(&item.src).map(|e| &e.state),
                        Some(ImageState::Decoded(_))
                    ) || rinch_core::image::is_unregistered_rgba(&item.src)
                    {
                        self.newly_failed.push(item.src.clone());
                        self.put(item.src, ImageState::Failed(e));
                    }
                }
            }
        }
        newly_decoded
    }
}

/// Log a load that failed: a warning, except for a `register_rgba` name that
/// is not registered. That is a removal the app asked for, or a name it has
/// not registered yet, and both are supported (#3026).
fn log_failure(src: &str, error: &str) {
    if rinch_core::image::is_unregistered_rgba(src) {
        tracing::debug!("no picture for {src}: {error}");
    } else {
        tracing::warn!("Image load failed for {src}: {error}");
    }
}

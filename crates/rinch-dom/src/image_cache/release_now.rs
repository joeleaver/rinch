//! Letting go of every picture no node uses, when the app asks
//! ([`release_unused_images`]), rather than when the retention rules
//! (`retention`) find a sweep due.

use super::*;

/// The live documents [`release_unused_images`] asked to sweep everything
/// unused, waiting for their next layout ([`take_release_request`]). A
/// document leaves it at that layout or when it drops ([`purge_pending`]).
static RELEASE_REQUESTED: LazyLock<Mutex<HashSet<u64>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// The desktop half of [`rinch_core::image::release_unused_images`]: every
/// live document, at its next layout, drops each cached picture no node in
/// its slab uses, with no grace period and no budget. Pictures still loading, being reloaded or retried,
/// and pinned ones (inserted decoded by the app) are kept, as at any sweep.
///
/// Callable from **any thread**: it records the request and wakes each
/// document's thread, and [`has_pending`] answers `true` for each document until its
/// layout has acted on it, so a frame loop that only lays out when something
/// is dirty comes round to it.
pub fn release_unused_images() {
    let homes = {
        let live = LIVE_DOCUMENTS.lock().unwrap_or_else(|e| e.into_inner());
        let mut asked = RELEASE_REQUESTED.lock().unwrap_or_else(|e| e.into_inner());
        asked.extend(live.keys().copied());
        live.values().map(|doc| doc.home).collect()
    };
    wake_homes(homes);
}

/// Ask this one document to drop, at its next layout, every cached picture no
/// node uses: [`release_unused_images`] for a host that holds the document.
pub(crate) fn request_release(doc_key: u64) {
    RELEASE_REQUESTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(doc_key);
}

/// Whether a release is waiting for this document's next layout.
pub(super) fn release_requested(doc_key: u64) -> bool {
    RELEASE_REQUESTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&doc_key)
}

/// Take this document's waiting release, if any.
pub(super) fn take_release_request(doc_key: u64) -> bool {
    RELEASE_REQUESTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&doc_key)
}

/// Drop this document's waiting release: it is being torn down.
pub(super) fn forget_release_request(doc_key: u64) {
    take_release_request(doc_key);
}

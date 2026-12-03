//! Letting go of the pictures nothing in the document uses any more.
//!
//! A document's [`ImageCache`] is keyed by source, and nodes do not hold their
//! pictures: paint looks each one up by the source its element names
//! (`<img src>`, a `background-image` or `mask-image` `url()`). So an entry
//! outlives the elements that asked for it, and before this an app paging
//! through pictures (an image viewer, HTML mail, a file browser's thumbnails)
//! kept every picture it had shown, decoded, for the life of the window:
//! measured with `examples/mem-probe`'s `gallery` scene, 14.7 MB a page.
//!
//! **Mark and sweep, amortized.** [`NodeTree::release_unused_images`] runs at
//! each layout, after the cascade has noted this frame's image URLs and
//! their loads have started. It does nothing unless the cache has grown
//! enough since the last sweep ([`Retention::due`]): by more than
//! [`SWEEP_FLOOR_ENTRIES`] entries and twice the entries the last sweep
//! *needed* (used, in flight or pinned), or by more than [`SWEEP_FLOOR_BYTES`]
//! and twice the decoded bytes those held. Only an entry added to the cache
//! moves it towards that, so a frame that loads nothing pays one comparison,
//! and each sweep's walk over the node slab is paid for by at least the floor
//! in new entries (or bytes). Then it marks every source a live slab node uses
//! ([`sources_used_by`]) and drops the entries no node uses, but never one a
//! load is in flight for, one the app put there itself, or one that was still
//! used at the sweep before (see [`ImageCache::sweep`]).
//!
//! **A grace period of one sweep.** An entry is dropped only when no node used
//! it at this sweep *and* at the one before: the first sweep to find it
//! unused marks it idle and keeps it. So a view toggled away and back (an
//! `if`, a tab, a collapsed panel, all of which discard their nodes) finds its
//! pictures still there unless the cache took in at least the floor's worth
//! of others meanwhile, rather than reloading them and drawing empty boxes
//! until they land.
//!
//! **The bound.** With `N` the entries a sweep needs and `T` =
//! `max(SWEEP_FLOOR_ENTRIES, 2 N)` the growth that brings on the next sweep,
//! a sweep keeps the `N` it needs and the idle entries, which are those that
//! came in or went out of use since the sweep before: at most `T + N` more.
//! So the cache holds at most `2 T + 3 N` entries, and the same of decoded
//! bytes with [`SWEEP_FLOOR_BYTES`]: a bound set by what the document uses,
//! not by how much it has shown. Basing `T` on what a sweep kept, idle
//! entries included, would let each sweep keep more than the last, without
//! bound.
//!
//! Reference counting per source was the alternative: a count on every
//! `src` write, every cascade's style swap, every node discarded, kept exact
//! across `remove` and re-insertion, `display: contents` and generated
//! boxes. Each of those is a place to miss a decrement, and a missed one is
//! either the leak again or a picture dropped while it is drawn. The sweep
//! reads what paint reads, so it cannot disagree with it.
//!
//! **"Uses"** is every node in the slab, attached or not: a node taken out
//! with `remove` (not `discard`) is alive and may be put back, so its picture
//! stays. A `display: none` element is in the slab too, and keeps its
//! `src` and its computed style's URLs.
//!
//! **Pinned.** A picture the app put in the cache itself
//! ([`ImageCache::insert_decoded`], [`ImageCache::insert_shared`]) is never
//! dropped: nothing says a loader can answer its source, so dropped it would
//! come back as a broken image. It stays for the document's life, as every
//! entry did before. What the document decodes in place (a `data:` URL, a
//! `register_rgba` picture) is not pinned: its source gives it again.
//!
//! **Freed:** the dropped `Arc<DecodedImage>` was the document's hold on the
//! shared store's picture (#2757); when no other document holds it the
//! pixels are freed, and the store's dead slot for the source is dropped
//! with it ([`bury_released`]), as is the source in the document's
//! `LIVE_DOCUMENTS` entry ([`forget_held`]), so neither grows with pages
//! either. A source used again after its entry was dropped loads again, as a
//! first use does: an `<img src>` written asks for it (a `data:` URL is
//! decoded again from its key), and the cascade notes a `url()` it does not
//! find in the cache.

use super::*;
use crate::node::{Node, NodeTree};

/// A cache holding no more entries than this is not swept, whatever it holds
/// unused.
pub const SWEEP_FLOOR_ENTRIES: usize = 64;

/// A cache holding no more decoded bytes than this (32 MiB) is not swept on
/// account of its bytes.
pub const SWEEP_FLOOR_BYTES: usize = 32 << 20;

/// What an [`ImageCache`] holds, what its last sweep kept, and what its
/// sweeps did.
#[derive(Default)]
pub(super) struct Retention {
    /// The pixel bytes of the decoded entries (`DecodedImage::data`).
    held_bytes: usize,
    /// The entries the last sweep kept, idle ones included (`0` before the
    /// first): what the cache's growth is measured from.
    kept_entries: usize,
    /// The decoded bytes the last sweep kept.
    kept_bytes: usize,
    /// The entries the last sweep needed: used, in flight or pinned (not the
    /// idle ones it kept for their grace period).
    needed_entries: usize,
    /// The decoded bytes those held.
    needed_bytes: usize,
    /// Sweeps run.
    sweeps: u64,
    /// Entries dropped by them.
    evicted: u64,
}

impl Retention {
    /// An entry in `state` was put in the cache.
    pub(super) fn note_put(&mut self, state: &ImageState) {
        self.held_bytes += bytes_of(state);
    }

    /// An entry in `state` left the cache (replaced or dropped).
    pub(super) fn note_dropped(&mut self, state: &ImageState) {
        self.held_bytes = self.held_bytes.saturating_sub(bytes_of(state));
    }

    /// Every entry left the cache.
    pub(super) fn note_cleared(&mut self) {
        self.held_bytes = 0;
        self.kept_entries = 0;
        self.kept_bytes = 0;
        self.needed_entries = 0;
        self.needed_bytes = 0;
    }

    /// Whether a cache of `entries` entries has grown enough since the last
    /// sweep for another to pay for its walk (see the module docs' bound).
    fn due(&self, entries: usize) -> bool {
        entries.saturating_sub(self.kept_entries) > SWEEP_FLOOR_ENTRIES.max(2 * self.needed_entries)
            || self.held_bytes.saturating_sub(self.kept_bytes)
                > SWEEP_FLOOR_BYTES.max(2 * self.needed_bytes)
    }
}

/// The pixel bytes an entry in `state` holds.
fn bytes_of(state: &ImageState) -> usize {
    match state {
        ImageState::Decoded(image) => image.data.len(),
        ImageState::Loading { .. } | ImageState::Failed(_) => 0,
    }
}

impl ImageCache {
    /// How many sources the cache has an entry for, in any state.
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// The pixel bytes of the decoded pictures the cache holds (each counted
    /// in full, though another document may hold it too).
    pub fn decoded_bytes(&self) -> usize {
        self.retention.held_bytes
    }

    /// How many sweeps have run ([`NodeTree::release_unused_images`]).
    #[doc(hidden)]
    pub fn sweeps(&self) -> u64 {
        self.retention.sweeps
    }

    /// How many entries the sweeps have dropped.
    #[doc(hidden)]
    pub fn evictions(&self) -> u64 {
        self.retention.evicted
    }

    /// Whether the cache has grown enough since the last sweep for another.
    pub(crate) fn sweep_due(&self) -> bool {
        self.retention.due(self.entries.len())
    }

    /// Drop every entry whose source `in_use` says no node uses now or at
    /// the last sweep, and return how many were dropped. An entry unused now
    /// but used then (or new since) is marked idle and kept for one more
    /// sweep (the module docs' grace period).
    ///
    /// Never dropped, used or not, is an entry the app put there itself
    /// (`pinned`: no loader may know its source), or one a load's answer is still owed
    /// to or acted on: one `Loading` (a first load, or a failed source's
    /// reload), a picture whose reload is out (`reloading`), a failure being
    /// retried (`retrying_failed`), a source whose retry the document has not
    /// started yet (`retries`), and a failure whose `<img>`s have not been
    /// given their placeholder and `error` event yet (`newly_failed`).
    /// Dropping one of those would leave its answer with no entry to land in
    /// (it would then be put back as a fresh entry, and a failure would skip
    /// the placeholder and `onerror` it owes), so they wait for a later
    /// sweep.
    pub(crate) fn sweep(&mut self, in_use: impl Fn(&str) -> bool) -> usize {
        let ImageCache {
            entries,
            doc_key,
            retries,
            reloading,
            newly_failed,
            retrying_failed,
            retention,
            ..
        } = self;
        let mut released = Vec::new();
        let (mut needed_entries, mut needed_bytes) = (0, 0);
        entries.retain(|src, entry| {
            let needed = entry.pinned
                || in_use(src)
                || matches!(entry.state, ImageState::Loading { .. })
                || reloading.contains_key(src)
                || retrying_failed.contains(src)
                || retries.iter().any(|s| s == src)
                || newly_failed.iter().any(|s| s == src);
            if needed {
                entry.idle = false;
                needed_entries += 1;
                needed_bytes += bytes_of(&entry.state);
                return true;
            }
            if !entry.idle {
                entry.idle = true;
                return true;
            }
            retention.note_dropped(&entry.state);
            released.push(src.clone());
            false
        });
        retention.kept_entries = entries.len();
        retention.kept_bytes = retention.held_bytes;
        retention.needed_entries = needed_entries;
        retention.needed_bytes = needed_bytes;
        retention.sweeps += 1;
        retention.evicted += released.len() as u64;
        // The entries' `Arc`s are dropped already, so a picture only this
        // document held is dead now, and its slot goes with it.
        if !released.is_empty() {
            forget_held(*doc_key, &released);
            bury_released(&released);
        }
        released.len()
    }
}

/// The image sources `node` uses: its `src` attribute (an `<img>`'s picture;
/// paint reads it from any element, so it is counted on any) and every
/// `url()` its computed style paints (`background-image` layers and
/// `mask-image`, `ComputedStyle::paint_image_urls`).
pub(crate) fn sources_used_by(node: &Node) -> impl Iterator<Item = &str> {
    node.attributes
        .get("src")
        .map(|s| s.as_str())
        .into_iter()
        .chain(node.computed_style.paint_image_urls())
}

impl NodeTree {
    /// Let go of the pictures no node in the slab uses, when the cache has
    /// grown enough since the last sweep to pay for the walk (see the
    /// [module docs](self)). Called at each layout, after the cascade's image
    /// URLs have been asked for.
    pub(crate) fn release_unused_images(&mut self) {
        if !self.image_cache.sweep_due() {
            return;
        }
        let mut in_use: HashSet<&str> = HashSet::new();
        for (_, node) in self.nodes.iter() {
            in_use.extend(sources_used_by(node));
        }
        let released = self.image_cache.sweep(|src| in_use.contains(src));
        self.perf.bump(crate::perf::Counter::ImageCacheSweeps);
        self.perf
            .add(crate::perf::Counter::ImageCacheEvictions, released as u64);
    }
}

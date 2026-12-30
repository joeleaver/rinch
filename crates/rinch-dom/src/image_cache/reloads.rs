//! Reloading a source in every document that holds it ([`reload_image`]),
//! and the live documents a reload reaches.

use super::*;

/// Sources [`reload_image`] named, one entry per live document, waiting for
/// that document's next [`RinchDocument::drain_pending_images`](crate::RinchDocument::drain_pending_images).
///
/// Keyed by document, so asking whether a document has any, taking them and
/// purging them touch that document's entry alone, and each entry carries the
/// set of what it holds, so [`reload_image`] answers "is this source queued
/// already" with one lookup however many are (issue #1473: it scanned the
/// whole queue per live document, under this mutex). A document with nothing
/// queued has no entry: only [`reload_image`] makes one, only for a document
/// for a document in [`LIVE_DOCUMENTS`] whose cache holds the source, and the
/// drain and [`purge_pending`] remove it whole.
pub(super) static PENDING_RELOADS: LazyLock<Mutex<HashMap<u64, ReloadQueue>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// One document's undrained reloads: the sources in the order they were first
/// named, and the same sources as a set. Both are written by [`Self::push`]
/// alone and leave together, so they cannot disagree.
#[derive(Default)]
pub(super) struct ReloadQueue {
    order: Vec<Arc<str>>,
    queued: HashSet<Arc<str>>,
}

impl ReloadQueue {
    /// Queue `src` unless it is queued already.
    fn push(&mut self, src: &str) {
        note_reload_queue_step();
        if !self.queued.contains(src) {
            let src: Arc<str> = Arc::from(src);
            self.queued.insert(src.clone());
            self.order.push(src);
        }
    }
}

/// What the process knows of a live document.
#[derive(Default)]
pub(super) struct LiveDocument {
    /// The interface thread it lives on, where an answer for it wakes a frame.
    pub(super) home: rinch_core::HostThread,
    /// The sources its cache holds, `data:` ones aside.
    pub(super) held: HashSet<Arc<str>>,
}

/// Wake each of `homes` once, for something its documents take at their next
/// layout.
///
/// The desktop event loop runs on `ControlFlow::Wait`, so without this a decode
/// sits in the queue until some other input happens to arrive: an `<img src>`
/// set while the app is otherwise idle stays 0x0 and unpainted, in practice
/// forever. An empty callback is the cheapest thing that goes through the
/// platform's wake. Called with no lock held: it runs the host's waker.
///
/// *Promptness only*, never the correctness guarantee: an embedded host may
/// have no waker (its game loop is already turning), and the desktop coalesces
/// its wakes. What guarantees the drain is [`has_pending`], which every host's
/// "is there anything to do?" gate consults.
pub(super) fn wake_homes(homes: HashSet<rinch_core::HostThread>) {
    for home in homes {
        home.wake();
    }
}

/// The `doc_key` of every live [`RinchDocument`](crate::RinchDocument), with
/// the sources its [`ImageCache`] holds (`data:` ones aside), so a reload asked
/// for from any thread reaches each document that knows the source, and no
/// entry is ever queued for a document that can no longer drain it.
///
/// A document whose cache does not hold a source has nothing to reload for it
/// ([`ImageCache::begin_reload`] answers `false`), so it is not told (#1493):
/// a queued entry opens its frame gate ([`has_pending`]), which made every
/// other window or embedded context lay itself out and ask for a redraw on
/// each reload, to find nothing to do. A source joins the set the first time
/// the cache records it and leaves it when a sweep drops the cache's entry
/// for it ([`forget_held`], `ImageCache::sweep`) or the document drops.
pub(super) static LIVE_DOCUMENTS: LazyLock<Mutex<HashMap<u64, LiveDocument>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Ask every document to load `src` again: the way a picture that failed to
/// load, or whose bytes have changed, gets another go without a restart. The
/// desktop half of [`rinch_core::image::reload_image`], which is what an app
/// calls (as `rinch::image::reload_image`) so that the same line works in a
/// browser build.
///
/// A load's answer is cached by source string, **failures included**: once a
/// loader has answered [`ImageLoadResult::Failed`] for a source, no element
/// that names it asks again. An app whose loader can answer late (a file that
/// is still downloading, a blob that has not been synced yet) calls this when
/// the bytes exist, and every `<img>` and `background-image` naming `src`, in
/// every window, picks the picture up: its box takes the decoded size and it
/// is painted, as for a first load.
///
/// Callable from **any thread**; it queues the request and wakes those
/// documents' threads, and each document acts on it at its next layout. What happens per
/// document depends on what it knew ([`ImageCache::begin_reload`]): a failed
/// source is loaded again; a decoded one is loaded again and keeps showing its
/// old pixels until the new ones land; one whose load is still in flight (a
/// first load, or an earlier reload) has that answer discarded and is asked
/// for once more, so an answer that was already on its way cannot beat the
/// reload, and any number of reloads asked for while one load is out cost one
/// more load; a source no element has asked for is left alone (it loads fresh
/// when one does) — and is not even queued for that document, so a reload
/// wakes only the documents that hold the source (#1493). `data:` sources
/// never change and are ignored. An unregistered
/// `rinch-image` name is not loaded at all: its picture is let go of at that
/// layout (#3026).
///
/// `src` is the cache key: it must be the source **exactly as the element or
/// stylesheet spelled it**, scheme case included (`MyApp:x` and `myapp:x` go
/// to one loader and are two sources).
pub fn reload_image(src: &str) {
    if src.is_empty() || src.starts_with("data:") {
        return;
    }
    // The next request loads it fresh, so the documents' reloads below share
    // one new load (#2757).
    forget_shared(src);
    let mut homes = HashSet::new();
    {
        let live = LIVE_DOCUMENTS.lock().unwrap_or_else(|e| e.into_inner());
        let mut reloads = PENDING_RELOADS.lock().unwrap_or_else(|e| e.into_inner());
        for (&doc_key, doc) in live.iter() {
            if doc.held.contains(src) {
                homes.insert(doc.home);
                reloads.entry(doc_key).or_default().push(src);
            }
        }
    }
    // Promptness only, as for a finished decode: `has_pending` is what makes
    // every host's frame gate come round to the drain.
    wake_homes(homes);
}

thread_local! {
    /// See [`reload_queue_steps`].
    static RELOAD_QUEUE_STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(super) fn note_reload_queue_step() {
    RELOAD_QUEUE_STEPS.with(|steps| steps.set(steps.get() + 1));
}

/// How many times [`reload_image`] has asked, on the calling thread, whether
/// a source was already queued for a document: the cost of its
/// de-duplication as a count (issue #1473). One set lookup per live document
/// that holds the source (#1493), per call, where it was one per queue entry
/// scanned.
#[doc(hidden)]
pub fn reload_queue_steps() -> u64 {
    RELOAD_QUEUE_STEPS.with(|steps| steps.get())
}

/// How many sources [`reload_image`] has queued for this document and its
/// drain has not taken yet.
#[doc(hidden)]
pub fn pending_reload_count(doc_key: u64) -> usize {
    PENDING_RELOADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&doc_key)
        .map_or(0, |queue| queue.order.len())
}

/// Take the sources [`reload_image`] queued for this document.
///
/// In the order they were first named. The document's entry goes whole, so a
/// source named again after this is queued again.
pub(crate) fn take_pending_reloads(doc_key: u64) -> Vec<Arc<str>> {
    PENDING_RELOADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&doc_key)
        .map(|queue| queue.order)
        .unwrap_or_default()
}

/// Forget that `doc_key`'s cache holds `released`: a sweep dropped their
/// entries (`ImageCache::sweep`), so a reload of one has nothing to do in that
/// document, and the set does not grow with every source it ever showed.
pub(super) fn forget_held(doc_key: u64, released: &[String]) {
    if doc_key == 0 {
        return;
    }
    let mut live = LIVE_DOCUMENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(doc) = live.get_mut(&doc_key) {
        for src in released {
            doc.held.remove(src.as_str());
        }
    }
}

/// Note a document as live, on this thread, so [`reload_image`] reaches it. Undone by
/// [`purge_pending`] when the document drops.
pub(crate) fn register_document(doc_key: u64) {
    // The first document also makes this backend answer the cross-target
    // `rinch_core::image::reload_image` and `release_unused_images`.
    static REGISTER_RELOADER: std::sync::Once = std::sync::Once::new();
    REGISTER_RELOADER.call_once(|| {
        rinch_core::image::add_image_reloader(reload_image);
        rinch_core::image::add_image_releaser(release_unused_images);
    });
    LIVE_DOCUMENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(doc_key)
        .or_default()
        .home = rinch_core::HostThread::current();
}

#[cfg(test)]
mod reload_queue_tests {
    //! The reload queue's own contract (issue #1473), on document keys no
    //! `RinchDocument` has: other tests' documents are live in this binary.
    //! A reload reaches every live document, so these run one at a time and
    //! each reads back only the sources it named (`q<n>:`).
    use super::*;

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// A key registered as live for the test, and purged when it ends.
    struct Live(u64, &'static str);
    impl Live {
        fn new(n: u64, mine: &'static str) -> Self {
            let key = u64::MAX - 0x1473_0000 - n;
            register_document(key);
            Live(key, mine)
        }
        /// Say this key's (absent) cache holds `srcs`, as an `ImageCache`
        /// bound to it would record them: a reload reaches only a document
        /// that holds the source (#1493).
        fn holding(self, srcs: &[&str]) -> Self {
            let mut live = LIVE_DOCUMENTS.lock().unwrap_or_else(|e| e.into_inner());
            let held = &mut live.get_mut(&self.0).expect("registered").held;
            for src in srcs {
                held.insert(Arc::from(*src));
            }
            drop(live);
            self
        }
        fn taken(&self) -> Vec<String> {
            take_pending_reloads(self.0)
                .iter()
                .filter(|s| s.starts_with(self.1))
                .map(|s| s.to_string())
                .collect()
        }
        fn queued(&self) -> usize {
            let reloads = PENDING_RELOADS.lock().unwrap_or_else(|e| e.into_inner());
            reloads.get(&self.0).map_or(0, |queue| {
                assert_eq!(queue.order.len(), queue.queued.len(), "in step");
                queue.order.iter().filter(|s| s.starts_with(self.1)).count()
            })
        }
    }
    impl Drop for Live {
        fn drop(&mut self) {
            purge_pending(self.0);
        }
    }

    #[test]
    fn sources_are_taken_in_the_order_first_named_each_once() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let doc = Live::new(1, "q1:").holding(&["q1:a", "q1:b", "q1:c"]);
        for src in ["q1:c", "q1:a", "q1:c", "q1:b", "q1:a", "q1:c"] {
            reload_image(src);
        }
        assert_eq!(doc.queued(), 3);
        assert_eq!(doc.taken(), ["q1:c", "q1:a", "q1:b"]);
        assert!(!has_pending(doc.0), "the take empties it");
        assert_eq!(doc.taken(), Vec::<String>::new());
    }

    /// The set leaves with the queue: a source taken by one drain and named
    /// again is queued again, not mistaken for still queued.
    #[test]
    fn a_source_named_again_after_a_drain_is_queued_again() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let doc = Live::new(2, "q2:").holding(&["q2:a", "q2:b"]);
        reload_image("q2:a");
        reload_image("q2:b");
        assert_eq!(doc.taken(), ["q2:a", "q2:b"]);
        reload_image("q2:b");
        assert!(has_pending(doc.0));
        assert_eq!(doc.taken(), ["q2:b"]);
    }

    #[test]
    fn each_document_holds_and_gives_up_its_own() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let a = Live::new(3, "q3:").holding(&["q3:x", "q3:y"]);
        let b = Live::new(4, "q3:").holding(&["q3:x", "q3:y"]);
        reload_image("q3:x");
        assert_eq!(b.queued(), 1, "control: it was queued for both");
        let gone = b.0;
        drop(b);
        assert_eq!(pending_reload_count(gone), 0, "purged with the document");
        assert!(!has_pending(gone));
        reload_image("q3:y");
        assert_eq!(pending_reload_count(gone), 0, "and never queued for again");
        assert_eq!(a.taken(), ["q3:x", "q3:y"]);
    }
}

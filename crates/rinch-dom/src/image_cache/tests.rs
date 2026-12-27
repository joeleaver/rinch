use super::*;
/// Push an entry directly onto the process-global pending queue,
/// bypassing the background-thread decode pipeline.
fn push_pending(doc_key: u64, src: &str) {
    PENDING_IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(PendingImage {
            doc_key,
            src: src.to_string(),
            result: Ok(Arc::new(DecodedImage::new(vec![0; 4], 1, 1))),
        });
}

/// Count queued entries for a doc_key. Scoped per-key (not a global count)
/// so parallel tests sharing the static queue don't interfere.
fn pending_count_for(doc_key: u64) -> usize {
    PENDING_IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|item| item.doc_key == doc_key)
        .count()
}

#[test]
fn drain_pending_takes_only_own_documents_entries() {
    let doc1 = rinch_core::dom::next_doc_key();
    let doc2 = rinch_core::dom::next_doc_key();
    let mut cache1 = ImageCache::new();
    let mut cache2 = ImageCache::new();

    // A decode lands for doc2, then doc1 lays out first (the #137 race).
    push_pending(doc2, "doc2.png");
    assert!(
        cache1.drain_pending(doc1).is_empty(),
        "doc1 must not absorb doc2's decode"
    );
    assert!(cache1.get("doc2.png").is_none());
    assert_eq!(
        pending_count_for(doc2),
        1,
        "doc2's entry must survive doc1's drain"
    );

    // doc2's own drain picks it up.
    assert_eq!(cache2.drain_pending(doc2), vec!["doc2.png".to_string()]);
    assert!(cache2.get("doc2.png").is_some());
    assert_eq!(pending_count_for(doc2), 0);
}

#[test]
fn has_pending_is_scoped_to_the_document_and_cleared_by_the_drain() {
    let doc1 = rinch_core::dom::next_doc_key();
    let doc2 = rinch_core::dom::next_doc_key();

    assert!(!has_pending(doc1), "nothing queued yet");

    // A decode lands for doc2. It is doc2's reason to resolve, and must not
    // become doc1's — a doc1 frame loop that believed this would resolve
    // every frame for ever, since doc1's drain can never clear it.
    push_pending(doc2, "doc2.png");
    assert!(has_pending(doc2));
    assert!(!has_pending(doc1));

    // The drain is what clears it — this is the loop-termination argument
    // for every gate that consults `has_pending`.
    let mut cache2 = ImageCache::new();
    cache2.drain_pending(doc2);
    assert!(!has_pending(doc2));
}

#[test]
fn has_pending_covers_a_failed_decode_and_is_cleared_by_it() {
    // A failed load is queued like any other result, so it must also report
    // as pending: the drain is the only thing that removes it, and a gate
    // that ignored failures would leave the entry queued for ever.
    let doc = rinch_core::dom::next_doc_key();
    PENDING_IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(PendingImage {
            doc_key: doc,
            src: "broken.png".to_string(),
            result: Err("nope".to_string()),
        });
    assert!(has_pending(doc));

    let mut cache = ImageCache::new();
    assert!(
        cache.drain_pending(doc).is_empty(),
        "a failure is not newly decoded"
    );
    assert!(!has_pending(doc), "but it is drained");
}

#[test]
fn purge_pending_clears_has_pending() {
    let doc = rinch_core::dom::next_doc_key();
    push_pending(doc, "gone.png");
    assert!(has_pending(doc));
    purge_pending(doc);
    assert!(
        !has_pending(doc),
        "a torn-down document must stop asking its host to resolve"
    );
}

#[test]
fn purge_pending_removes_only_own_entries() {
    let doc1 = rinch_core::dom::next_doc_key();
    let doc2 = rinch_core::dom::next_doc_key();

    push_pending(doc1, "doc1.png");
    push_pending(doc2, "doc2.png");
    purge_pending(doc1);
    assert_eq!(pending_count_for(doc1), 0, "doc1's entry must be purged");
    assert_eq!(
        pending_count_for(doc2),
        1,
        "doc2's entry must survive doc1's purge"
    );

    // Nothing left for doc1 to drain; doc2 still gets its image.
    let mut cache1 = ImageCache::new();
    let mut cache2 = ImageCache::new();
    assert!(cache1.drain_pending(doc1).is_empty());
    assert_eq!(cache2.drain_pending(doc2), vec!["doc2.png".to_string()]);
}

/// A load lets go of its picture and its loader before anyone can reach the
/// answer (#3836): a document that drains it, shows it and lets go of it frees
/// it then, whatever the load's thread is doing. Before, the load's thread
/// kept an `Arc` of the picture (and its loader) until it returned, and a
/// sweep that dropped the picture could find it still alive.
///
/// The probe is a dead slot of the same source, which the finish buries: its
/// loader's `Drop` runs inside `finish_load`, after the store's lock is let
/// go, which is the window the load's thread used to hold the picture in.
#[test]
fn a_finished_load_holds_nothing_once_its_answer_is_queued() {
    /// What the probe saw: the strong counts of the queued picture and of the
    /// load's loader.
    type Seen = Arc<Mutex<Option<(Option<usize>, usize)>>>;
    struct Probe {
        doc_key: u64,
        src: &'static str,
        loader: Weak<dyn ImageLoader>,
        seen: Seen,
    }
    impl ImageLoader for Probe {
        fn load(&self, _src: &str) -> ImageLoadResult {
            ImageLoadResult::Failed("a probe".into())
        }
    }
    impl Drop for Probe {
        fn drop(&mut self) {
            let picture = PENDING_IMAGES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .find(|item| item.doc_key == self.doc_key && item.src == self.src)
                .and_then(|item| item.result.as_ref().ok().map(Arc::strong_count));
            *self.seen.lock().unwrap() = Some((picture, self.loader.strong_count()));
        }
    }

    let src = "finish-load-3836.png";
    let doc_key = rinch_core::dom::next_doc_key();
    register_document(doc_key);
    let loader: Arc<dyn ImageLoader> = Arc::new(|_: &str| ImageLoadResult::Failed("x".into()));
    let seen: Seen = Arc::default();
    let probe: Arc<dyn ImageLoader> = Arc::new(Probe {
        doc_key,
        src,
        loader: Arc::downgrade(&loader),
        seen: seen.clone(),
    });
    // Set up and finished under one lock: a document that another test drops
    // in between would bury the probe before the load is finished.
    let mut shared = shared_images();
    let flight = shared.next_flight;
    shared.next_flight += 1;
    shared.by_src.insert(
        src.to_string(),
        vec![
            Slot {
                loader: probe,
                state: SlotState::Ready(Weak::new()),
                levels: Vec::new(),
            },
            Slot {
                loader: loader.clone(),
                state: SlotState::Loading {
                    flight,
                    waiters: vec![doc_key],
                },
                levels: Vec::new(),
            },
        ],
    );

    // The load's own loader, as its thread holds it.
    let picture = DecodedImage::new(vec![0; 4], 1, 1);
    assert!(!finish_load_in(shared, flight, src, loader.clone(), Ok(picture)).is_empty());

    assert_eq!(
        *seen.lock().unwrap(),
        Some((Some(1), 2)),
        "while the load had not returned, the queued answer was the picture's \
         only holder, and the loader's were this test and the slot"
    );
    purge_pending(doc_key);
}

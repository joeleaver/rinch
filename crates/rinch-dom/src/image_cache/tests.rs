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

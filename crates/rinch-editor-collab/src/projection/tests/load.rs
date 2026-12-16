//! `load`'s guards, the format marker, the broadcast outbox, and offset conversion.

use super::*;

/// Encode a whole foreign document as an update, for the `load` guard cases.
fn foreign_update(build: impl FnOnce(&Doc)) -> Vec<u8> {
    let (doc, _outbox, _overlay, _epoch) = CollabDoc::blank(None);
    build(&doc);
    doc.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

#[test]
fn load_fails_loud_on_bytes_that_are_not_a_projection() {
    // A decodable yrs update that is not one of our projections must not be silently
    // adopted as an empty document — a guest joining on it would then collaborate on
    // content no peer shares, which is the silent-divergence class A22 exists to kill.
    //
    // The guard cannot key off the root's *type*: a root arriving from a peer reads as
    // `UndefinedRef` whatever it is, and asking for it as an array reinterprets
    // whatever is there. Each case below is a different way that reinterpretation can
    // succeed, which is why the guard validates the blocks instead.

    // (a) a differently-named root: `content` is absent, so it reinterprets as empty.
    let elsewhere = foreign_update(|d| {
        let m = d.get_or_insert_map("something_else");
        m.insert(&mut d.transact_mut(), "k", Any::Bool(true));
    });
    assert!(matches!(
        CollabDoc::load(&elsewhere).unwrap_err(),
        CollabError::Schema(_)
    ));

    // (b) a MAP root that happens to be named `content`: reinterprets as a
    // zero-length array, so a type-blind `get_array(..).is_some()` check would let it
    // through and `to_doc` would invent a paragraph.
    let map_root = foreign_update(|d| {
        let m = d.get_or_insert_map(CONTENT);
        m.insert(&mut d.transact_mut(), "k", Any::Bool(true));
    });
    assert!(matches!(
        CollabDoc::load(&map_root).unwrap_err(),
        CollabError::Schema(_)
    ));

    // (c) a TEXT root named `content`: reinterprets as a *non-empty* array of single
    // characters, so an emptiness check alone would let it through too.
    let text_root = foreign_update(|d| {
        let t = d.get_or_insert_text(CONTENT);
        t.insert(&mut d.transact_mut(), 0, "hello");
    });
    assert!(matches!(
        CollabDoc::load(&text_root).unwrap_err(),
        CollabError::Schema(_)
    ));

    // (d) an array root named `content` holding junk rather than block maps.
    let junk_array = foreign_update(|d| {
        let a = d.get_or_insert_array(CONTENT);
        a.insert(&mut d.transact_mut(), 0, Any::String("junk".into()));
    });
    assert!(matches!(
        CollabDoc::load(&junk_array).unwrap_err(),
        CollabError::Schema(_)
    ));

    // Undecodable bytes are an engine error, not a schema one.
    assert!(matches!(
        CollabDoc::load(&[0xff, 0xff, 0xff, 0xff]).unwrap_err(),
        CollabError::Engine(_)
    ));

    // A real projection loads and rebuilds identically.
    let s = schema();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    let cdoc = CollabDoc::from_doc(&doc).unwrap();
    let loaded = CollabDoc::load(&cdoc.save()).unwrap();
    assert_eq!(loaded.to_doc(&s).unwrap(), doc);
}

/// One projectable paragraph, for building foreign documents that *look* like a
/// projection.
fn plausible_block() -> NodeData {
    NodeData::Block(BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "paragraph".into(),
        attrs: Attrs::new(),
        text: "hi".into(),
        marks: vec![],
    })
}

#[test]
fn load_requires_the_projection_format_marker() {
    // The marker is the discriminator for "are these our bytes at all", which is what
    // lets `load` admit a legitimately empty document (see the test below) without
    // also admitting a foreign CRDT that merely reinterprets as an empty `content`
    // array. Neither case below is caught by the content check: both carry a content
    // array whose entries read back as perfectly valid projected nodes.

    // A foreign document that would sail through a content-only guard: the right root
    // name, holding a real projected block — but no format marker.
    let markerless = foreign_update(|d| {
        let a = d.get_or_insert_array(CONTENT);
        let mut txn = d.transact_mut();
        insert_node(&mut txn, &a, 0, &plausible_block()).unwrap();
    });
    let err = CollabDoc::load(&markerless).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");

    // A *wrong* marker — e.g. a peer still speaking an older wire shape — must fail
    // just as loudly as a missing one, rather than being half-understood.
    let wrong_version = foreign_update(|d| {
        let a = d.get_or_insert_array(CONTENT);
        let m = d.get_or_insert_map(META);
        let mut txn = d.transact_mut();
        m.insert(
            &mut txn,
            FORMAT,
            Any::String("rinch-editor-collab/yrs-0".into()),
        );
        insert_node(&mut txn, &a, 0, &plausible_block()).unwrap();
    });
    let err = CollabDoc::load(&wrong_version).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");

    // A marker of the wrong *kind* (not a string) is not a marker either.
    let wrong_kind = foreign_update(|d| {
        let a = d.get_or_insert_array(CONTENT);
        let m = d.get_or_insert_map(META);
        let mut txn = d.transact_mut();
        m.insert(&mut txn, FORMAT, Any::Bool(true));
        insert_node(&mut txn, &a, 0, &plausible_block()).unwrap();
    });
    let err = CollabDoc::load(&wrong_kind).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");

    // The `meta` root is subject to the same reinterpretation hazard as `content` — a
    // foreign root of ANY type arrives untagged and is reinterpreted as the map we ask
    // for. Reading a missing key out of a reinterpreted sequence must fail loud, not
    // panic. Both sequence kinds, since they reinterpret differently.
    for (label, build) in [
        (
            "text root named meta",
            Box::new(|d: &Doc| {
                let t = d.get_or_insert_text(META);
                t.insert(&mut d.transact_mut(), 0, "format");
            }) as Box<dyn FnOnce(&Doc)>,
        ),
        (
            "array root named meta",
            Box::new(|d: &Doc| {
                let a = d.get_or_insert_array(META);
                a.insert(&mut d.transact_mut(), 0, Any::String(FORMAT_TAG.into()));
            }),
        ),
    ] {
        let bytes = foreign_update(build);
        let err = CollabDoc::load(&bytes).unwrap_err();
        assert!(
            matches!(err, CollabError::Schema(_)),
            "{label}: got {err:?}"
        );
    }

    // And the marker alone is not enough: the content entries are still validated.
    let marked_junk = foreign_update(|d| {
        let a = d.get_or_insert_array(CONTENT);
        let m = d.get_or_insert_map(META);
        let mut txn = d.transact_mut();
        m.insert(&mut txn, FORMAT, Any::String(FORMAT_TAG.into()));
        a.insert(&mut txn, 0, Any::String("junk".into()));
    });
    let err = CollabDoc::load(&marked_junk).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
}

#[test]
fn load_accepts_a_projection_that_has_no_blocks_left() {
    // Zero blocks is a legitimate converged state (#192: two peers deleting different
    // blocks concurrently), and refusing it locked a late joiner out of such a
    // session. The marker — not emptiness — is what tells our bytes from a stranger's,
    // so the empty document loads and projects to the starter paragraph the editor
    // schema requires.
    let s = schema();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    let cdoc = CollabDoc::from_doc(&doc).unwrap();

    // Empty the content array the way a converged double-delete does.
    {
        let mut txn = cdoc.doc.transact_mut();
        cdoc.content.remove(&mut txn, 0);
    }
    assert_eq!(cdoc.content.len(&cdoc.doc.transact()), 0);

    let starter = s
        .branch(
            "doc",
            Fragment::from_node(s.branch("paragraph", Fragment::empty()).unwrap()),
        )
        .unwrap();
    assert_eq!(
        cdoc.to_doc(&s).unwrap(),
        starter,
        "an empty projection reads back as the starter paragraph"
    );

    let loaded = CollabDoc::load(&cdoc.save()).expect("a zero-block snapshot is joinable");
    assert_eq!(
        loaded.to_doc(&s).unwrap(),
        starter,
        "and a late joiner adopts that same starter paragraph"
    );
}

#[test]
fn two_independently_created_projections_merge_and_keep_one_readable_marker() {
    // Every other path creates the second peer by *joining* the first
    // (`load`/`from_bytes`), so both share one lineage and one marker write. Two peers
    // that each ran `from_doc` instead both wrote `meta.format` under their own client
    // id, and merging them is a map-key conflict. yrs resolves it to one writer; both
    // wrote the same value, so the marker must still read back — and the merged
    // document must still be joinable from its own snapshot.
    let s = schema();
    let doc_of = |t: &str| {
        let p = s
            .branch("paragraph", Fragment::from_node(s.text(t).unwrap()))
            .unwrap();
        s.branch("doc", Fragment::from_node(p)).unwrap()
    };
    let mut a = CollabDoc::from_doc(&doc_of("alpha")).unwrap();
    let b = CollabDoc::from_doc(&doc_of("beta")).unwrap();
    a.merge_from(&b).unwrap();

    let merged = a.to_doc(&s).unwrap();
    assert_eq!(merged.child_count(), 2, "both peers' blocks survived");
    let meta = a.doc.get_or_insert_map(META);
    assert!(
        matches!(
            meta.get(&a.doc.transact(), FORMAT),
            Some(Out::Any(Any::String(tag))) if &*tag == FORMAT_TAG
        ),
        "the marker survives the conflicting write"
    );
    assert_eq!(
        CollabDoc::load(&a.save()).unwrap().to_doc(&s).unwrap(),
        merged,
        "and the merged document is joinable from its own snapshot"
    );
}

#[test]
fn the_outbox_collects_local_writes_and_skips_applied_bytes() {
    // The broadcast contract: a locally-projected transaction is a broadcast, an
    // applied peer update is not (re-broadcasting it would echo).
    let s = schema();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();

    let mut a = CollabDoc::from_doc(&doc).unwrap();
    assert_eq!(
        lock_outbox(&a.outbox).len(),
        1,
        "the initial projection is a local write and is broadcast"
    );

    let mut b = CollabDoc::load(&a.save()).unwrap();
    assert!(
        lock_outbox(&b.outbox).is_empty(),
        "joining from a snapshot must not queue the host's document for re-broadcast"
    );

    // A local edit on A fills A's outbox; applying it on B leaves B's empty.
    let edited = {
        let p = s
            .branch("paragraph", Fragment::from_node(s.text("hi!").unwrap()))
            .unwrap();
        s.branch("doc", Fragment::from_node(p)).unwrap()
    };
    a.project_change(&doc, &edited).unwrap();
    let delta = a.take_outbox().unwrap();
    assert!(!delta.is_empty(), "a local edit produces a delta");
    assert!(
        a.take_outbox().unwrap().is_empty(),
        "a drained outbox is empty, so a second save sends nothing"
    );

    b.apply_update(&delta).unwrap();
    assert!(
        lock_outbox(&b.outbox).is_empty(),
        "an applied peer delta must not be queued for re-broadcast"
    );
}

#[test]
fn several_parked_updates_merge_into_one_delta_that_converges_a_peer() {
    // The multi-update branch of `take_outbox`. More than one local transaction can
    // pile up before a single save (the initial projection plus a first edit is the
    // everyday case), and those updates must be *merged* into one valid update —
    // concatenating them would produce bytes that are not an update at all — which a
    // peer then applies in one go.
    let s = schema();
    let doc = |texts: &[&str]| {
        let blocks: Vec<Node> = texts
            .iter()
            .map(|t| {
                let content = if t.is_empty() {
                    Fragment::empty()
                } else {
                    Fragment::from_node(s.text(t).unwrap())
                };
                s.branch("paragraph", content).unwrap()
            })
            .collect();
        s.branch("doc", Fragment::from_children(blocks)).unwrap()
    };

    let d0 = doc(&["one", "two"]);
    let mut a = CollabDoc::from_doc(&d0).unwrap();
    let mut b = CollabDoc::load(&a.save()).unwrap();
    // Drop the initial projection: the peer already has it from the snapshot, so what
    // follows is a merge of edits only.
    let _ = a.take_outbox().unwrap();

    // Three separate transactions, touching different blocks and adding a mark, so the
    // merge has to carry insertions in two text objects plus formatting.
    let d1 = doc(&["oneA", "two"]);
    let d2 = doc(&["oneA", "twoB"]);
    let d3 = doc(&["oneA", "twoB!"]);
    a.project_change(&d0, &d1).unwrap();
    a.project_change(&d1, &d2).unwrap();
    a.project_change(&d2, &d3).unwrap();
    assert_eq!(
        lock_outbox(&a.outbox).len(),
        3,
        "each local transaction parks its own update, so the merge branch is what runs"
    );

    let merged = a.take_outbox().unwrap();
    b.apply_update(&merged).unwrap();
    assert_eq!(
        b.to_doc(&s).unwrap(),
        a.to_doc(&s).unwrap(),
        "one apply of the merged delta converges the peer"
    );
    assert_eq!(
        b.to_doc(&s).unwrap(),
        d3,
        "and lands exactly on the document the three edits produced"
    );
    assert!(
        a.take_outbox().unwrap().is_empty(),
        "the merge drained the outbox"
    );
}

#[test]
fn a_broadcast_delta_does_not_regrow_with_deletion_history() {
    // The regression the outbox exists to prevent. `encode_diff_v1` writes the whole
    // delete set whatever state vector it is given, so a diff-based delta re-carries
    // every past deletion on every keystroke and a "nothing new" diff is never empty.
    // A transaction's own update carries only its own change.
    let s = schema();
    let text = |t: &str| {
        let p = s
            .branch("paragraph", Fragment::from_node(s.text(t).unwrap()))
            .unwrap();
        s.branch("doc", Fragment::from_node(p)).unwrap()
    };

    let long: String = std::iter::repeat_n("abcdefghij", 20).collect();
    let start = text(&long);
    let mut cdoc = CollabDoc::from_doc(&start).unwrap();
    let _ = cdoc.take_outbox().unwrap(); // drop the initial projection

    // Delete a lot, in many separate transactions, to build up deletion history.
    let mut current = start;
    for _ in 0..20 {
        let shorter: String = current
            .child(0)
            .child(0)
            .text()
            .unwrap()
            .chars()
            .skip(5)
            .collect();
        let next = text(&shorter);
        cdoc.project_change(&current, &next).unwrap();
        let _ = cdoc.take_outbox().unwrap();
        current = next;
    }

    // With history accumulated: nothing new must mean literally nothing.
    assert!(
        cdoc.take_outbox().unwrap().is_empty(),
        "a save with no local edit since the last one must be empty even after deletions"
    );
    // And a one-character insert must cost about one character, not the history.
    let with_char: String = format!("{}Z", current.child(0).child(0).text().unwrap_or_default());
    let next = text(&with_char);
    cdoc.project_change(&current, &next).unwrap();
    let one_char = cdoc.take_outbox().unwrap();
    let history_diff = cdoc.diff_since(&cdoc.state_vector());
    assert!(
        one_char.len() < 40,
        "a 1-char edit's delta should be small, got {} bytes",
        one_char.len()
    );
    assert!(
        !history_diff.is_empty(),
        "precondition: the state-vector diff is NOT empty even with nothing new — \
         which is exactly why it cannot be the broadcast mechanism"
    );
}

#[test]
fn char_offsets_convert_to_utf16_across_astral_pairs() {
    // Two astral characters, deliberately: yrs snaps an index that lands mid
    // surrogate pair to the nearest boundary and silently corrects the off-by-one,
    // so a single-astral case cannot tell a correct conversion from a broken one.
    let s = "a🐱b🐱c"; // chars 0..5, UTF-16 units 0..7
    assert_eq!(u16_offset(s, 0), 0);
    assert_eq!(u16_offset(s, 1), 1); // after 'a'
    assert_eq!(u16_offset(s, 2), 3); // after the first 🐱 (2 units)
    assert_eq!(u16_offset(s, 3), 4); // after 'b'
    assert_eq!(u16_offset(s, 4), 6); // after the second 🐱
    assert_eq!(u16_offset(s, 5), 7); // end
    // Past the end clamps rather than running off (remove_range would panic).
    assert_eq!(u16_offset(s, 99), 7);
    assert_eq!(u16_span(s, 1, 4), (1, 5)); // "🐱b🐱" is 5 UTF-16 units
}

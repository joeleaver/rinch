//! The all-or-nothing pre-pass, CRDT side (issue #194). yrs transactions commit on
//! drop with no rollback, so a write-phase failure would leave the CRDT — and the
//! next broadcast delta — holding a partial edit. Each test therefore asserts three
//! things: the error is loud, the CRDT bytes are untouched, and the outbox holds no
//! delta for a peer to receive. The model-side twin of these pins lives in
//! `tests/it/collab.rs` (`unsupported_change_does_not_partially_mutate`).

use std::rc::Rc;

use yrs::{Any, Array, Map, Out, Text, Transact};

use rinch_editor_core::{Fragment, Node, Schema};

use crate::error::CollabError;
use crate::projection::CollabDoc;

fn schema() -> Rc<Schema> {
    Rc::new(Schema::starter_kit())
}

fn para(s: &Schema, text: &str) -> Node {
    let content = if text.is_empty() {
        Fragment::empty()
    } else {
        Fragment::from_node(s.text(text).unwrap())
    };
    s.branch("paragraph", content).unwrap()
}

fn doc_of(s: &Schema, blocks: Vec<Node>) -> Node {
    s.branch("doc", Fragment::from_children(blocks)).unwrap()
}

/// Drain the outbox, then capture the full CRDT state — the "nothing may change
/// past this point" baseline the assertions below compare against.
fn baseline(cdoc: &mut CollabDoc) -> Vec<u8> {
    let _ = cdoc.take_outbox().unwrap();
    cdoc.save()
}

/// The three-part all-or-nothing assertion: the CRDT state is byte-for-byte what it
/// was before the failed projection, and no broadcast delta escaped.
fn assert_untouched(cdoc: &mut CollabDoc, baseline: &[u8], what: &str) {
    assert_eq!(
        cdoc.save(),
        baseline,
        "{what}: the CRDT must be byte-for-byte untouched"
    );
    assert!(
        cdoc.take_outbox().unwrap().is_empty(),
        "{what}: no broadcast delta may carry a partial edit"
    );
}

#[test]
fn an_embed_found_in_the_crdt_mid_change_does_not_partially_mutate() {
    // Repro (a) of issue #194: the model-side pre-pass cannot see an embed parked
    // in the *CRDT's* copy of a block's text — only `reconcile_text`'s read-back
    // hits it. Before the CRDT-side pre-pass, that read-back happened during the
    // write phase, after block 0's new text "ALPHA" had already been written; the
    // transaction committed on drop and the partial edit shipped in the next delta.
    let s = schema();
    let before = doc_of(&s, vec![para(&s, "alpha"), para(&s, "beta")]);
    let mut cdoc = CollabDoc::from_doc(&before).unwrap();

    // Park an embed inside block 1's text, the way a foreign/corrupt writer could.
    {
        let mut txn = cdoc.doc.transact_mut();
        let Some(Out::YMap(node)) = cdoc.content.get(&txn, 1) else {
            panic!("block 1 must be a node map");
        };
        let Some(Out::YText(text)) = node.get(&txn, "text") else {
            panic!("block 1 must carry a text");
        };
        text.insert_embed(&mut txn, 2, Any::Bool(true));
    }
    let base = baseline(&mut cdoc);

    // Both blocks change, so the write phase would reconcile block 0 ("ALPHA")
    // before discovering the embed in block 1.
    let after = doc_of(&s, vec![para(&s, "ALPHA"), para(&s, "BETA")]);
    let err = cdoc.project_change(&before, &after).unwrap_err();
    assert!(
        matches!(err, CollabError::Unsupported(_)),
        "the embed must fail loud as Unsupported, got {err:?}"
    );
    assert_untouched(&mut cdoc, &base, "embed in CRDT text");
}

#[test]
fn an_embed_behind_an_unchanged_prefix_does_not_partially_mutate() {
    // The same as above with an unchanged leading block, so the changed blocks sit
    // at raw 1 and 2: gate 3 must read them at `prefix + k`, not at `k`.
    let s = schema();
    let before = doc_of(
        &s,
        vec![para(&s, "keep"), para(&s, "alpha"), para(&s, "beta")],
    );
    let mut cdoc = CollabDoc::from_doc(&before).unwrap();
    {
        let mut txn = cdoc.doc.transact_mut();
        let Some(Out::YMap(node)) = cdoc.content.get(&txn, 2) else {
            panic!("block 2 must be a node map");
        };
        let Some(Out::YText(text)) = node.get(&txn, "text") else {
            panic!("block 2 must carry a text");
        };
        text.insert_embed(&mut txn, 2, Any::Bool(true));
    }
    let base = baseline(&mut cdoc);
    let keep = before.child(0).clone();
    let after = doc_of(&s, vec![keep, para(&s, "ALPHA"), para(&s, "BETA")]);
    let err = cdoc.project_change(&before, &after).unwrap_err();
    assert!(matches!(err, CollabError::Unsupported(_)), "{err:?}");
    assert_untouched(&mut cdoc, &base, "embed behind a prefix");
}

#[test]
fn a_model_block_the_crdt_lacks_fails_before_any_write() {
    // Repro (b) of issue #194: the model believes in a block the CRDT does not
    // hold. Before the count gate this surfaced as `Schema("content index 2 out of
    // range")` from the write phase's own bounds check — with block 0 already
    // reconciled and committed.
    let s = schema();
    let crdt_doc = doc_of(&s, vec![para(&s, "alpha"), para(&s, "beta")]);
    let mut cdoc = CollabDoc::from_doc(&crdt_doc).unwrap();
    let base = baseline(&mut cdoc);

    let before = doc_of(
        &s,
        vec![para(&s, "alpha"), para(&s, "beta"), para(&s, "gamma")],
    );
    let after = doc_of(&s, vec![para(&s, "ALPHA"), para(&s, "beta")]);
    let err = cdoc.project_change(&before, &after).unwrap_err();
    assert!(
        matches!(err, CollabError::Schema(_)),
        "a model/CRDT count mismatch must fail loud as Schema, got {err:?}"
    );
    assert_untouched(&mut cdoc, &base, "model ahead of CRDT");
}

#[test]
fn a_stray_crdt_block_the_model_lacks_fails_loud_not_silently() {
    // Issue #192 review finding 5, the mirror image of the case above: the CRDT
    // holds a block the model does not know about. This used to return `Ok`,
    // reconcile the blocks the model *did* know, and leave the stray block behind —
    // silent divergence (`model ≠ project(model)`) with no error at all, the exact
    // class the fail-loud design exists to kill.
    let s = schema();
    let crdt_doc = doc_of(&s, vec![para(&s, "solo"), para(&s, "stray")]);
    let mut cdoc = CollabDoc::from_doc(&crdt_doc).unwrap();
    let base = baseline(&mut cdoc);

    let before = doc_of(&s, vec![para(&s, "solo")]);
    let after = doc_of(&s, vec![para(&s, "SOLO")]);
    let err = cdoc.project_change(&before, &after).unwrap_err();
    assert!(
        matches!(err, CollabError::Schema(_)),
        "a stray CRDT block must fail loud as Schema, got {err:?}"
    );
    assert_untouched(&mut cdoc, &base, "CRDT ahead of model");
}

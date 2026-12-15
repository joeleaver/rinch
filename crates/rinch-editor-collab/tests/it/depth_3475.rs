//! The read's depth limit (#3475): a peer can nest container maps in the
//! shared document as deep as it likes, and the read back recursed once a
//! level, so 5,000 nested quotes in one update overflowed the stack. The read
//! now refuses a container more than `serialize::MAX_DEPTH` deep: a session
//! that integrates such an update is poisoned (the update is applied, and yrs
//! cannot take it back) until a later one makes the document readable again,
//! and a session cannot join from such a snapshot.
//!
//! Each case runs on a 1 MiB stack, a browser's wasm stack and a Windows main
//! thread, where every one of them overflowed before.

use std::rc::Rc;

use rinch_editor_collab::{CollabError, CollabSession};
use rinch_editor_core::serialize::MAX_DEPTH;
use rinch_editor_core::{EditorState, Fragment, Node, Schema, default_plugins};
use yrs::updates::decoder::Decode;
use yrs::{
    Any, Array, ArrayPrelim, ArrayRef, Doc, Map, MapPrelim, ReadTxn, StateVector, TextPrelim,
    Transact, Update,
};

const STACK: usize = 1 << 20;

/// More levels than the read keeps.
const DEEP: usize = 5000;

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

fn para(schema: &Schema, text: &str) -> Node {
    schema
        .branch("paragraph", Fragment::from_node(schema.text(text).unwrap()))
        .unwrap()
}

fn doc_of(schema: &Schema, blocks: Vec<Node>) -> Node {
    schema
        .branch("doc", Fragment::from_children(blocks))
        .unwrap()
}

/// A host session on one paragraph, its initial projection drained, and the
/// state it is on.
fn host() -> (Rc<Schema>, EditorState, CollabSession) {
    let schema = Rc::new(Schema::starter_kit());
    let doc = doc_of(&schema, vec![para(&schema, "a")]);
    let state = EditorState::create(schema.clone(), doc, default_plugins());
    let mut session = CollabSession::new(&state).unwrap();
    let _ = session.save_incremental().unwrap();
    (schema, state, session)
}

/// A peer's raw yrs replica of `snapshot`, writing the CRDT directly, as a
/// hostile or buggy peer can.
struct Peer {
    doc: Doc,
    sent: StateVector,
}

impl Peer {
    fn join(snapshot: &[u8]) -> Peer {
        let doc = Doc::new();
        doc.transact_mut()
            .apply_update(Update::decode_v1(snapshot).unwrap())
            .unwrap();
        let sent = doc.transact().state_vector();
        Peer { doc, sent }
    }

    /// What this peer wrote since the last call.
    fn delta(&mut self) -> Vec<u8> {
        let txn = self.doc.transact();
        let out = txn.encode_state_as_update_v1(&self.sent);
        self.sent = txn.state_vector();
        out
    }

    /// Append `levels` quotes inside `list`, one transaction a level so that
    /// no write recurses, and answer the innermost quote's content.
    fn quotes(&self, mut list: ArrayRef, levels: usize) -> ArrayRef {
        for _ in 0..levels {
            let mut txn = self.doc.transact_mut();
            let at = list.len(&txn);
            let node = list.insert(&mut txn, at, MapPrelim::default());
            node.insert(&mut txn, "type", Any::String("blockquote".into()));
            node.insert(&mut txn, "attrs", MapPrelim::default());
            list = node.insert(&mut txn, "content", ArrayPrelim::default());
        }
        list
    }

    fn paragraph(&self, list: &ArrayRef, text: &str) {
        let mut txn = self.doc.transact_mut();
        let at = list.len(&txn);
        let node = list.insert(&mut txn, at, MapPrelim::default());
        node.insert(&mut txn, "type", Any::String("paragraph".into()));
        node.insert(&mut txn, "attrs", MapPrelim::default());
        node.insert(&mut txn, "text", TextPrelim::new(text));
    }

    /// A new top-level block: `levels` quotes around a paragraph.
    fn deep_block(&self, levels: usize) {
        let inner = self.quotes(self.doc.get_or_insert_array("content"), levels);
        self.paragraph(&inner, "deep");
    }
}

/// How many containers `node`'s first descendants go through down to a
/// textblock, `node` included.
fn depth(node: &Node) -> usize {
    let mut d = 0;
    let mut at = node.clone();
    while !at.is_textblock() && at.child_count() > 0 {
        at = at.child(0).clone();
        d += 1;
    }
    d
}

fn assert_too_deep(r: Result<impl Sized, CollabError>, what: &str) {
    match r {
        Err(e) => assert!(
            e.to_string()
                .contains(&format!("nested more than {MAX_DEPTH} containers deep")),
            "{what}: {e}"
        ),
        Ok(_) => panic!("{what}: read a document nested past the limit"),
    }
}

#[test]
fn an_update_far_past_the_limit_poisons_and_cannot_be_joined() {
    on_small_stack(|| {
        let (_, state, mut host) = host();
        let mut peer = Peer::join(&host.snapshot());
        peer.deep_block(DEEP);
        let r = host.integrate_incremental(&state, &peer.delta());
        assert!(matches!(r, Err(CollabError::SessionPoisoned(_))), "{r:?}");
        assert_too_deep(r, "integrate");
        assert!(host.is_poisoned());
        assert_too_deep(CollabSession::from_bytes(&host.snapshot()), "join");
    });
}

/// The poison lifts when a peer deletes what was too deep, however deep it
/// was. Deleting a shared type deletes every item nested in it, and yrs used
/// to do that (and its garbage collection) by recursing a level at a time,
/// about 1.3 KB of stack a level in a debug build: deleting these 5,000 levels
/// overflowed yrs itself on this stack, in the peer that deleted and in the
/// host integrating the delete. The yrs fork (#3485) walks them with a work
/// list, so both survive and the host heals.
#[test]
fn a_poison_from_depth_heals_when_a_peer_deletes_the_block() {
    on_small_stack(|| {
        let (schema, state, mut host) = host();
        let mut peer = Peer::join(&host.snapshot());
        peer.deep_block(DEEP);
        let r = host.integrate_incremental(&state, &peer.delta());
        assert_too_deep(r, "integrate");
        assert!(host.is_poisoned());
        let content = peer.doc.get_or_insert_array("content");
        content.remove(&mut peer.doc.transact_mut(), 1);
        let next = host
            .integrate_incremental(&state, &peer.delta())
            .unwrap()
            .unwrap_or(state);
        assert!(!host.is_poisoned());
        assert_eq!(next.doc, doc_of(&schema, vec![para(&schema, "a")]));
        // A replica that joins now reads the healed document.
        let guest = CollabSession::from_bytes(&host.snapshot()).unwrap();
        assert_eq!(
            guest.projected_doc(&schema).unwrap(),
            doc_of(&schema, vec![para(&schema, "a")])
        );
    });
}

#[test]
fn a_document_at_the_limit_reads_and_one_level_more_does_not() {
    on_small_stack(|| {
        let (_, state, mut host) = host();
        let mut peer = Peer::join(&host.snapshot());
        peer.deep_block(MAX_DEPTH);
        let next = host
            .integrate_incremental(&state, &peer.delta())
            .unwrap()
            .unwrap();
        assert_eq!(depth(next.doc.child(1)), MAX_DEPTH);
        let guest = CollabSession::from_bytes(&host.snapshot()).unwrap();
        drop(guest);
        // One more quote inside the innermost: the incremental read of the
        // block it changed counts from the top.
        let inner = {
            let mut list = peer.doc.get_or_insert_array("content");
            let txn = peer.doc.transact();
            for i in 0..MAX_DEPTH {
                let index = if i == 0 { 1 } else { 0 };
                let yrs::Out::YMap(m) = list.get(&txn, index).unwrap() else {
                    panic!("a quote map");
                };
                let yrs::Out::YArray(content) = m.get(&txn, "content").unwrap() else {
                    panic!("a content array");
                };
                list = content;
            }
            list
        };
        let inner = peer.quotes(inner, 1);
        peer.paragraph(&inner, "deeper");
        let r = host.integrate_incremental(&next, &peer.delta());
        assert_too_deep(r, "one more level");
        assert!(host.is_poisoned());
    });
}

/// A table costs three levels (the table, its row, its cell), as in the
/// readers, whichever way the read reaches it.
#[test]
fn a_table_costs_three_levels() {
    fn tables(schema: &Schema, levels: usize) -> Node {
        let mut inner = para(schema, "deep");
        for _ in 0..levels {
            let cell = schema
                .branch("table_cell", Fragment::from_node(inner))
                .unwrap();
            let row = schema
                .branch("table_row", Fragment::from_node(cell))
                .unwrap();
            inner = schema.branch("table", Fragment::from_node(row)).unwrap();
        }
        doc_of(schema, vec![inner])
    }
    on_small_stack(|| {
        let schema = Rc::new(Schema::starter_kit());
        for (levels, ok) in [(MAX_DEPTH / 3, true), (MAX_DEPTH / 3 + 1, false)] {
            let doc = tables(&schema, levels);
            let state = EditorState::create(schema.clone(), doc.clone(), default_plugins());
            let host = CollabSession::new(&state).unwrap();
            let joined = CollabSession::from_bytes(&host.snapshot());
            if ok {
                let joined = joined.unwrap();
                assert_eq!(joined.projected_doc(&schema).unwrap(), doc);
            } else {
                assert_too_deep(joined, "tables");
            }
        }
    });
}

/// A top-level table whose one cell holds the rest of the limit in quotes,
/// a host on it, a peer joined to it, and the content array of the peer's
/// innermost quote.
fn table_at_the_limit() -> (EditorState, CollabSession, Peer, ArrayRef) {
    let schema = Rc::new(Schema::starter_kit());
    let mut inner = para(&schema, "deep");
    for _ in 0..MAX_DEPTH - 3 {
        inner = schema
            .branch("blockquote", Fragment::from_node(inner))
            .unwrap();
    }
    let cell = schema
        .branch("table_cell", Fragment::from_node(inner))
        .unwrap();
    let row = schema
        .branch("table_row", Fragment::from_node(cell))
        .unwrap();
    let table = schema.branch("table", Fragment::from_node(row)).unwrap();
    let doc = doc_of(&schema, vec![table, para(&schema, "after")]);
    let state = EditorState::create(schema.clone(), doc, default_plugins());
    let mut host = CollabSession::new(&state).unwrap();
    let _ = host.save_incremental().unwrap();
    let peer = Peer::join(&host.snapshot());
    // Down the table's first row's one cell, then the quotes.
    let innermost = {
        let content = peer.doc.get_or_insert_array("content");
        let txn = peer.doc.transact();
        let map = |out: Option<yrs::Out>| match out {
            Some(yrs::Out::YMap(m)) => m,
            other => panic!("a map, not {other:?}"),
        };
        let array = |out: Option<yrs::Out>| match out {
            Some(yrs::Out::YArray(a)) => a,
            other => panic!("an array, not {other:?}"),
        };
        let table = map(content.get(&txn, 0));
        let row = map(array(table.get(&txn, "rows")).get(&txn, 0));
        let cells = map(row.get(&txn, "cells"));
        let (_, cell) = cells.iter(&txn).next().expect("the cell");
        let mut list = array(map(Some(cell)).get(&txn, "content"));
        for _ in 0..MAX_DEPTH - 3 {
            list = array(map(list.get(&txn, 0)).get(&txn, "content"));
        }
        list
    };
    (state, host, peer, innermost)
}

/// A quote a peer adds inside the deepest quote of a top-level table's cell,
/// read with the whole table (the first change after the host started, whose
/// cells are not indexed yet), counts the table's three levels.
#[test]
fn a_table_read_whole_by_the_incremental_read_counts_its_levels() {
    on_small_stack(|| {
        let (state, mut host, mut peer, innermost) = table_at_the_limit();
        let inner = peer.quotes(innermost, 1);
        peer.paragraph(&inner, "deeper");
        let r = host.integrate_incremental(&state, &peer.delta());
        assert_too_deep(r, "a quote inside the cell's deepest");
    });
}

/// The incremental read of a top-level table's cell starts below the table's
/// three levels: once the cells are indexed, a quote a peer adds inside the
/// deepest quote of a cell is read with the cell's blocks alone (the change
/// is all inside them), and counts from the top.
#[test]
fn a_cells_blocks_read_on_their_own_count_the_tables_levels() {
    on_small_stack(|| {
        let (state, mut host, mut peer, innermost) = table_at_the_limit();
        // A first change inside the cell: read with the whole table, which
        // indexes its cells for the next.
        peer.paragraph(&innermost, "beside");
        let next = host
            .integrate_incremental(&state, &peer.delta())
            .unwrap()
            .unwrap();
        // The next reads the cell's blocks alone (the positive control).
        peer.paragraph(&innermost, "beside again");
        let (in_part, _) = rinch_editor_collab::testing::integrate_reads();
        let next = host
            .integrate_incremental(&next, &peer.delta())
            .unwrap()
            .unwrap();
        assert_eq!(
            rinch_editor_collab::testing::integrate_reads().0,
            in_part + 1,
            "the cell's blocks are read in part"
        );
        let inner = peer.quotes(innermost, 1);
        peer.paragraph(&inner, "deeper");
        let r = host.integrate_incremental(&next, &peer.delta());
        assert_too_deep(r, "a quote inside the cell's deepest");
    });
}

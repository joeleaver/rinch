use std::rc::Rc;

use rinch_editor_core::{EditorState, Fragment, Pos, Schema, Selection, default_plugins};

use super::{CollabSession, Waiting};

/// A peer's editor and session, and mine, which joined it: one empty paragraph. Little room.
struct Pair {
    schema: Rc<Schema>,
    theirs: EditorState,
    writer: CollabSession,
    mine: EditorState,
    me: CollabSession,
}

impl Pair {
    fn new(room: usize) -> Pair {
        let schema = Rc::new(Schema::starter_kit());
        let paragraph = schema.branch("paragraph", Fragment::empty()).unwrap();
        let doc = (schema.branch("doc", Fragment::from_node(paragraph))).unwrap();
        let state = EditorState::create(schema.clone(), doc, default_plugins());
        let mut tr = state.tr();
        tr.set_selection(Selection::cursor(Pos(1)));
        let theirs = state.apply(tr);
        let writer = CollabSession::new(&theirs).unwrap();
        let mut me = CollabSession::from_bytes(&writer.snapshot()).unwrap();
        me.waiting.room = room;
        let mine = theirs.clone();
        Pair {
            schema,
            theirs,
            writer,
            mine,
            me,
        }
    }

    /// The update for what `edit` makes of the peer's editor.
    fn write(&mut self, edit: impl FnOnce(&EditorState) -> EditorState) -> Vec<u8> {
        let next = edit(&self.theirs);
        let recorded = (self.writer).record_local(&self.schema, &self.theirs.doc, &next.doc);
        recorded.unwrap();
        self.theirs = next;
        self.writer.save_incremental().unwrap()
    }

    /// Whether I am shown something new.
    fn give(&mut self, update: &[u8]) -> bool {
        let next = self.me.integrate_incremental(&self.mine, update).unwrap();
        let shown = next.is_some();
        self.mine = next.unwrap_or_else(|| self.mine.clone());
        shown
    }

    /// I ask the peer for what I lack.
    fn reconcile(&mut self) {
        let answer = self.writer.sync_diff(&self.me.state_vector()).unwrap();
        self.give(&answer);
        assert!(!self.me.waits_for_updates());
    }
}

fn typed(state: &EditorState, text: &str) -> EditorState {
    let mut tr = state.tr();
    tr.insert_text(text).unwrap();
    state.apply(tr)
}

/// An endless stream of updates that lack one takes no more than the room there is, and what
/// was dropped comes back with the answer to a state vector.
#[test]
fn what_waits_is_bounded_and_can_be_had_again() {
    let mut pair = Pair::new(4096);
    pair.write(|state| typed(state, "x"));
    let mut most = 0;
    for _ in 1..200 {
        let update = pair.write(|state| typed(state, "x"));
        assert!(!pair.give(&update) && pair.me.waits_for_updates());
        most = most.max(pair.me.waiting.blocks.size());
    }
    assert!((1024..=4096).contains(&most), "{most}");
    pair.reconcile();
    assert_eq!(pair.mine.doc, pair.theirs.doc);
}

/// Wherever the room ends, the update that was missing brings in whole edits only: the
/// document reads, and what I type before I ask for the rest stays.
#[test]
fn what_is_dropped_never_leaves_half_an_edit() {
    let mut dropped = 0;
    for room in (1500..12_000).step_by(500) {
        let mut pair = Pair::new(room);
        let missing = pair.write(|state| typed(state, "x"));
        for nth in 1..60 {
            let update = pair.write(|state| match nth % 3 {
                2 => state.run("enter").unwrap(),
                _ => typed(state, "x"),
            });
            pair.give(&update);
        }
        dropped += usize::from(!pair.me.waiting.dropped.is_empty());
        assert!(pair.give(&missing), "room {room}");
        let next = typed(&pair.mine, "Z");
        let recorded = (pair.me).record_local(&pair.schema, &pair.mine.doc, &next.doc);
        recorded.unwrap();
        pair.mine = next;
        let mine = pair.me.save_incremental().unwrap();
        pair.reconcile();
        let shown = pair.writer.integrate_incremental(&pair.theirs, &mine);
        let theirs = shown.unwrap().unwrap().doc;
        assert_eq!(pair.mine.doc, theirs, "room {room}");
        assert!(format!("{theirs:?}").contains('Z'), "room {room}");
    }
    assert!(dropped > 10, "{dropped}");
}

/// Deletions that were dropped are asked for until the document has made each: not only until
/// what they delete is here, nor until the last of it is deleted, and also after a reload.
#[test]
fn dropped_deletions_are_known_until_an_answer() {
    let mut pair = Pair::new(Waiting::DELETES);
    let typed = pair.write(|state| typed(state, "abc"));
    let mut delete = |from| {
        pair.write(|state| {
            let mut tr = state.tr();
            tr.delete(from, from + 1).unwrap();
            state.apply(tr)
        })
    };
    let (last, first) = (delete(3), delete(1));
    for update in [&last, &first] {
        assert!(!pair.give(update) && pair.me.waiting.deletes.is_empty());
    }
    for late in [typed, last] {
        assert!(pair.give(&late) && pair.me.waits_for_updates());
    }
    pair.me = CollabSession::from_bytes(&pair.me.snapshot()).unwrap();
    assert!(pair.me.waits_for_updates());
    pair.reconcile();
    assert_eq!(pair.mine.doc, pair.theirs.doc);
    // Nothing is noted any more, so no transaction pays for noting it.
    let doc = &pair.me.cdoc.doc;
    let observed = doc.unobserve_transaction_cleanup("rinch-editor-collab/dropped");
    assert_eq!(observed.ok(), Some(false));
}

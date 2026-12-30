use std::rc::Rc;

use rinch_editor_core::{EditorState, Fragment, Pos, Schema, Selection, default_plugins};

use super::CollabSession;

/// An endless stream of updates that lack one takes no more than the room there is, and what
/// was dropped comes back with the answer to a state vector.
#[test]
fn what_waits_is_bounded_and_can_be_had_again() {
    let schema = Rc::new(Schema::starter_kit());
    let paragraph = schema.branch("paragraph", Fragment::empty()).unwrap();
    let doc = schema
        .branch("doc", Fragment::from_node(paragraph))
        .unwrap();
    let mut theirs = EditorState::create(schema.clone(), doc, default_plugins());
    let mut writer = CollabSession::new(&theirs).unwrap();
    let mut me = CollabSession::from_bytes(&writer.snapshot()).unwrap();
    let mut mine = theirs.clone();
    me.waiting.room = 4096;
    let mut most = 0;
    for nth in 0..200 {
        let mut tr = theirs.tr();
        tr.set_selection(Selection::cursor(Pos(1)));
        tr.insert_text("x").unwrap();
        let next = theirs.apply(tr);
        let recorded = writer.record_local(&schema, &theirs.doc, &next.doc);
        recorded.unwrap();
        theirs = next;
        let update = writer.save_incremental().unwrap();
        if nth == 0 {
            continue;
        }
        let shown = me.integrate_incremental(&mine, &update).unwrap();
        assert!(shown.is_none() && me.waits_for_updates());
        most = most.max(me.waiting.blocks.size());
    }
    assert!((1024..=4096).contains(&most), "{most}");
    let answer = writer.sync_diff(&me.state_vector()).unwrap();
    mine = me.integrate_incremental(&mine, &answer).unwrap().unwrap();
    assert_eq!(mine.doc, theirs.doc);
    assert!(!me.waits_for_updates());
}

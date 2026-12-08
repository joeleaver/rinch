//! [`Parked`]: a session put away between edits keeps its client id, so edits made
//! one session at a time continue one client's runs, and it resumes only from bytes
//! that hold exactly what it wrote.

use std::rc::Rc;

use rinch_editor_collab::testing::{session_from_bytes_with_client_id, session_with_client_id};
use rinch_editor_collab::{CollabError, CollabSession, Parked};
use rinch_editor_core::{EditorState, Fragment, Node, Pos, Schema, Selection, default_plugins};
use yrs::updates::decoder::Decode;
use yrs::{ClientID, Doc, ReadTxn, StateVector, Transact, Update};

fn para(s: &Schema, text: &str) -> Node {
    s.branch("paragraph", Fragment::from_node(s.text(text).unwrap()))
        .unwrap()
}

/// The document the edits start from: two paragraphs, written by client 1.
fn seed(s: &Rc<Schema>) -> Vec<u8> {
    let doc = s
        .branch(
            "doc",
            Fragment::from_children(vec![para(s, "first"), para(s, "second")]),
        )
        .unwrap();
    let state = EditorState::create(s.clone(), doc, default_plugins());
    session_with_client_id(&state, 1).unwrap().snapshot()
}

/// A plain yrs document every delta is merged into: what a server holds.
struct Hub(Doc);

impl Hub {
    fn new(bytes: &[u8]) -> Hub {
        let hub = Hub(Doc::new());
        hub.apply(bytes);
        hub
    }

    fn apply(&self, update: &[u8]) {
        self.0
            .transact_mut()
            .apply_update(Update::decode_v1(update).unwrap())
            .unwrap();
    }

    fn bytes(&self) -> Vec<u8> {
        self.0
            .transact()
            .encode_state_as_update_v1(&StateVector::default())
    }
}

/// Type `text` at the end of the first paragraph of what `session` holds, and answer
/// the delta.
fn type_in_first(session: &mut CollabSession, s: &Rc<Schema>, text: &str) -> Vec<u8> {
    let before = session.projected_doc(s).unwrap();
    let end = 1 + before.child(0).content().size();
    let state = EditorState::create(s.clone(), before.clone(), default_plugins());
    let mut tr = state.tr();
    tr.set_selection(Selection::cursor(Pos(end)));
    tr.insert_text(text).unwrap();
    let after = state.apply(tr).doc;
    session.record_local(s, &before, &after).unwrap();
    session.save_incremental().unwrap()
}

/// The text of each block of `bytes`' projection.
fn texts(s: &Schema, bytes: &[u8]) -> Vec<String> {
    let doc = CollabSession::from_bytes(bytes)
        .unwrap()
        .projected_doc(s)
        .unwrap();
    doc.content().iter().map(leaf_text).collect()
}

/// Every text under `node`, in order.
fn leaf_text(node: &Node) -> String {
    match node.text() {
        Some(t) => t.to_string(),
        None => node.content().iter().map(leaf_text).collect(),
    }
}

/// How many clients wrote `bytes`.
fn clients(bytes: &[u8]) -> usize {
    Update::decode_v1(bytes).unwrap().state_vector().len()
}

const WORDS: [&str; 5] = [" one", " two", " three", " four", " five"];

#[test]
fn edits_made_one_parked_session_at_a_time_are_one_clients_edits() {
    let s = Rc::new(Schema::starter_kit());
    let start = seed(&s);

    // The baseline: one live session (client 2) makes every edit.
    let live_hub = Hub::new(&start);
    let mut live = session_from_bytes_with_client_id(&start, 2).unwrap();
    for word in WORDS {
        live_hub.apply(&type_in_first(&mut live, &s, word));
    }

    // The same edits, each in a session resumed from what the hub holds and parked
    // after: byte for byte the document the live session made.
    let hub = Hub::new(&start);
    let mut parked: Option<Parked> = None;
    for word in WORDS {
        let bytes = hub.bytes();
        let mut session = match parked.take() {
            Some(p) => p.resume(&bytes).unwrap(),
            None => session_from_bytes_with_client_id(&bytes, 2).unwrap(),
        };
        hub.apply(&type_in_first(&mut session, &s, word));
        parked = Some(session.park());
    }
    assert_eq!(hub.bytes(), live_hub.bytes());
    assert_eq!(clients(&hub.bytes()), 2);
    assert_eq!(texts(&s, &hub.bytes())[0], "first one two three four five");
}

/// The cost `Parked` removes, pinned so a reader sees it: a fresh session per edit
/// writes each edit as a new client.
#[test]
fn a_fresh_session_per_edit_is_a_new_client_per_edit() {
    let s = Rc::new(Schema::starter_kit());
    let hub = Hub::new(&seed(&s));
    for word in WORDS {
        let mut session = CollabSession::from_bytes(&hub.bytes()).unwrap();
        hub.apply(&type_in_first(&mut session, &s, word));
    }
    assert_eq!(clients(&hub.bytes()), 1 + WORDS.len());
}

#[test]
fn resume_refuses_bytes_that_lack_its_last_edit_and_gives_the_identity_back() {
    let s = Rc::new(Schema::starter_kit());
    let start = seed(&s);
    let hub = Hub::new(&start);
    let mut session = session_from_bytes_with_client_id(&start, 2).unwrap();
    hub.apply(&type_in_first(&mut session, &s, " one"));
    let stale = hub.bytes();
    let late = type_in_first(&mut session, &s, " two");
    let parked = session.park();

    // The hub has not merged " two": writing on from it would reuse its clocks.
    let Err(refused) = parked.resume(&stale) else {
        panic!("stale bytes are refused");
    };
    assert!(
        matches!(refused.error, CollabError::NotResumable(ref m) if m.contains("lack its last edits")),
        "{}",
        refused.error
    );

    // Once the bytes catch up, the identity it gave back resumes.
    hub.apply(&late);
    let mut resumed = refused.parked.resume(&hub.bytes()).unwrap();
    hub.apply(&type_in_first(&mut resumed, &s, " three"));
    assert_eq!(clients(&hub.bytes()), 2);
    assert_eq!(texts(&s, &hub.bytes())[0], "first one two three");
}

#[test]
fn resume_refuses_bytes_another_replica_wrote_as_it() {
    let s = Rc::new(Schema::starter_kit());
    let start = seed(&s);
    let hub = Hub::new(&start);
    let mut session = session_from_bytes_with_client_id(&start, 2).unwrap();
    hub.apply(&type_in_first(&mut session, &s, " one"));
    let parked = session.park();

    // A second replica pinned to the same id (the misuse `Parked` exists to rule out)
    // writes as client 2.
    let mut rogue = session_from_bytes_with_client_id(&hub.bytes(), 2).unwrap();
    hub.apply(&type_in_first(&mut rogue, &s, " rogue"));

    let Err(refused) = parked.resume(&hub.bytes()) else {
        panic!("bytes ahead are refused");
    };
    assert!(
        matches!(refused.error, CollabError::NotResumable(ref m) if m.contains("never made")),
        "{}",
        refused.error
    );
}

#[test]
fn resume_refuses_bytes_that_do_not_load() {
    let s = Rc::new(Schema::starter_kit());
    let start = seed(&s);
    let parked = session_from_bytes_with_client_id(&start, 2).unwrap().park();
    let Err(refused) = parked.resume(b"not a document") else {
        panic!("junk is refused");
    };
    assert!(!matches!(refused.error, CollabError::NotResumable(_)));
    // Nothing was spent: the identity still resumes from good bytes.
    refused.parked.resume(&start).unwrap();
}

/// A parked editor and a live peer typing at the same time, each edit crossing the
/// other's in flight: everyone converges on both edits, as with live sessions.
#[test]
fn a_parked_editor_and_a_live_peer_converge() {
    let s = Rc::new(Schema::starter_kit());
    let start = seed(&s);
    let hub = Hub::new(&start);

    let mut peer = CollabSession::from_bytes(&start).unwrap();
    let mut peer_state = EditorState::create(
        s.clone(),
        peer.projected_doc(&s).unwrap(),
        default_plugins(),
    );

    let mut parked: Option<Parked> = None;
    for (i, word) in WORDS.iter().enumerate() {
        // The editor resumes from what the hub holds now...
        let bytes = hub.bytes();
        let mut editor = match parked.take() {
            Some(p) => p.resume(&bytes).unwrap(),
            None => CollabSession::from_bytes(&bytes).unwrap(),
        };
        // ...the peer types in the same paragraph meanwhile, unseen by the editor...
        let before = peer_state.doc.clone();
        let mut tr = peer_state.tr();
        tr.set_selection(Selection::cursor(Pos(1)));
        tr.insert_text(&i.to_string()).unwrap();
        peer_state = peer_state.apply(tr);
        peer.record_local(&s, &before, &peer_state.doc).unwrap();
        let from_peer = peer.save_incremental().unwrap();
        // ...and both deltas reach the hub, and the editor's the peer.
        let from_editor = type_in_first(&mut editor, &s, word);
        hub.apply(&from_peer);
        hub.apply(&from_editor);
        if let Some(next) = peer
            .integrate_incremental(&peer_state, &from_editor)
            .unwrap()
        {
            peer_state = next;
        }
        parked = Some(editor.park());
    }

    let converged = texts(&s, &hub.bytes());
    assert_eq!(converged[0], "43210first one two three four five");
    assert_eq!(converged[1], "second");
    assert_eq!(peer_state.doc, peer.projected_doc(&s).unwrap());
    assert_eq!(texts(&s, &peer.snapshot()), converged);
    assert_eq!(clients(&hub.bytes()), 3);
}

/// An update another replica wrote as the parked client, held in the bytes but waiting
/// on an earlier one they lack: yrs leaves it out of the state vector, so the clock
/// looks right, and resuming would write over the ids the missing update carries.
#[test]
fn resume_refuses_bytes_holding_updates_still_waiting_on_edits_they_lack() {
    let s = Rc::new(Schema::starter_kit());
    let start = seed(&s);
    let hub = Hub::new(&start);
    let mut session = session_from_bytes_with_client_id(&start, 2).unwrap();
    hub.apply(&type_in_first(&mut session, &s, " one"));
    let parked = session.park();
    let clock = || hub.0.transact().state_vector().get(&ClientID::new(2));
    let at_park = clock();

    // A replica pinned to the same id writes twice; the hub receives only the second.
    let mut rogue = session_from_bytes_with_client_id(&hub.bytes(), 2).unwrap();
    let _missing = type_in_first(&mut rogue, &s, " two");
    hub.apply(&type_in_first(&mut rogue, &s, " three"));
    assert!(hub.0.transact().has_missing_updates());
    // The clock is still the parked one: only the pending check sees the update.
    assert_eq!(clock(), at_park);

    let Err(refused) = parked.resume(&hub.bytes()) else {
        panic!("bytes with pending updates are refused");
    };
    assert!(
        matches!(refused.error, CollabError::NotResumable(ref m) if m.contains("waiting on edits")),
        "{}",
        refused.error
    );
}

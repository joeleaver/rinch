//! One update can carry what several peers did, and lack something for one of them only
//! (#3964): all that lacks nothing shows at once, and the rest as soon as what it lacks is
//! here, however many wait.

use super::differential::peers;
use super::out_of_order::{deliver, run};
use super::*;
use rinch_editor_core::{AttrValue, SetNodeAttrStep};
use yrs::updates::decoder::Decode;
use yrs::{Doc, OffsetKind, Options, ReadTxn, StateVector, Transact, Update};

const TEXTS: &str = "<p>one</p><p>mid</p><p>three</p><p>last</p>";

fn three(html: &str) -> [Peer; 3] {
    let Ok(all) = peers(html, 3).try_into() else {
        panic!("three peers");
    };
    all
}

/// A y-sync server that has the document of `peer`.
struct Server(Doc);

impl Server {
    fn new(peer: &Peer) -> Self {
        let server = Server(Doc::with_options(Options {
            offset_kind: OffsetKind::Utf16,
            ..Options::default()
        }));
        server.gets(&peer.session.snapshot());
        server
    }

    fn gets(&self, update: &[u8]) {
        let update = Update::decode_v1(update).unwrap();
        self.0.transact_mut().apply_update(update).unwrap();
    }

    /// What `peer` lacks, and all that the server itself could not take in yet.
    fn answer(&self, peer: &Peer) -> Vec<u8> {
        let has = StateVector::decode_v1(&peer.session.state_vector()).unwrap();
        self.0.transact().encode_state_as_update_v1(&has)
    }
}

fn sent(peer: &mut Peer) -> Vec<u8> {
    peer.session.save_incremental().unwrap()
}

#[test]
fn a_server_that_lacks_one_update_still_brings_what_everyone_else_typed() {
    let [mut me, mut p, mut q] = three(TEXTS);
    let server = Server::new(&me);
    q.type_after("last", "Q");
    let missing = sent(&mut q);
    q.type_after("lastQ", "R");
    server.gets(&sent(&mut q));
    for shown in ["oneP", "onePP", "onePPP"] {
        p.type_after("one", "P");
        server.gets(&sent(&mut p));
        let answer = server.answer(&me);
        assert!(deliver(&mut me, &answer));
        assert_eq!(me.texts(), [shown, "mid", "three", "last"]);
        assert!(me.session.waits_for_updates());
    }
    assert!(deliver(&mut me, &missing));
    assert_eq!(me.texts(), ["onePPP", "mid", "three", "lastQR"]);
    assert!(!me.session.waits_for_updates());
}

#[test]
fn what_is_complete_in_merged_updates_shows_at_once() {
    let [mut me, mut p, mut q] = three(TEXTS);
    q.type_after("last", "Q");
    let missing = sent(&mut q);
    q.type_after("lastQ", "R");
    p.type_after("one", "P");
    let both = yrs::merge_updates_v1([sent(&mut p), sent(&mut q)]).unwrap();
    assert!(deliver(&mut me, &both));
    assert_eq!(me.texts(), ["oneP", "mid", "three", "last"]);
    p.type_after("three", "P");
    assert!(deliver(&mut me, &sent(&mut p)));
    assert_eq!(me.texts(), ["oneP", "mid", "threeP", "last"]);
    assert!(deliver(&mut me, &missing));
    assert_eq!(me.texts(), ["oneP", "mid", "threeP", "lastQR"]);
}

#[test]
fn an_update_waits_for_nothing_but_its_own_however_many_wait() {
    let [mut me, mut p, mut q] = three(TEXTS);
    q.type_after("last", "Q");
    let missing = sent(&mut q);
    let mut wait_for_q = |me: &mut Peer| {
        for _ in 0..70 {
            q.type_text("x");
            assert!(deliver(me, &sent(&mut q)));
        }
    };
    wait_for_q(&mut me);
    p.type_after("one", "P");
    let first = sent(&mut p);
    p.type_after("oneP", "O");
    assert!(deliver(&mut me, &sent(&mut p)));
    wait_for_q(&mut me);
    assert_eq!(me.texts(), ["one", "mid", "three", "last"]);
    assert!(deliver(&mut me, &first));
    assert_eq!(me.texts(), ["onePO", "mid", "three", "last"]);
    p.type_after("three", "!");
    assert!(deliver(&mut me, &sent(&mut p)));
    assert_eq!(me.texts(), ["onePO", "mid", "three!", "last"]);
    assert!(deliver(&mut me, &missing));
    let last = format!("lastQ{}", "x".repeat(140));
    assert_eq!(me.texts(), ["onePO", "mid", "three!", &last]);
    assert!(!me.session.waits_for_updates());
}

/// What was typed into a paragraph waits here, and the server has collected it since: that
/// lacks nothing any more.
#[test]
fn what_was_collected_takes_the_place_of_what_waits() {
    let [mut me, mut p, mut q] = three(TEXTS);
    let server = Server::new(&me);
    q.type_after("mid", "Q");
    let missing = sent(&mut q);
    server.gets(&missing);
    assert!(deliver(&mut p, &missing));
    p.type_after("midQ", "P");
    let early = sent(&mut p);
    server.gets(&early);
    deliver(&mut me, &early);
    assert!(me.session.waits_for_updates());
    p.cut(5, 12);
    p.type_after("last", "P");
    server.gets(&sent(&mut p));

    // All that `p` did, without what `q` did.
    let mut has = StateVector::decode_v1(&me.session.state_vector()).unwrap();
    has.merge(Update::decode_v1(&missing).unwrap().state_vector());
    let answer = server.0.transact().encode_diff_v1(&has);
    assert!(deliver(&mut me, &answer));
    assert_eq!(me.texts().last().unwrap(), "lastP");
}

/// The server took in that the paragraph's kind was replaced, and dropped the old one, but
/// not yet by what.
#[test]
fn a_new_block_without_its_kind_waits_for_it() {
    let [mut me, mut p, mut q] = three(TEXTS);
    let server = Server::new(&me);
    p.put_caret_after("last");
    p.enter();
    p.type_text("new");
    let new = sent(&mut p);
    assert!(deliver(&mut q, &new));
    q.type_after("one", "Q");
    let missing = sent(&mut q);
    q.put_caret_after("new");
    run(&mut q, "setHeading1");
    server.gets(&new);
    server.gets(&sent(&mut q));
    p.type_after("mid", "P");
    server.gets(&sent(&mut p));

    let answer = server.answer(&me);
    let shown = deliver(&mut me, &answer);
    assert!(!me.session.is_poisoned());
    assert!(me.session.waits_for_updates());
    me.type_after("thr", "X");
    assert_eq!(me.texts()[..3], ["one", "mid", "thrXee"], "{shown}");
    assert!(deliver(&mut me, &missing));
    assert_eq!(me.texts(), ["oneQ", "midP", "thrXee", "last", "new"]);
    assert_eq!(me.state.doc.child(4).type_name(), "heading");
}

/// The server dropped two kinds of a paragraph as one. Here, a third stands between them.
#[test]
fn a_kind_that_is_gone_waits_for_the_next_and_leaves_the_one_that_is_here() {
    let [mut me, mut p, mut q] = three(TEXTS);
    let server = Server::new(&me);
    p.put_caret_after("last");
    run(&mut p, "setCodeBlock");
    let first = sent(&mut p);
    run(&mut p, "setParagraph");
    let second = sent(&mut p);
    q.type_after("one", "Q");
    let missing = sent(&mut q);
    for update in [&first, &second] {
        server.gets(update);
        assert!(deliver(&mut q, update));
    }
    q.put_caret_after("last");
    run(&mut q, "setCodeBlock");
    server.gets(&sent(&mut q));

    let answer = server.answer(&me);
    assert!(deliver(&mut me, &first));
    me.put_caret_after("last");
    run(&mut me, "setHeading1");
    deliver(&mut me, &answer);
    assert!(!me.session.is_poisoned());
    assert_eq!(me.state.doc.child(3).type_name(), "heading");
    me.type_after("thr", "X");
    assert!(deliver(&mut me, &missing));
    assert_eq!(me.texts(), ["oneQ", "mid", "thrXee", "last"]);
    assert_eq!(me.state.doc.child(3).type_name(), "code_block");
}

/// A picture's attributes are formatting: a change takes the old away and puts new in.
#[test]
fn a_picture_whose_new_attributes_wait_keeps_the_old_ones() {
    let [mut me, _, mut q] = three(r#"<p>ab<img src="a.png" alt="old">cd</p>"#);
    q.type_after("ab", "Q");
    let missing = sent(&mut q);
    q.edit(|tr| {
        let value = AttrValue::from("new");
        tr.step(Box::new(SetNodeAttrStep::new(4, "alt", value)))
            .unwrap();
    });
    let picture = |peer: &Peer, at: usize| {
        let picture = peer.state.doc.child(0).child(at).clone();
        assert_eq!(picture.type_name(), "image");
        picture.attrs().get_str("alt").map(str::to_string)
    };
    deliver(&mut me, &sent(&mut q));
    assert_eq!(picture(&me, 1).as_deref(), Some("old"));
    me.select(6, 6);
    me.type_text("X");
    assert!(deliver(&mut me, &missing));
    assert_eq!(picture(&me, 1).as_deref(), Some("new"));
    assert_eq!(me.texts(), ["abQcdX"]);
}

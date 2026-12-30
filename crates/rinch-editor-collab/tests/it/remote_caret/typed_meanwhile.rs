//! What is edited while an update waits for one it builds on (#3964): every edit is made to
//! the characters and blocks the user saw, nobody's typing is lost, and what waits is kept
//! until it can be read, through a save too.

use std::collections::BTreeSet;

use super::differential::{peers, roller};
use super::nothing_added::{receive, shared_copy};
use super::out_of_order::{Waiting, all_waiting, deliver, run};
use super::*;
use rinch_editor_collab::testing::grow_first_table_update;
use rinch_editor_collab::{CollabError, StickyAssoc};
use yrs::updates::encoder::Encode;
use yrs::{Any, Array, Map, Out, ReadTxn, StateVector, Text, Transact};

/// The second peer typed two letters before `mid`, which I do not see yet.
fn zz(peer: &mut Peer) {
    peer.select(6, 6);
    peer.type_text("zz");
}

fn joined(bytes: &[u8], id: u64, schema: &Rc<Schema>) -> Peer {
    let session = session_from_bytes_with_client_id(bytes, id).unwrap();
    let doc = session.projected_doc(schema).unwrap();
    Peer {
        schema: schema.clone(),
        state: EditorState::create(schema.clone(), doc, plugins()),
        session,
    }
}

/// Its snapshot has a second part.
fn something_waits(peer: &Peer) -> bool {
    peer.session.snapshot().ends_with(b"\0rnwait\x02")
}

fn has_what_it_shows(peer: &Peer) {
    assert_eq!(
        peer.session.projected_doc(&peer.schema).unwrap(),
        peer.state.doc
    );
}

/// Bring everyone what I did meanwhile, and me what I lack: all have one document.
fn settle(all: &mut Waiting) -> Vec<String> {
    let mine = all.me.session.save_incremental().unwrap();
    if !mine.is_empty() {
        assert!(deliver(&mut all.first, &mine));
        assert!(deliver(&mut all.second, &mine));
    }
    assert!(deliver(&mut all.first, &all.early));
    assert!(deliver(&mut all.me, &all.missing));
    for peer in [&all.me, &all.first, &all.second] {
        has_what_it_shows(peer);
        assert_eq!(peer.state.doc, all.me.state.doc);
    }
    all.me.texts()
}

#[test]
fn a_cut_takes_the_letters_that_were_on_the_screen() {
    let mut all = all_waiting(zz);
    let me = &mut all.me;
    me.cut(me.after("m") - 1, me.after("mi"));
    assert_eq!(me.texts(), ["one", "d", "three", "last"]);
    assert_eq!(settle(&mut all), ["one", "zzd", "three", "last"]);
}

#[test]
fn every_kind_of_edit_is_made_where_the_user_made_it() {
    type Edit = fn(&mut Peer);
    let edits: [(&str, Edit, &[&str]); 6] = [
        (
            "typing",
            |me| me.type_after("mi", "X"),
            &["one", "zzmiXd", "three", "last"],
        ),
        (
            "a split",
            |me| {
                me.put_caret_after("mi");
                me.enter();
            },
            &["one", "zzmi", "d", "three", "last"],
        ),
        (
            "a new paragraph",
            |me| {
                me.put_caret_after("three");
                me.enter();
                me.type_text("new");
            },
            &["one", "zzmid", "three", "new", "last"],
        ),
        (
            "a paragraph taken out",
            |me| me.cut(me.after("one") + 1, me.after("mid") + 1),
            &["one", "three", "last"],
        ),
        (
            "text after the waiting change",
            |me| me.type_after("las", "X"),
            &["one", "zzmid", "three", "lasXt"],
        ),
        (
            "bold",
            |me| {
                me.select(me.after("m") - 1, me.after("mi"));
                run(me, "toggleBold");
            },
            &["one", "zzmid", "three", "last"],
        ),
    ];
    for (what, edit, expected) in edits {
        let mut all = all_waiting(zz);
        edit(&mut all.me);
        has_what_it_shows(&all.me);
        assert_eq!(settle(&mut all), expected, "{what}");
        if what == "bold" {
            let mid = all.me.state.doc.child(1);
            // What the peer typed right at its start is in it as well.
            assert_eq!(mid.child(0).text(), Some("zzmi"), "{what}");
            assert_eq!(mid.child(0).marks().len(), 1, "{what}");
            assert_eq!(mid.child(1).marks().len(), 0, "{what}");
        }
    }
}

#[test]
fn undo_and_redo_meanwhile_are_of_the_users_own_edits() {
    let mut all = all_waiting(zz);
    let me = &mut all.me;
    me.cut(me.after("m") - 1, me.after("mi"));
    run(me, "undo");
    assert_eq!(me.texts(), ["one", "mid", "three", "last"]);
    run(me, "redo");
    has_what_it_shows(me);
    assert_eq!(settle(&mut all), ["one", "zzd", "three", "last"]);
    // And across the arrival.
    run(&mut all.me, "undo");
    has_what_it_shows(&all.me);
    assert_eq!(all.me.texts(), ["one", "zzmid", "three", "last"]);
}

#[test]
fn several_updates_wait_and_come_in_together() {
    let mut all = all_waiting(zz);
    let me = &mut all.me;
    for word in [" a", " b", " c"] {
        me.type_after("one", "!");
        all.second.put_caret_after("last");
        all.second.enter();
        all.second.type_text(word);
        // All it did since the start of the wait builds on the heading.
        let delta = all.second.session.save_incremental().unwrap();
        deliver(me, &delta);
        has_what_it_shows(me);
        // The first peer gets it all at the end, in one.
        all.early = yrs::merge_updates_v1([all.early, delta]).unwrap();
    }
    let texts = settle(&mut all);
    assert_eq!(texts[..3], ["one!!!", "zzmid", "three"]);
    // A code block's Enter is a new line in it.
    assert!(texts.concat().contains(" a"), "{texts:?}");
    assert!(texts.concat().contains(" b") && texts.concat().contains(" c"));
}

/// The missing update never comes. The user goes on, sees what others do that builds on
/// nothing missing, and a save holds it all without growing.
#[test]
fn a_document_lives_on_while_an_update_waits_for_ever() {
    let mut all = all_waiting(zz);
    let schema = all.me.schema.clone();
    let mut fourth = joined(&all.me.session.snapshot(), 4, &schema);
    let me = &mut all.me;
    for _ in 0..3 {
        fourth.type_after("thr", "4");
        let delta = fourth.session.save_incremental().unwrap();
        assert!(deliver(me, &delta), "it builds on nothing missing");
        me.type_after("one", "1");
        let delta = me.session.save_incremental().unwrap();
        assert!(deliver(&mut fourth, &delta));
    }
    assert_eq!(me.texts(), ["one111", "mid", "thr444ee", "last"]);
    assert_eq!(fourth.texts(), me.texts());
    let size = me.session.snapshot().len();
    for _ in 0..50 {
        assert!(!deliver(me, &all.early), "each time it says so");
    }
    assert!(!me.session.is_poisoned());
    assert_eq!(me.session.snapshot().len(), size);
}

#[test]
fn many_updates_wait_in_little_room_and_all_come_in() {
    let mut all = all_waiting(zz);
    all.second.put_caret_after("last");
    let sv = all.first.session.state_vector();
    let mut received = 0;
    for _ in 0..300 {
        all.second.type_text("k");
        // Each answer has all the ones before it had.
        all.early = all.second.session.sync_diff(&sv).unwrap();
        received += all.early.len();
        deliver(&mut all.me, &all.early);
    }
    has_what_it_shows(&all.me);
    let waiting = all.me.session.snapshot().len() - document_alone(&all.me).len();
    assert!(waiting < received / 3, "{waiting} of {received}");
    assert!(settle(&mut all)[3].contains(&"k".repeat(300)));
}

/// yrs merged a waiting update into a saved document, or an older build did.
#[test]
fn a_document_saved_with_an_update_parked_in_it_gets_it_when_it_can() {
    let mut all = peers("<p>one</p><p>mid</p>", 3).into_iter();
    let mut next = || all.next().unwrap();
    let (me, mut first, mut second) = (next(), next(), next());
    first.type_after("m", "Q");
    let missing = first.session.save_incremental().unwrap();
    assert!(deliver(&mut second, &missing));
    second.type_after("Q", "R");
    let early = second.session.save_incremental().unwrap();

    let bytes = yrs::merge_updates_v1([document_alone(&me), early]).unwrap();
    let mut me = joined(&bytes, 7, &me.schema);
    assert_eq!(me.texts(), ["one", "mid"]);
    assert!(something_waits(&me));
    me.type_after("mi", "X");
    has_what_it_shows(&me);
    assert!(deliver(&mut me, &missing));
    has_what_it_shows(&me);
    assert_eq!(me.texts(), ["one", "mQRiXd"]);
    assert!(!something_waits(&me));
}

#[test]
fn a_save_made_meanwhile_loads_and_has_the_waiting_update() {
    let mut all = all_waiting(zz);
    all.me.type_after("one", "!");
    let bytes = all.me.session.snapshot();
    let again = joined(&bytes, 7, &all.me.schema);
    assert_eq!(again.texts(), ["one!", "mid", "three", "last"]);
    // Saved and loaded once more, and typed in.
    let mut again = joined(&again.session.snapshot(), 8, &again.schema);
    again.type_after("mi", "X");
    assert!(deliver(&mut again, &all.missing));
    has_what_it_shows(&again);
    assert_eq!(again.texts(), ["one!", "zzmiXd", "three", "last"]);
    assert_eq!(again.state.doc.child(3).type_name(), "code_block");
}

/// yrs alone reads the document out of it, and a peer that is sent one takes both parts.
#[test]
fn a_save_made_meanwhile_is_an_update_too() {
    let mut all = all_waiting(zz);
    all.me.type_after("one", "!");
    let bytes = all.me.session.snapshot();
    let plain = yrs::Doc::new();
    receive(&plain, &bytes);
    let content = plain.get_or_insert_array("content");
    assert_eq!(content.len(&plain.transact()), 4);

    let mut late = joined(&document_alone(&all.me), 9, &all.me.schema);
    assert!(deliver(&mut late, &bytes));
    assert_eq!(late.texts(), ["one!", "mid", "three", "last"]);
    assert!(deliver(&mut late, &all.missing));
    assert_eq!(late.texts(), ["one!", "zzmid", "three", "last"]);
}

/// The document alone, as a peer that got nothing out of order has it.
pub(super) fn document_alone(peer: &Peer) -> Vec<u8> {
    let nothing = StateVector::default().encode_v1();
    peer.session.sync_diff(&nothing).unwrap()
}

#[test]
fn a_parked_identity_is_not_resumed_from_bytes_with_a_waiting_update() {
    let all = all_waiting(zz);
    let bytes = all.me.session.snapshot();
    let refused = all.me.session.park().resume(&bytes).unwrap_err();
    assert!(matches!(refused.error, CollabError::NotResumable(_)));
}

/// The state vector does not claim what waits, so a peer that has everything sends it all.
#[test]
fn a_reconnect_brings_what_was_missing_and_what_waited() {
    let mut all = all_waiting(zz);
    let me = &mut all.me;
    me.type_after("mi", "X");
    let theirs = all.second.session.sync_diff(&me.session.state_vector());
    let mine = me.session.sync_diff(&all.second.session.state_vector());
    assert!(deliver(me, &theirs.unwrap()));
    assert!(deliver(&mut all.second, &mine.unwrap()));
    assert_eq!(me.texts(), ["one", "zzmiXd", "three", "last"]);
    assert_eq!(all.second.state.doc, me.state.doc);
    has_what_it_shows(me);
}

/// Something that never reads arrives while another update waits, and the peer who sent it
/// takes it back later.
#[test]
fn what_never_reads_poisons_while_another_waits_and_both_heal() {
    let mut all = all_waiting(zz);
    let me = &mut all.me;
    let raw = shared_copy(me);
    let sv = raw.transact().state_vector();
    let text = |doc: &yrs::Doc| {
        let content = doc.get_or_insert_array("content");
        let Some(Out::YMap(block)) = content.get(&doc.transact(), 0) else {
            panic!("no block");
        };
        let Some(Out::YText(text)) = block.get(&doc.transact(), "text") else {
            panic!("no text");
        };
        text
    };
    let one = text(&raw);
    one.insert_embed(&mut raw.transact_mut(), 1, Any::Bool(true));
    let junk = raw.transact().encode_diff_v1(&sv);
    let sv = raw.transact().state_vector();
    one.remove_range(&mut raw.transact_mut(), 1, 1);
    let cure = raw.transact().encode_diff_v1(&sv);

    me.type_after("mi", "X");
    assert!(!deliver(me, &junk));
    assert!(
        me.session.is_poisoned(),
        "it lacks nothing, and does not read"
    );
    // What waited goes in all the same.
    assert!(!deliver(me, &all.missing));
    assert!(me.session.is_poisoned());
    let sticky = me
        .session
        .sticky_index_with(&me.state.doc, Pos(1), StickyAssoc::After);
    assert_eq!(sticky, None);
    assert!(deliver(me, &cure));
    assert!(!me.session.is_poisoned());
    has_what_it_shows(me);
    assert_eq!(me.texts(), ["one", "zzmiXd", "three", "last"]);
}

#[test]
fn a_table_too_large_to_read_freezes_and_thaws_while_an_update_waits() {
    let table = "<table><tr><td>a</td><td>b</td></tr></table>";
    let html = format!("<p>one</p>{table}<p>last</p>");
    let mut all = peers(&html, 3).into_iter();
    let mut next = || all.next().unwrap();
    let (mut me, mut first, mut second) = (next(), next(), next());
    first.put_caret_after("last");
    run(&mut first, "setHeading1");
    let missing = first.session.save_incremental().unwrap();
    assert!(deliver(&mut second, &missing));
    second.put_caret_after("last");
    run(&mut second, "setCodeBlock");
    second.type_after("one", " two");
    let sv = first.session.state_vector();
    assert!(!deliver(&mut me, &second.session.sync_diff(&sv).unwrap()));

    let large = grow_first_table_update(&document_alone(&me), 2_000).unwrap();
    assert!(deliver(&mut me, &large), "it reads, as a placeholder");
    assert!(me.session.is_frozen());
    let shown = me.state.doc.clone();
    let mut tr = me.state.tr();
    tr.set_selection(Selection::cursor(Pos(1)));
    tr.insert_text("X").unwrap();
    let refused = (me.session).record_local(&me.schema, &shown, &me.state.apply(tr).doc);
    assert!(matches!(refused, Err(CollabError::OversizedTable(_))));

    let id = me.session.oversized_tables()[0].id.clone();
    let cured = me.session.delete_oversized_table(&me.state, &id).unwrap();
    me.state = cured.unwrap();
    assert!(!me.session.is_frozen());
    me.type_after("on", "X");
    assert!(deliver(&mut me, &missing));
    has_what_it_shows(&me);
    assert_eq!(me.texts(), ["onXe two", "last"]);
}

#[test]
fn an_edit_after_a_merge_the_editor_does_not_show_is_made_where_the_user_made_it() {
    let (mut me, mut them) = paragraphs(&["one", "mid"]);
    them.select(1, 1);
    them.enter();
    them.type_after("on", "zz");
    me.session.merge(&them.session).unwrap();
    // The session shares both, and the editor has its own document still.
    let texts = |peer: &Peer| joined(&peer.session.snapshot(), 9, &peer.schema).texts();
    assert_eq!(texts(&me), them.texts());
    me.cut(me.after("m") - 1, me.after("mi"));
    assert_eq!(me.texts(), ["one", "d"]);
    assert_eq!(texts(&me), ["", "onzze", "d"]);
    let mine = me.session.save_incremental().unwrap();
    assert!(deliver(&mut them, &mine));
    let theirs = them.session.sync_diff(&me.session.state_vector()).unwrap();
    assert!(deliver(&mut me, &theirs));
    // An answer with nothing new in it is still read.
    assert_eq!(them.texts(), ["", "onzze", "d"]);
    assert!(!me.session.is_poisoned());

    // An editor given the merged document edits that one.
    let (mut me, mut them) = paragraphs(&["one", "mid"]);
    them.type_after("on", "zz");
    me.session.merge(&them.session).unwrap();
    let doc = me.session.projected_doc(&me.schema).unwrap();
    me.state = EditorState::create(me.schema.clone(), doc, plugins());
    me.type_after("onzz", "X");
    has_what_it_shows(&me);
    assert_eq!(me.texts(), ["onzzXe", "mid"]);
    them.takes_all_of(&mut me);
    assert_eq!(them.state.doc, me.state.doc);
}

#[test]
fn merging_a_session_brings_what_waits_in_it() {
    let mut all = all_waiting(zz);
    let mut other = joined(&document_alone(&all.me), 9, &all.me.schema);
    other.type_after("one", "!");
    other.session.merge(&all.me.session).unwrap();
    joined(&other.session.snapshot(), 10, &other.schema);
    assert!(deliver(&mut other, &all.missing));
    assert_eq!(other.texts(), ["one!", "zzmid", "three", "last"]);
    all.me.session.merge(&other.session).unwrap();
    let doc = all.me.session.projected_doc(&other.schema).unwrap();
    assert_eq!(doc, other.state.doc);
}

/// A block one peer emptied and made another kind keeps what a peer typed in it meanwhile
/// (#3968), and each undoes only what is its own.
#[test]
fn an_emptied_block_of_another_kind_keeps_what_a_peer_types_in_it() {
    let (mut me, mut them) = paragraphs(&["one", "mid"]);
    me.cut(me.after("m") - 1, me.after("mid"));
    run(&mut me, "setHeading1");
    them.type_after("mid", "Z");
    me.takes_all_of(&mut them);
    them.takes_all_of(&mut me);
    let is = |peer: &Peer, kind: &str, text: &str| {
        has_what_it_shows(peer);
        assert_eq!(peer.state.doc.child(1).type_name(), kind);
        assert_eq!(peer.texts(), ["one", text]);
    };
    is(&me, "heading", "Z");
    is(&them, "heading", "Z");
    run(&mut me, "undo");
    is(&me, "paragraph", "Z");
    run(&mut me, "undo");
    is(&me, "paragraph", "Zmid");
    them.takes_all_of(&mut me);
    run(&mut them, "undo");
    is(&them, "paragraph", "mid");
    me.takes_all_of(&mut them);
    is(&me, "paragraph", "mid");
}

/// Four peers type letters nobody else types, cut some of what they see and change the kind
/// of blocks, emptied ones too, in a document with a list or without. Each gets the others'
/// updates in any order, some twice, some in an answer meant for another. Whatever
/// was typed and never cut is in the end in everyone's document, and what was cut is not.
fn typed_out_of_order(seeds: std::ops::RangeInclusive<u64>) -> [usize; 5] {
    let [
        mut edits,
        mut meanwhile,
        mut waited,
        mut poisoned,
        mut resumed,
    ] = [0; 5];
    for seed in seeds {
        let mut roll = roller(seed + 900);
        let html = match seed % 2 {
            0 => "<p>one</p><p>mid</p><p>three</p><p>last</p>",
            _ => "<p>one</p><ul><li><p>mid</p></li><li><p>three</p></li></ul><p>last</p>",
        };
        let mut all = peers(html, 4);
        let mut inbox: Vec<Vec<Vec<u8>>> = vec![Vec::new(); 4];
        let mut waiting = [false; 4];
        let (mut typed, mut cut) = (BTreeSet::new(), BTreeSet::new());
        let mut fresh = (0x4E00..).filter_map(char::from_u32);
        for _ in 0..60 {
            let who = roll(4);
            if roll(5) < 3 && !all[who].session.is_poisoned() {
                let peer = &mut all[who];
                let held = blocks(&peer.state.doc);
                let (start, text) = &held[roll(held.len())];
                let len = text.chars().count();
                let at = start + roll(len + 1);
                match roll(8) {
                    0..=3 => {
                        let letter = fresh.next().unwrap();
                        typed.insert(letter);
                        peer.select(at, at);
                        peer.type_text(&letter.to_string());
                    }
                    4 if len > 0 => {
                        let from = roll(len);
                        let n = 1 + roll((len - from).min(3));
                        cut.extend(text.chars().skip(from).take(n));
                        peer.cut(start + from, start + from + n);
                    }
                    5.. => {
                        // (`setParagraph` takes a block out of its list, which writes its text
                        // anew in another place: that needs another stored format, #1857.)
                        let in_list = peer.state.doc.resolve(Pos(*start)).unwrap().depth() > 1;
                        let kinds = ["setHeading1", "setCodeBlock", "setParagraph"];
                        let kind = kinds[roll(3 - usize::from(in_list))];
                        peer.select(at, at);
                        if let Some(next) = peer.state.run(kind) {
                            peer.commit(next);
                        }
                    }
                    _ => continue,
                }
                edits += 1;
                meanwhile += usize::from(waiting[who]);
                has_what_it_shows(peer);
                let other = (who + 1 + roll(3)) % 4;
                let sv = all[other].session.state_vector();
                let delta = all[who].session.save_incremental().unwrap();
                if delta.is_empty() {
                    continue;
                }
                for to in (0..4).filter(|to| *to != who) {
                    inbox[to].push(delta.clone());
                    if roll(6) == 0 {
                        inbox[to].push(all[who].session.sync_diff(&sv).unwrap());
                    }
                }
            } else if !inbox[who].is_empty() {
                let next = roll(inbox[who].len());
                let delta = inbox[who].remove(next);
                let was_poisoned = all[who].session.is_poisoned();
                deliver(&mut all[who], &delta);
                let now_poisoned = all[who].session.is_poisoned();
                poisoned += usize::from(now_poisoned && !was_poisoned);
                waiting[who] = something_waits(&all[who]) && !now_poisoned;
                waited += usize::from(waiting[who]);
                if waiting[who] && roll(3) == 0 {
                    // Closed and opened again.
                    let id = 100 + resumed as u64;
                    let schema = all[who].schema.clone();
                    all[who] = joined(&all[who].session.snapshot(), id, &schema);
                    resumed += 1;
                }
            }
        }
        for (who, left) in inbox.into_iter().enumerate() {
            for delta in left {
                deliver(&mut all[who], &delta);
            }
        }
        // Everyone asks everyone.
        for _ in 0..2 {
            for (to, from) in (0..16).map(|i| (i / 4, i % 4)).filter(|(a, b)| a != b) {
                if let Ok(theirs) = all[from].session.sync_diff(&all[to].session.state_vector()) {
                    deliver(&mut all[to], &theirs);
                }
            }
        }
        for peer in &all {
            assert!(!peer.session.is_poisoned(), "seed {seed}");
            has_what_it_shows(peer);
            assert_eq!(peer.state.doc, all[0].state.doc, "seed {seed}: converge");
        }
        let shown: BTreeSet<char> = all[0].texts().concat().chars().collect();
        let kept: BTreeSet<char> = typed.difference(&cut).copied().collect();
        let lost: Vec<_> = kept.difference(&shown).collect();
        assert!(lost.is_empty(), "seed {seed}: {lost:?} lost");
        let back: Vec<_> = (typed.intersection(&cut).filter(|c| shown.contains(*c))).collect();
        assert!(back.is_empty(), "seed {seed}: {back:?} were cut");
    }
    println!(
        "{edits} edits, {meanwhile} while an update waited; {waited} waited, {poisoned} \
         poisoned, {resumed} reopened while one waited"
    );
    [edits, meanwhile, waited, poisoned, resumed]
}

#[test]
fn nothing_typed_is_lost_whatever_order_updates_arrive_in() {
    let [_, meanwhile, waited, _, resumed] = typed_out_of_order(1..=60);
    assert!(meanwhile > 0 && waited > 0 && resumed > 0);
}

//! Updates that arrive before the ones they build on. What lacks something waits, outside the
//! document the editor writes to, until the missing one comes and brings it all. What both did is what a selection is judged by. What is typed meanwhile:
//! `super::typed_meanwhile`.

use super::differential::{peers, roller};
use super::nothing_added::{
    Item, any_edit, blank_copy, cell_around, difference, ends_now, items_of, mixed, receive,
};
use super::typed_meanwhile::document_alone;
use super::*;
use rinch_editor_core::serialize::node_to_html;

const TEXTS: &str = "<p>one</p><p>mid</p><p>three</p><p>last</p>";

/// Bring `peer` an update. Whether its document could be read. (An answer meant for another
/// peer can also poison the session until what that one had arrives: it has every deletion,
/// and not always what was put in instead.)
pub(super) fn deliver(peer: &mut Peer, delta: &[u8]) -> bool {
    match peer.session.integrate_incremental(&peer.state, delta) {
        Ok(next) => {
            if let Some(next) = next {
                peer.state = next;
            }
            true
        }
        Err(_) => false,
    }
}

pub(super) fn run(peer: &mut Peer, command: &str) {
    let next = peer.state.run(command).expect(command);
    peer.commit(next);
}

/// Three editors, one of which has an update it cannot read yet.
pub(super) struct Waiting {
    pub me: Peer,
    pub first: Peer,
    pub second: Peer,
    /// The first peer's heading, which I lack.
    pub missing: Vec<u8>,
    /// The second peer's answer to the first, which waits for it.
    pub early: Vec<u8>,
}

/// I have the selection from `on` to `thr`. One peer makes `last` a heading; another has that,
/// makes `last` a code block, and does `edit`. I got the second update only: nothing of it is
/// here yet, as all of it comes after the code block.
pub(super) fn all_waiting(edit: impl FnOnce(&mut Peer)) -> Waiting {
    let (all, before) = all_but_deletions_waiting(edit);
    assert_eq!(all.me.state.doc, before);
    all
}

/// As [`all_waiting`], with an `edit` that also deletes: what it deletes is here, so that is
/// done at once. And what my document was before it.
fn all_but_deletions_waiting(edit: impl FnOnce(&mut Peer)) -> (Waiting, Node) {
    let mut all = peers(TEXTS, 3).into_iter();
    let mut next = || all.next().unwrap();
    let (mut me, mut first, mut second) = (next(), next(), next());
    me.select(me.after("on"), me.after("thr"));
    let before = me.state.doc.clone();
    first.put_caret_after("last");
    run(&mut first, "setHeading1");
    let missing = first.session.save_incremental().unwrap();
    assert!(deliver(&mut second, &missing));
    second.put_caret_after("last");
    run(&mut second, "setCodeBlock");
    edit(&mut second);
    // An answer to the first peer's state vector, sent to everyone.
    let sv = first.session.state_vector();
    let early = second.session.sync_diff(&sv).unwrap();
    let done = deliver(&mut me, &early);
    assert_eq!(
        done,
        me.state.doc != before,
        "it says that it lacks something"
    );
    assert!(me.session.waits_for_updates(), "for the heading");
    assert!(!me.session.is_poisoned());
    let all = Waiting {
        me,
        first,
        second,
        missing,
        early,
    };
    (all, before)
}

fn waiting(edit: impl FnOnce(&mut Peer)) -> (Peer, Vec<u8>) {
    let all = all_waiting(edit);
    (all.me, all.missing)
}

fn selected(peer: &Peer) -> (usize, usize) {
    let selection = &peer.state.selection;
    (selection.anchor().0, selection.head().0)
}

#[test]
fn what_an_unreadable_update_put_into_a_selection_is_not_typed_over() {
    let (mut me, missing) = waiting(|peer| peer.type_after("mid", " a whole new sentence"));
    assert!(deliver(&mut me, &missing));
    me.type_text("X");
    assert_eq!(
        me.texts(),
        ["one", "mid a whole new sentence", "thrXee", "last"]
    );
}

#[test]
fn anything_an_unreadable_update_did_in_a_selection_makes_it_a_caret() {
    type Edit = fn(&mut Peer);
    let edits: [(&str, Edit); 6] = [
        ("bold", |p| {
            p.select(p.after("m"), p.after("mid"));
            run(p, "toggleBold");
        }),
        ("a deletion", |p| p.cut(p.after("m"), p.after("mi"))),
        ("a paragraph", |p| {
            p.put_caret_after("mid");
            p.enter();
            p.type_text("new");
        }),
        ("another kind of block", |p| {
            p.put_caret_after("mid");
            run(p, "setHeading1");
        }),
        ("a paragraph taken out", |p| {
            p.cut(p.after("one") + 1, p.after("mid") + 1)
        }),
        ("a word typed again", |p| {
            p.cut(p.after("m") - 1, p.after("mid"));
            p.type_text("mid");
        }),
    ];
    for (what, edit) in edits {
        let (
            Waiting {
                mut me, missing, ..
            },
            _,
        ) = all_but_deletions_waiting(edit);
        assert!(deliver(&mut me, &missing));
        let at = me.after("thr");
        assert_eq!(selected(&me), (at, at), "{what}");
    }
}

#[test]
fn a_selection_an_unreadable_update_left_alone_is_kept() {
    let edits: [fn(&mut Peer); 4] = [
        |_| {},
        |p| {
            p.select(1, 1);
            p.type_text("zz");
        },
        |p| p.type_after("three", " more"),
        |p| {
            p.put_caret_after("three");
            p.enter();
            p.type_text("new");
        },
    ];
    for (i, edit) in edits.into_iter().enumerate() {
        let (mut me, missing) = waiting(edit);
        assert!(deliver(&mut me, &missing));
        assert_eq!(selected(&me), (me.after("on"), me.after("thr")), "{i}");
        me.type_text("X");
        assert_eq!(me.texts().len(), 2 + usize::from(i == 3), "{i}");
    }
}

/// The document is still the one on the screen, so a selection made now is held as any other.
#[test]
fn a_selection_made_before_the_missing_update_arrives_is_kept() {
    let (mut me, missing) = waiting(|peer| {
        peer.select(1, 1);
        peer.type_text("zz");
    });
    let at = me.after("thr");
    me.type_after("three", "!");
    me.select(me.after("m"), at);
    assert!(deliver(&mut me, &missing));
    assert_eq!(selected(&me), (me.after("m"), me.after("thr")));
}

#[test]
fn a_selection_made_meanwhile_that_the_waiting_update_reaches_into_becomes_a_caret() {
    let (mut me, missing) = waiting(|peer| peer.type_after("mid", " more"));
    me.type_after("one", "!");
    let (from, to) = (me.after("on"), me.after("thr"));
    me.select(from, to);
    assert!(deliver(&mut me, &missing));
    let at = me.after("thr");
    assert_eq!(selected(&me), (at, at));
    assert_eq!(me.texts(), ["one!", "mid more", "three", "last"]);
}

/// The document is still the one on the screen: a place in it has a name in the shared one.
#[test]
fn a_sticky_index_made_while_an_update_waits_follows_its_text_when_it_comes() {
    let (mut me, missing) = waiting(|peer| {
        peer.select(1, 1);
        peer.enter();
    });
    let at = Pos(me.after("mi"));
    let sticky = me.session.sticky_index(&me.state.doc, at).unwrap();
    assert_eq!(me.session.resolve_sticky(&me.state.doc, &sticky), Some(at));
    assert!(deliver(&mut me, &missing));
    let now = Pos(me.after("mi"));
    assert_ne!(now, at);
    assert_eq!(me.session.resolve_sticky(&me.state.doc, &sticky), Some(now));
}

/// Everything the document I see holds. (Not what waits, which my snapshot has too.)
fn items_shown(me: &Peer) -> Vec<Item> {
    let shared = blank_copy();
    receive(&shared, &document_alone(me));
    items_of(&shared, &me.state.doc)
}

/// Three peers edit and see each other's edits at once; a fourth gets every update on its own,
/// in any order, some of them the answer to another peer's state vector.
#[test]
fn a_selection_holds_just_what_it_held_whatever_order_updates_arrive_in() {
    const SEEDS: u64 = 60;
    let (mut updates, mut kept, mut failed, mut behind) = (0, 0, 0, [0, 0]);
    let mut lost = 0;
    let mut bad = Vec::new();
    for seed in 1..=SEEDS {
        let mut roll = roller(seed + 77);
        let mut letters = roller(seed + 5000);
        let mut fresh = |n: usize| -> String {
            let letter = |_| ['a', 'b', ' ', '\u{1f600}'][letters(4)];
            (0..n).map(letter).collect()
        };
        let mut all = peers(&mixed(), 4);
        for _ in 0..8 {
            let mut inbox = Vec::new();
            for _ in 0..2 + roll(5) {
                let who = 1 + roll(3);
                let other = 1 + who % 3;
                let sv = all[other].session.state_vector();
                for _ in 0..1 + roll(2) {
                    let peer = &mut all[who];
                    let held = blocks(&peer.state.doc);
                    if roll(3) > 0 {
                        any_edit(peer, &mut roll, &mut fresh);
                        continue;
                    }
                    // Few blocks, so that one peer's change of a kind builds on another's.
                    let at = held[roll(held.len().min(4))].0;
                    peer.select(at, at);
                    let kind = ["setHeading1", "setCodeBlock", "setParagraph"][roll(3)];
                    if let Some(next) = peer.state.run(kind) {
                        peer.commit(next);
                    }
                }
                let delta = all[who].session.save_incremental().unwrap();
                if delta.is_empty() {
                    continue;
                }
                for peer in (1..4).filter(|peer| *peer != who) {
                    assert!(deliver(&mut all[peer], &delta));
                }
                let sent = match roll(3) {
                    0 => all[who].session.sync_diff(&sv).unwrap(),
                    _ => delta,
                };
                // An answer with nothing in it is no update, and brings no document.
                if sent != [0, 0] {
                    inbox.push(sent);
                }
            }
            let me = &mut all[0];
            // What I had when my document could last be read.
            let mut old: Option<(Node, Vec<Item>)> = None;
            while !inbox.is_empty() {
                let delta = inbox.swap_remove(roll(inbox.len()));
                let was_behind = old.is_some();
                let (old_doc, held) = old.take().unwrap_or_else(|| {
                    let held = blocks(&me.state.doc);
                    let first = roll(held.len());
                    let last = (first + [0, 1, 2, held.len()][roll(4)]).min(held.len() - 1);
                    let mut place =
                        |(start, text): &(usize, String)| start + roll(text.chars().count() + 1);
                    let (a, b) = (place(&held[first]), place(&held[last]));
                    me.select(a, b);
                    (me.state.doc.clone(), items_shown(me))
                });
                let selection = me.state.selection.clone();
                if !deliver(me, &delta) {
                    failed += 1;
                    old = Some((old_doc, held));
                    continue;
                }
                let was = (selection.from().0, selection.to().0);
                if was.0 == was.1 || !matches!(selection, Selection::Text(_)) {
                    continue;
                }
                updates += 1;
                let new = items_shown(me);
                let is = (me.state.selection.from().0, me.state.selection.to().0);
                if is.0 != is.1 {
                    kept += 1;
                    behind[0] += usize::from(was_behind);
                    if let Some(why) = difference(&held, &new, was, is) {
                        bad.push(format!(
                            "seed {seed}, behind {was_behind}: {was:?} is {is:?}: {why}\n  {}\n  {}",
                            node_to_html(&old_doc),
                            node_to_html(&me.state.doc)
                        ));
                    }
                } else {
                    behind[1] += usize::from(was_behind);
                    let doc = &me.state.doc;
                    lost += usize::from(ends_now(&held, &new, was).is_some_and(|now| {
                        cell_around(doc, now.0) == cell_around(doc, now.1)
                            && difference(&held, &new, was, now).is_none()
                    }));
                }
            }
            // One still waits: have all of it, and go on from there.
            let rest = all[1].session.sync_diff(&all[0].session.state_vector());
            let rest = rest.unwrap();
            assert!(deliver(&mut all[0], &rest));
            assert_eq!(
                all[0].state.doc, all[1].state.doc,
                "seed {seed}: they converge"
            );
        }
    }
    let [behind_kept, behind_caret] = behind;
    println!(
        "{updates} updates, {kept} kept, {lost} lost; {failed} could not be read, and after \
         those {behind_kept} kept, {behind_caret} a caret; {} bad",
        bad.len()
    );
    let shown = bad[..bad.len().min(6)].join("\n");
    assert!(bad.is_empty(), "{} bad: {shown}", bad.len());
    assert!(
        behind_kept > 0 && behind_caret > 0,
        "{behind_kept} kept, {behind_caret} not, after {failed}"
    );
}

//! The caret against the text rule alone, which is what `build_remote_transaction` has
//! without a session: through random edits it is never worse, and what is typed after each
//! update is taken and takes nothing with it.

use super::*;
use rinch_editor_collab::build_remote_transaction;
use rinch_editor_core::Slice;

/// How many documents each test plays through.
const SEEDS: u64 = 60;

/// A xorshift: the run is the seed's alone.
pub(super) fn roller(seed: u64) -> impl FnMut(usize) -> usize {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        ((x >> 8) % n as u64) as usize
    }
}

/// `n` editors of the document `html` reads as.
pub(super) fn peers(html: &str, n: u64) -> Vec<Peer> {
    let (host, second) = from_html(html);
    let snapshot = host.session.snapshot();
    let mut peers = vec![host, second];
    for id in 3..=n {
        let session = session_from_bytes_with_client_id(&snapshot, id).unwrap();
        let schema = peers[0].schema.clone();
        let doc = session.projected_doc(&schema).unwrap();
        let state = EditorState::create(schema.clone(), doc, plugins());
        peers.push(Peer {
            schema,
            state,
            session,
        });
    }
    peers
}

/// Bring `to` what `from` has and it has not: its state from before, if that changed it.
pub(super) fn take(peers: &mut [Peer], to: usize, from: usize) -> Option<EditorState> {
    let delta = peers[from]
        .session
        .sync_diff(&peers[to].session.state_vector())
        .unwrap();
    let me = &mut peers[to];
    let next = me
        .session
        .integrate_incremental(&me.state, &delta)
        .unwrap()?;
    Some(std::mem::replace(&mut me.state, next))
}

/// Every character with its position and where its block starts.
fn chars(doc: &Node) -> Vec<(char, usize, usize)> {
    fn walk(node: &Node, start: usize, out: &mut Vec<(char, usize, usize)>) {
        let mut at = start;
        for i in 0..node.child_count() {
            let child = node.child(i);
            match child.text() {
                Some(text) => out.extend(text.chars().zip(at..).map(|(c, at)| (c, at, start))),
                None if !child.is_leaf() => walk(child, at + 1, out),
                None => {}
            }
            at += child.node_size();
        }
    }
    let mut out = Vec::new();
    walk(doc, 0, &mut out);
    out
}

fn count(doc: &Node, c: char) -> usize {
    chars(doc).iter().filter(|held| held.0 == c).count()
}

fn rules(node: &Node) -> usize {
    let own = usize::from(node.type_name() == "horizontal_rule");
    own + (0..node.child_count())
        .map(|i| rules(node.child(i)))
        .sum::<usize>()
}

/// Whether `now` of `new` is beside the character a caret at `was` of `old` was beside:
/// the one before it, or where that is gone the one after it. `None` with both gone.
fn beside(old: &Node, new: &Node, was: usize, now: usize) -> Option<bool> {
    let (old, new) = (chars(old), chars(new));
    let start = old.iter().find(|c| c.1 <= was && was <= c.1 + 1)?.2;
    let own = |at: usize| old.iter().find(|c| c.1 == at && c.2 == start).map(|c| c.0);
    let places = |c: Option<char>| new.iter().filter(move |n| Some(n.0) == c);
    let before = was.checked_sub(1).and_then(own);
    if places(before).next().is_some() {
        return Some(places(before).any(|c| c.1 + 1 == now));
    }
    places(own(was)).next()?;
    // At the start of a text, what a peer typed there may stand between.
    Some(places(own(was)).any(|c| c.1 == now || (before.is_none() && c.2 == now)))
}

/// The document once an X is typed as the editor's view types it: where a selection cannot
/// be replaced in place (from a list into a paragraph), it is deleted first.
fn typed_over(state: &EditorState) -> Option<Node> {
    let mut tr = state.tr();
    if tr.insert_text("X").is_err() {
        tr = state.tr();
        tr.delete_selection().ok()?;
        tr.insert_text("X").ok()?;
    }
    Some(state.apply(tr).doc.clone())
}

fn run(peer: &mut Peer, command: &str) {
    if let Some(next) = peer.state.run(command) {
        peer.commit(next);
    }
}

/// One edit at a random place, `fresh` making characters no other place has.
pub(super) fn edit(
    peer: &mut Peer,
    roll: &mut dyn FnMut(usize) -> usize,
    fresh: &mut dyn FnMut(usize) -> String,
) {
    let held = blocks(&peer.state.doc);
    let (start, text) = held[roll(held.len())].clone();
    let len = text.chars().count();
    let place = start + roll(len + 1);
    peer.select(place, place);
    match roll(20) {
        0..=2 => run(peer, "enter"),
        3 | 4 => {
            peer.select(start, start);
            run(peer, "deleteCharBackward");
        }
        5 => {
            peer.select(start + len, start + len);
            run(peer, "deleteCharForward");
        }
        6 | 7 if len > 0 => {
            let from = start + roll(len);
            peer.select(from, (from + 1 + roll(3)).min(start + len));
            run(peer, "deleteSelection");
        }
        8 | 9 => {
            const KINDS: [&str; 8] = [
                "setHeading1",
                "setParagraph",
                "toggleBulletList",
                "wrapInBlockquote",
                "liftListItem",
                "sinkListItem",
                "insertHorizontalRule",
                "insertHardBreak",
            ];
            run(peer, KINDS[roll(KINDS.len())]);
        }
        10 => run(peer, ["addRowAfter", "deleteRow", "deleteColumn"][roll(3)]),
        11 | 12 => run(peer, "undo"),
        13 => run(peer, "redo"),
        // A top-level block taken out, and put in elsewhere or not at all.
        14 | 15 if peer.state.doc.child_count() > 3 => {
            let doc = peer.state.doc.clone();
            let starts = |doc: &Node, index: usize| -> usize {
                (0..index).map(|i| doc.child(i).node_size()).sum()
            };
            let index = roll(doc.child_count());
            let block = doc.child(index).clone();
            let at = starts(&doc, index);
            let put_back = roll(2) == 0;
            let to = roll(doc.child_count());
            peer.edit(|tr| {
                tr.delete(at, at + block.node_size()).unwrap();
                if put_back {
                    let to = starts(tr.doc(), to);
                    let slice = Slice::new(Fragment::from_node(block), 0, 0);
                    tr.replace(to, to, slice).unwrap();
                }
            });
        }
        _ => peer.type_text(&fresh(1 + roll(5))),
    }
}

/// Splits, joins, blocks moved, deleted and retyped, lists, quotes, rules, tables, typing,
/// undo and redo by two and three peers, every character of the document another.
#[test]
fn no_edit_puts_the_caret_or_a_selection_where_the_text_rule_does_better() {
    let (mut kept, mut better, mut worse, mut ranges) = (0, 0, 0, 0);
    let mut bad = Vec::new();
    for seed in 1..=SEEDS {
        let mut roll = roller(seed);
        let mut next = 0x4E00u32;
        let mut fresh = |n: usize| -> String {
            let mut one = || {
                next += 1;
                // Every ninth takes two units in the CRDT.
                let c = if next.is_multiple_of(9) {
                    next + 0x1_B000
                } else {
                    next
                };
                char::from_u32(c).unwrap()
            };
            (0..n).map(|_| one()).collect()
        };
        let f: Vec<String> = (0..9).map(|_| fresh(10)).collect();
        let html = format!(
            "<h1>{}</h1><p>{}</p><p></p><ul><li><p>{}</p><ul><li><p>{}</p></li></ul></li>\
             <li><p>{}</p></li></ul><hr><blockquote><p>{}</p><p>{}</p></blockquote><table><tbody>\
             <tr><td><p>{}</p></td><td><p></p></td></tr></tbody></table><p>{}</p>",
            f[0], f[1], f[2], f[3], f[4], f[5], f[6], f[7], f[8]
        );
        let mut peers = peers(&html, 2 + seed % 2);
        for round in 0..14 {
            for who in 0..peers.len() {
                for _ in 0..roll(4) {
                    edit(&mut peers[who], &mut roll, &mut fresh);
                }
                let held = blocks(&peers[who].state.doc);
                let mut place = || {
                    let (start, text) = &held[roll(held.len())];
                    let len = text.chars().count();
                    start + [0, len, roll(len + 1), roll(len + 1)][roll(4)]
                };
                let (anchor, head) = (place(), place());
                let caret = roll(3) > 0;
                peers[who].select(if caret { head } else { anchor }, head);
                let from = (who + 1 + roll(peers.len() - 1)) % peers.len();
                let Some(old) = take(&mut peers, who, from) else {
                    continue;
                };
                let new = &peers[who].state;
                if new.doc == old.doc {
                    continue;
                }
                let what = format!(
                    "seed {seed}/{round}: {:?} is {:?}\n  {:?}\n  {:?}",
                    old.selection,
                    new.selection,
                    blocks(&old.doc),
                    blocks(&new.doc)
                );
                // Not made a cell selection when it was set.
                let Selection::Text(_) = &old.selection else {
                    continue;
                };
                if caret {
                    let by_text = build_remote_transaction(&old, &new.doc).unwrap();
                    let by_text = old.apply(by_text.unwrap()).selection.head().0;
                    let now = new.selection.head().0;
                    let theirs = beside(&old.doc, &new.doc, head, by_text) == Some(true);
                    let ours = beside(&old.doc, &new.doc, head, now) == Some(true);
                    kept += usize::from(theirs);
                    better += usize::from(ours && !theirs);
                    if theirs && !ours {
                        worse += 1;
                        bad.push(format!("the text rule has {by_text}: {what}"));
                    }
                } else if !new.selection.is_empty() {
                    ranges += 1;
                    let turned = (new.selection.anchor() < new.selection.head()) != (anchor < head);
                    if turned {
                        bad.push(format!("turned round: {what}"));
                    }
                }
                let Some(after) = typed_over(new) else {
                    bad.push(format!("typing refused: {what}"));
                    continue;
                };
                let (from, to) = (anchor.min(head), anchor.max(head));
                let left = chars(&after);
                let selected = |at: usize| !caret && from <= at && at < to;
                let lost: String = chars(&old.doc)
                    .iter()
                    .filter(|c| !selected(c.1))
                    // Undo can write a text a second time: only what there is one of.
                    .filter(|c| [&old.doc, &new.doc].iter().all(|doc| count(doc, c.0) == 1))
                    .filter(|c| !left.iter().any(|n| n.0 == c.0))
                    .map(|c| c.0)
                    .collect();
                // The rules that were selected.
                let may_go = match caret {
                    true => 0,
                    false => {
                        let within = old.doc.slice(from, to).unwrap().content;
                        let within: usize = (0..within.child_count())
                            .map(|i| rules(within.child(i)))
                            .sum();
                        within
                    }
                };
                if !lost.is_empty() || rules(&after) + may_go < rules(&new.doc) {
                    bad.push(format!("typing took {lost:?} or a rule: {what}"));
                }
            }
        }
    }
    println!(
        "kept by the text rule {kept}, by the session alone {better}, by the text rule alone {worse}, ranges {ranges}, bad {}",
        bad.len()
    );
    assert!(
        bad.is_empty(),
        "{} bad: {}",
        bad.len(),
        bad[..bad.len().min(6)].join("\n")
    );
    assert!(
        better > kept / 10 && ranges > 50,
        "{better} of {kept}, {ranges}"
    );
}

/// Ordinary text, where every character is in many places. A peer corrects letters and
/// words, at my caret too, and adds paragraphs, but never splits or joins mine: the caret
/// stays in it.
#[test]
fn a_peers_corrections_never_take_the_caret_out_of_its_paragraph() {
    const TEXT: [&str; 6] = [
        "Please send the draft to Anna before lunch, if you can.",
        "We could meet at the office on Friday, or later.",
        "Bring your own mug, please, if you want coffee.",
        "The budget covers travel, but not meals.",
        "Remember to water the plants on the balcony.",
        "Our guests arrive late in the evening.",
    ];
    let mut by_text_left = 0;
    for seed in 1..=4 * SEEDS {
        let mut roll = roller(seed);
        let (mut me, mut them) = paragraphs(&TEXT);
        // A letter, or a word with the space before it.
        let piece = |text: &str, roll: &mut dyn FnMut(usize) -> usize| -> (usize, usize) {
            let gaps: Vec<usize> = text.match_indices(' ').map(|(at, _)| at).collect();
            let gap = roll(gaps.len() - 1);
            match roll(2) {
                0 => (gaps[gap], gaps[gap + 1]),
                _ => {
                    let at = 1 + roll(text.len() - 1);
                    (at, at + 1)
                }
            }
        };
        let mine = roll(TEXT.len());
        // Unlike any other, to know my paragraph by.
        let start = blocks(&me.state.doc)[mine].0;
        me.select(start, start);
        me.type_text("#");
        them.takes_all_of(&mut me);
        for _ in 0..4 {
            let index = |peer: &Peer| peer.texts().iter().position(|t| t.starts_with('#'));
            let (start, text) = blocks(&me.state.doc)[index(&me).unwrap()].clone();
            if text.matches(' ').count() < 3 {
                break;
            }
            let (from, to) = piece(&text, &mut roll);
            me.select(start + to, start + to);
            for _ in 0..1 + roll(6) {
                let (_, source) = (0, TEXT[roll(TEXT.len())]);
                let (a, b) = piece(source, &mut roll);
                let held = blocks(&them.state.doc);
                let other = roll(held.len());
                if held[other].1.starts_with('#') {
                    continue;
                }
                let end = held[other].0 + held[other].1.len();
                let at = held[other].0 + roll(held[other].1.len() + 1);
                match roll(4) {
                    0 => {
                        them.select(end, end);
                        them.enter();
                    }
                    _ => them.select(at, at),
                }
                them.type_text(&source[a..b]);
            }
            let start = blocks(&them.state.doc)[index(&them).unwrap()].0;
            them.cut(start + from, start + to);
            if roll(3) == 0 {
                them.type_text(["s", " the", ","][roll(3)]);
            }
            let old = me.state.clone();
            me.takes_all_of(&mut them);
            if me.state.doc == old.doc {
                continue;
            }
            let mine = blocks(&me.state.doc)[index(&me).unwrap()].clone();
            let within = |at: usize| mine.0 < at && at <= mine.0 + mine.1.len();
            let by_text = build_remote_transaction(&old, &me.state.doc).unwrap();
            by_text_left += usize::from(!within(old.apply(by_text.unwrap()).selection.head().0));
            let now = me.state.selection.head().0;
            assert!(
                within(now),
                "seed {seed}: {now} in {:?}",
                blocks(&me.state.doc)
            );
        }
    }
    println!("the text rule alone left the paragraph {by_text_left} times");
}

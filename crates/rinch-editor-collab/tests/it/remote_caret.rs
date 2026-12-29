//! The caret keeps its place in the text when one update from a peer changes its
//! paragraph **and** adds, removes or splits another block.
//!
//! The text alone cannot tell where it belongs then (the changed blocks no longer pair up
//! by index), and the caret used to go to the end of all that changed, so the rest of the
//! sentence was typed into the peer's paragraph. Two exchanges a second apart are enough:
//! the peer types, presses Enter, types on, and all of it arrives at once.

mod left_alone;

use std::rc::Rc;

use rinch_editor_collab::testing::{session_from_bytes_with_client_id, session_with_client_id};
use rinch_editor_collab::{CollabPlugin, CollabSession};
use rinch_editor_core::{
    EditorState, Fragment, Node, Plugin, Pos, Schema, Selection, Transaction, default_plugins,
};

struct Peer {
    schema: Rc<Schema>,
    state: EditorState,
    session: CollabSession,
}

fn plugins() -> Vec<Rc<dyn Plugin>> {
    let mut plugins = default_plugins();
    plugins.push(Rc::new(CollabPlugin));
    plugins
}

fn para(s: &Schema, text: &str) -> Node {
    let content = match text {
        "" => Fragment::empty(),
        text => Fragment::from_node(s.text(text).unwrap()),
    };
    s.branch("paragraph", content).unwrap()
}

/// Two editors of a document with `blocks`.
fn pair(blocks: impl Fn(&Schema) -> Vec<Node>) -> (Peer, Peer) {
    let schema = Rc::new(Schema::starter_kit());
    let doc = schema
        .branch("doc", Fragment::from_children(blocks(&schema)))
        .unwrap();
    let state = EditorState::create(schema.clone(), doc, plugins());
    let mut session = session_with_client_id(&state, 1).unwrap();
    let theirs = session_from_bytes_with_client_id(&session.snapshot(), 2).unwrap();
    let _ = session.save_incremental().unwrap();
    let doc = theirs.projected_doc(&schema).unwrap();
    let them = Peer {
        schema: schema.clone(),
        state: EditorState::create(schema.clone(), doc, plugins()),
        session: theirs,
    };
    let me = Peer {
        schema,
        state,
        session,
    };
    (me, them)
}

fn paragraphs(texts: &[&str]) -> (Peer, Peer) {
    pair(|s| texts.iter().map(|t| para(s, t)).collect())
}

/// Where each textblock's content starts, and its text.
fn blocks(doc: &Node) -> Vec<(usize, String)> {
    fn walk(node: &Node, start: usize, out: &mut Vec<(usize, String)>) {
        if node.is_textblock() {
            let text = (0..node.child_count())
                .filter_map(|i| node.child(i).text().map(str::to_string))
                .collect();
            out.push((start, text));
            return;
        }
        let mut at = start;
        for i in 0..node.child_count() {
            walk(node.child(i), at + 1, out);
            at += node.child(i).node_size();
        }
    }
    let mut out = Vec::new();
    walk(doc, 0, &mut out);
    out
}

impl Peer {
    fn edit(&mut self, f: impl FnOnce(&mut Transaction)) {
        let mut tr = self.state.tr();
        f(&mut tr);
        self.commit(self.state.apply(tr));
    }

    fn commit(&mut self, next: EditorState) {
        self.session
            .record_local(&self.schema, &self.state.doc, &next.doc)
            .expect("the edit projects");
        self.state = next;
    }

    /// The position just after the first `text`.
    fn after(&self, text: &str) -> usize {
        blocks(&self.state.doc)
            .iter()
            .find_map(|(start, held)| {
                let byte = held.find(text)? + text.len();
                Some(start + held[..byte].chars().count())
            })
            .unwrap_or_else(|| panic!("`{text}` is not in the document"))
    }

    fn select(&mut self, anchor: usize, head: usize) {
        self.edit(|tr| {
            tr.set_selection(Selection::text(Pos(anchor), Pos(head)));
        });
    }

    fn put_caret_after(&mut self, text: &str) {
        let at = self.after(text);
        self.select(at, at);
    }

    fn type_text(&mut self, text: &str) {
        self.edit(|tr| {
            tr.insert_text(text).unwrap();
        });
    }

    fn type_after(&mut self, place: &str, text: &str) {
        self.put_caret_after(place);
        self.type_text(text);
    }

    fn enter(&mut self) {
        let next = self.state.run("enter").expect("Enter applies");
        self.commit(next);
    }

    fn takes_all_of(&mut self, other: &mut Peer) {
        let delta = other.session.save_incremental().unwrap();
        if let Some(next) = self
            .session
            .integrate_incremental(&self.state, &delta)
            .unwrap()
        {
            self.state = next;
        }
    }

    fn texts(&self) -> Vec<String> {
        blocks(&self.state.doc).into_iter().map(|b| b.1).collect()
    }
}

#[test]
fn a_caret_at_the_end_of_its_paragraph_stays_there_when_a_peer_edits_it_and_adds_one() {
    let (mut me, mut them) = paragraphs(&["The tide turns twice a day."]);
    me.put_caret_after("day.");
    me.type_text(" Ada wro");
    them.type_after("twice", " each");
    them.put_caret_after("day.");
    them.enter();
    them.type_text("Ask Bo.");
    me.takes_all_of(&mut them);
    me.type_text("te.");
    assert_eq!(
        me.texts(),
        ["The tide turns twice each a day. Ada wrote.", "Ask Bo."]
    );
}

#[test]
fn a_caret_inside_its_paragraph_stays_when_a_peer_edits_it_and_removes_another() {
    let (mut me, mut them) = paragraphs(&["first", "one two three", "last"]);
    me.put_caret_after("two");
    them.type_after("one", "!");
    let (start, _) = blocks(&them.state.doc)[2];
    them.edit(|tr| {
        tr.delete(start - 1, start + 5).unwrap();
    });
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["first", "one! twoX three"]);
}

#[test]
fn a_caret_stays_when_a_peer_splits_its_paragraph_after_it() {
    let (mut me, mut them) = paragraphs(&["one two three four", "last"]);
    me.put_caret_after("one");
    them.put_caret_after("two three");
    them.enter();
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["oneX two three", " four", "last"]);
}

#[test]
fn a_caret_in_a_list_stays_when_a_peer_edits_its_item_and_adds_one() {
    let (mut me, mut them) = pair(|s| {
        let items = ["salt", "rope"].map(|t| {
            s.branch("list_item", Fragment::from_node(para(s, t)))
                .unwrap()
        });
        vec![
            s.branch("bullet_list", Fragment::from_children(items.to_vec()))
                .unwrap(),
        ]
    });
    me.put_caret_after("sa");
    them.type_after("salt", " and tar");
    them.enter();
    them.type_text("wax");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["saXlt and tar", "wax", "rope"]);
}

#[test]
fn a_selection_keeps_its_words_and_its_direction() {
    for backwards in [false, true] {
        let (mut me, mut them) = paragraphs(&["one two three", "last"]);
        let (from, to) = (me.after("one "), me.after("two"));
        let ends = if backwards { (to, from) } else { (from, to) };
        me.select(ends.0, ends.1);
        them.type_after("one", " and");
        them.type_after("two", "!");
        them.put_caret_after("last");
        them.enter();
        me.takes_all_of(&mut them);
        let (from, to) = (me.after("and "), me.after("two"));
        let ends = if backwards { (to, from) } else { (from, to) };
        let now = &me.state.selection;
        assert_eq!(
            (now.anchor().0, now.head().0),
            ends,
            "backwards {backwards}"
        );
    }
}

/// It collapsed to a caret whenever a peer typed anywhere in the document.
#[test]
fn a_selection_stays_when_a_peer_types_in_another_paragraph() {
    let (mut me, mut them) = paragraphs(&["first", "one two three", "last"]);
    let (from, to) = (me.after("one "), me.after("two"));
    me.select(from, to);
    them.type_after("first", "!!");
    me.takes_all_of(&mut them);
    them.type_after("last", "!!");
    me.takes_all_of(&mut them);
    let now = &me.state.selection;
    assert_eq!((now.anchor().0, now.head().0), (from + 2, to + 2));
}

/// A caret whose whole block a peer deleted still lands somewhere valid.
#[test]
fn a_caret_whose_block_is_gone_lands_in_what_is_left() {
    let (mut me, mut them) = paragraphs(&["first", "second", "last"]);
    me.put_caret_after("sec");
    let (start, _) = blocks(&them.state.doc)[1];
    them.edit(|tr| {
        tr.delete(start - 1, start + 7).unwrap();
    });
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts().len(), 2);
    assert!(me.texts().concat().contains('X'));
}

/// One writer types a sentence, a letter at a time, while a peer writes, adds, splits and
/// deletes paragraphs around it and types in front of it in its own. Whatever arrives
/// together, the sentence is there whole at the end, on both sides.
#[test]
fn a_sentence_typed_among_a_peers_edits_stays_whole() {
    const SENTENCE: &str = "Ada wrote that down in the year of the flood.";
    for seed in 1..=300u64 {
        // A xorshift: the run is the seed's alone.
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut roll = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        let (mut me, mut them) = paragraphs(&["alpha", "beta. ", "gamma"]);
        me.put_caret_after("beta. ");
        for letter in SENTENCE.chars() {
            me.type_text(&letter.to_string());
            if roll(3) == 0 {
                them.takes_all_of(&mut me);
            }
            for _ in 0..roll(3) {
                let held = blocks(&them.state.doc);
                let mine = held.iter().position(|b| b.1.contains("beta")).unwrap();
                let at = roll(held.len());
                let (start, text) = held[at].clone();
                // In the sentence's own paragraph the peer keeps in front of it.
                let end = match at == mine {
                    true => start + text.find("beta").unwrap(),
                    false => start + text.chars().count(),
                };
                let place = start + roll(end - start + 1);
                match roll(4) {
                    0 if held.len() > 2 && at != mine => them.edit(|tr| {
                        tr.delete(start - 1, end + 1).unwrap();
                    }),
                    1 if at != mine => {
                        them.select(place, place);
                        them.enter();
                    }
                    2 if at != mine => {
                        them.select(end, end);
                        them.enter();
                        them.type_text("new");
                    }
                    _ => {
                        them.select(place, place);
                        them.type_text("zz");
                    }
                }
            }
            if roll(2) == 0 {
                me.takes_all_of(&mut them);
            }
        }
        me.takes_all_of(&mut them);
        them.takes_all_of(&mut me);
        assert_eq!(me.texts(), them.texts(), "seed {seed}: the two converge");
        let whole = format!("beta. {SENTENCE}");
        assert!(
            me.texts().iter().any(|t| t.ends_with(&whole)),
            "seed {seed}: {:?}",
            me.texts()
        );
    }
}

/// What the caret's paragraphs read once a peer pressed Enter after `split` in `text`
/// and `X` was typed at a caret after `caret`, `below` standing under them.
fn split_and_type(text: &str, caret: &str, split: &str, below: &[&str]) -> Vec<String> {
    let mut blocks = vec![text];
    blocks.extend(below);
    let (mut me, mut them) = paragraphs(&blocks);
    me.put_caret_after(caret);
    them.put_caret_after(split);
    them.enter();
    me.takes_all_of(&mut them);
    me.type_text("X");
    let mut texts = me.texts();
    texts.truncate(2);
    texts
}

/// The projection writes the shorter half of a split anew, so the caret's character is
/// another one in the CRDT.
#[test]
fn a_caret_in_the_half_of_a_split_written_anew_stays_with_its_character() {
    const TEXT: &str = "one two three four";
    for below in [&[][..], &["last"][..]] {
        let split = |caret, at| split_and_type(TEXT, caret, at, below);
        // The tail is the shorter half.
        assert_eq!(split("four", "three"), ["one two three", " fourX"]);
        assert_eq!(split("fo", "three"), ["one two three", " foXur"]);
        assert_eq!(split("four", "fou"), ["one two three fou", "rX"]);
        assert_eq!(split("three", "three"), ["one two threeX", " four"]);
        assert_eq!(split("two", "three"), ["one twoX three", " four"]);
        // The head is.
        assert_eq!(split("one", "one two"), ["oneX two", " three four"]);
        assert_eq!(split("", "one"), ["Xone", " two three four"]);
        assert_eq!(split("o", "o"), ["oX", "ne two three four"]);
        assert_eq!(split("one", "one"), ["oneX", " two three four"]);
        assert_eq!(split("four", "one"), ["one", " two three fourX"]);
    }
}

#[test]
fn a_caret_after_an_emoji_that_moved_stays_after_it() {
    let texts = split_and_type("one two \u{1f600}\u{1f680} ab", "\u{1f680}", "two", &[]);
    assert_eq!(texts, ["one two", " \u{1f600}\u{1f680}X ab"]);
}

#[test]
fn a_caret_in_a_moved_half_stays_through_several_changes_in_one_update() {
    let (mut me, mut them) = paragraphs(&["first", "one two three four", "last"]);
    me.put_caret_after("four");
    them.type_after("one", " and");
    them.put_caret_after("three");
    them.enter();
    them.type_text("so");
    them.type_after("last", " of all");
    them.enter();
    them.type_text("more");
    them.type_after("first", "!");
    me.takes_all_of(&mut them);
    me.type_text("X");
    let want = [
        "first!",
        "one and two three",
        "so fourX",
        "last of all",
        "more",
    ];
    assert_eq!(me.texts(), want);
}

/// One paragraph, changed on both sides of the caret.
#[test]
fn a_caret_between_two_changes_of_its_paragraph_stays_between_them() {
    let (mut me, mut them) = paragraphs(&["one two three four"]);
    me.put_caret_after("two");
    them.type_after("one", "!");
    them.type_after("three", "!");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one! twoX three! four"]);
}

#[test]
fn a_caret_in_a_line_joined_to_the_one_above_goes_with_its_text() {
    for (line, caret) in [("the tail", "the ta"), ("ab", "a"), ("ab", "ab")] {
        let (mut me, mut them) = paragraphs(&["one two three", line, "last"]);
        me.put_caret_after(caret);
        let (start, _) = blocks(&them.state.doc)[1];
        them.edit(|tr| {
            tr.delete(start - 2, start).unwrap();
        });
        them.type_after("last", "!");
        me.takes_all_of(&mut them);
        me.type_text("X");
        let typed = format!("one two three{caret}X{}", &line[caret.len()..]);
        assert_eq!(me.texts(), [typed.as_str(), "last!"]);
    }
}

/// The two ends of a selection land in the two halves.
#[test]
fn a_selection_split_by_a_peer_keeps_both_its_ends() {
    for backwards in [false, true] {
        for text in ["one two three four", "one two three four five six seven"] {
            let (mut me, mut them) = paragraphs(&[text]);
            let ends = |peer: &Peer| {
                let (from, to) = (peer.after("two "), peer.after("fou"));
                if backwards { (to, from) } else { (from, to) }
            };
            let (anchor, head) = ends(&me);
            me.select(anchor, head);
            them.put_caret_after("three");
            them.enter();
            me.takes_all_of(&mut them);
            let now = &me.state.selection;
            assert_eq!((now.anchor().0, now.head().0), ends(&me), "{text}");
        }
    }
}

/// Text a peer deleted is not looked for in what it wrote elsewhere, however alike.
#[test]
fn a_caret_whose_character_was_deleted_stays_where_that_was() {
    let (mut me, mut them) = paragraphs(&["one two t", "last"]);
    me.put_caret_after("two t");
    let end = them.after("two t");
    them.edit(|tr| {
        tr.delete(end - 1, end).unwrap();
    });
    them.put_caret_after("two ");
    them.enter();
    them.type_text("the box is at");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one two X", "the box is at", "last"]);
}

/// Not at the end of all that changed: at the start of what followed the block.
#[test]
fn a_caret_whose_block_a_peer_deleted_among_other_changes_lands_where_it_was() {
    for (gone, want) in [
        (0, ["Xsecond", "third", "last!"]),
        (1, ["first", "Xthird", "last!"]),
    ] {
        let (mut me, mut them) = paragraphs(&["first", "second", "third", "last"]);
        let (start, text) = blocks(&me.state.doc)[gone].clone();
        me.select(start + 2, start + 2);
        them.edit(|tr| {
            tr.delete(start - 1, start + text.len() + 1).unwrap();
        });
        them.type_after("last", "!");
        me.takes_all_of(&mut them);
        me.type_text("X");
        assert_eq!(me.texts(), want);
    }
}

/// Every character of the document is another, so where the caret's is can be looked up:
/// a peer splits, joins, types and deletes at random, several times an update, and each
/// end of the selection stays beside its character wherever that is moved with some of
/// the text around it.
#[test]
fn an_end_stays_beside_its_character_through_random_changes() {
    let mut checked = 0;
    for seed in 1..=150u64 {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut roll = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        let mut next = 0x4E00u32;
        let mut fresh = |n: usize| -> String {
            (0..n)
                .map(|_| {
                    next += 1;
                    char::from_u32(next).unwrap()
                })
                .collect()
        };
        let texts: Vec<String> = (0..4).map(|_| fresh(14)).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let (mut me, mut them) = paragraphs(&texts);
        for round in 0..12 {
            let old = blocks(&me.state.doc);
            let mut place = || {
                let (start, text) = &old[roll(old.len())];
                start + roll(text.chars().count() + 1)
            };
            let (anchor, head) = (place(), place());
            let (anchor, head) = if round % 2 == 0 {
                (head, head)
            } else {
                (anchor, head)
            };
            me.select(anchor, head);
            for _ in 0..1 + roll(4) {
                let held = blocks(&them.state.doc);
                let at = roll(held.len());
                let (start, text) = held[at].clone();
                let len = text.chars().count();
                let place = start + roll(len + 1);
                match roll(4) {
                    0 => {
                        them.select(place, place);
                        them.enter();
                    }
                    1 if at > 0 => them.edit(|tr| {
                        tr.delete(start - 2, start).unwrap();
                    }),
                    2 if len > 0 => {
                        let from = start + roll(len);
                        let to = (from + 1 + roll(3)).min(start + len);
                        them.edit(|tr| {
                            tr.delete(from, to).unwrap();
                        });
                    }
                    _ => {
                        them.select(place, place);
                        them.type_text(&fresh(1 + roll(6)));
                    }
                }
            }
            me.takes_all_of(&mut them);
            assert_eq!(me.texts(), them.texts());
            let new = blocks(&me.state.doc);
            let now = (me.state.selection.anchor().0, me.state.selection.head().0);
            for (was, is, other) in [(anchor, now.0, head), (head, now.1, anchor)] {
                if let Some(want) = expected(&old, &new, was, was >= other) {
                    checked += 1;
                    // In a paragraph alone in changing, what is typed right at the start of
                    // a selection goes in it, as the text rule has it.
                    let before = expected(&old, &new, was, true);
                    if was < other && Some(is) == before {
                        continue;
                    }
                    assert_eq!(
                        is, want,
                        "seed {seed} round {round}: {was} of {old:?} in {new:?}"
                    );
                }
            }
        }
    }
    assert!(
        checked > 1500,
        "only {checked} ends had a place to be checked at"
    );
}

/// Where the end at `pos` of `old` is in `new`, every character being another: beside the
/// character before it (`after_its_char`) or after it. `None` when that one is gone, or
/// fewer than four of the characters on either side are still there in a row.
fn expected(
    old: &[(usize, String)],
    new: &[(usize, String)],
    pos: usize,
    after_its_char: bool,
) -> Option<usize> {
    let (start, text) = old.iter().rev().find(|b| b.0 <= pos)?;
    let text: Vec<char> = text.chars().collect();
    let offset = pos - start;
    let after_its_char = offset > 0 && (after_its_char || offset == text.len());
    let char = *text.get(offset - usize::from(after_its_char))?;
    let (start, now, at) = new.iter().find_map(|(start, now)| {
        let now: Vec<char> = now.chars().collect();
        let at = now.iter().position(|c| *c == char)? + usize::from(after_its_char);
        Some((start, now, at))
    })?;
    let before = text[..offset].iter().rev().zip(now[..at].iter().rev());
    let after = text[offset..].iter().zip(&now[at..]);
    let kept =
        before.take_while(|(a, b)| a == b).count() + after.take_while(|(a, b)| a == b).count();
    // The start of a text is held as such: what is typed there goes after the caret.
    (kept >= 4 && offset > 0).then_some(start + at)
}

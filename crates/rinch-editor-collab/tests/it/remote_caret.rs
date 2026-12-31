//! The caret keeps its place in the text when one update from a peer changes its
//! paragraph **and** adds, removes or splits another block.
//!
//! The text alone cannot tell where it belongs then (the changed blocks no longer pair up
//! by index), and the caret used to go to the end of all that changed, so the rest of the
//! sentence was typed into the peer's paragraph. Two exchanges a second apart are enough:
//! the peer types, presses Enter, types on, and all of it arrives at once.

mod added;
mod differential;
mod in_parts;
mod left_alone;
mod nothing_added;
mod out_of_order;
mod ranges;
mod splits_and_joins;
mod typed_meanwhile;

use std::rc::Rc;

use rinch_editor_collab::testing::{session_from_bytes_with_client_id, session_with_client_id};
use rinch_editor_collab::{CollabPlugin, CollabSession};
use rinch_editor_core::serialize::{node_to_html, slice_from_html};
use rinch_editor_core::{
    Attrs, EditorState, Fragment, Node, Plugin, Pos, Schema, Selection, Slice, Transaction,
    default_plugins,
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

/// Two editors of the document `html` reads as.
fn from_html(html: &str) -> (Peer, Peer) {
    pair(|s| {
        let content = slice_from_html(s, html).unwrap().content.clone();
        (0..content.child_count())
            .map(|i| content.child(i).clone())
            .collect()
    })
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
        // As the editor does, with the steps.
        let steps = tr.mapping().clone();
        let next = self.state.apply(tr);
        self.session
            .record_local_mapped(&self.schema, &self.state.doc, &next.doc, &steps)
            .expect("the edit projects");
        self.state = next;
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

    /// Delete `from..to` and leave the caret there.
    fn cut(&mut self, from: usize, to: usize) {
        self.edit(|tr| {
            tr.delete(from, to).unwrap();
            let caret = Selection::near(tr.doc(), Pos(from), 1);
            tr.set_selection(caret);
        });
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

/// `text` with a hard break for each `\n`.
fn lines(s: &Schema, text: &str) -> Slice {
    let mut nodes = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            nodes.push(
                s.create_node("hard_break", Attrs::new(), Fragment::empty())
                    .unwrap(),
            );
        }
        if !line.is_empty() {
            nodes.push(s.text(line).unwrap());
        }
    }
    Slice::new(Fragment::from_children(nodes), 0, 0)
}

/// `|` is a caret, `[` and `]` the ends of a selection. A peer types or deletes one of
/// several equal words, in a paragraph (#3965) and in a table cell, and lines (#4007).
#[test]
fn a_caret_and_a_selection_stay_with_their_own_copy_of_a_repeated_text() {
    let rows: [(&str, usize, usize, &str, &str); 11] = [
        // mine, where the peer edits, how much is deleted there, what is typed, mine after
        ("ha ha|", 0, 0, "ha ", "ha ha ha|"),
        ("ha ha|", 5, 0, " ha", "ha ha| ha"),
        ("ha| ha", 0, 0, "ha ", "ha ha| ha"),
        ("ha ha ha|", 0, 3, "", "ha ha|"),
        ("ha ha| ha", 0, 3, "", "ha| ha"),
        ("ha [ha]", 0, 0, "ha ", "ha ha [ha]"),
        ("[ha] ha", 5, 0, " ha", "[ha] ha ha"),
        ("ha [ha] ha", 0, 3, "", "[ha] ha"),
        ("ha|\nha", 0, 0, "ha\n", "ha\nha|\nha"),
        ("[ha]\nha", 0, 0, "ha\n", "ha\n[ha]\nha"),
        ("ha\nha|\nha", 0, 3, "", "ha|\nha"),
    ];
    let in_paragraph = ("<p>", "</p>");
    let in_cell = (
        "<table><tbody><tr><td><p>ha ha</p></td><td><p>",
        "</p></td></tr></tbody></table>",
    );
    for (mine, at, gone, typed, after) in rows {
        let text = mine.replace(['|', '[', ']'], "");
        let ends = |marked: &str| {
            let from = marked.find(['|', '[']).unwrap();
            let to = marked.find(']').map_or(from, |to| to - 1);
            (from + 1, to + 1)
        };
        for (backwards, (open, close)) in [false, true]
            .into_iter()
            .flat_map(|backwards| [(backwards, in_paragraph), (backwards, in_cell)])
        {
            let html = |text: &str| format!("{open}{}{close}", text.replace('\n', "<br>"));
            let (mut me, mut them) = from_html(&html(&text));
            let start = blocks(&me.state.doc).last().unwrap().0;
            // `ends` counts from a paragraph at the start of the document.
            let turned = |(from, to): (usize, usize)| {
                let (from, to) = (start - 1 + from, start - 1 + to);
                if backwards { (to, from) } else { (from, to) }
            };
            let (anchor, head) = turned(ends(mine));
            me.select(anchor, head);
            let typed = lines(&them.schema, typed);
            them.edit(|tr| {
                if gone > 0 {
                    tr.delete(start + at, start + at + gone).unwrap();
                }
                if typed.size() > 0 {
                    tr.replace(start + at, start + at, typed).unwrap();
                }
            });
            me.takes_all_of(&mut them);
            let (want, _) = from_html(&html(&after.replace(['|', '[', ']'], "")));
            assert_eq!(node_to_html(&me.state.doc), node_to_html(&want.state.doc));
            let now = &me.state.selection;
            let now = (now.anchor().0, now.head().0);
            let what = format!("{mine:?} -> {after:?}, {backwards}, {open}");
            assert_eq!(now, turned(ends(after)), "{what}");
        }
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

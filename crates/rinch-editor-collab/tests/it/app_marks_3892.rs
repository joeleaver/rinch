//! Marks of an app's own that may be on a text several times (#3892): two comments that
//! overlap. yrs keeps one value per attribute name, so each has a key of its own.

use std::rc::Rc;

use rinch_editor_collab::testing::{
    same_crdt, session_from_bytes_with_client_id, session_with_client_id,
};
use rinch_editor_collab::{CollabPlugin, CollabSession};
use rinch_editor_core::schema::{AttrSpec, MarkSpec};
use rinch_editor_core::{
    AttrValue, Attrs, EditorState, Fragment, Mark, Node, Plugin, Pos, Schema, Selection,
    Transaction, default_plugins,
};

/// The key of comment 1, as documents hold it. `mark_key.rs` says how it is made.
const KEY_OF_1: &str = "@mark:e6573fb86da67adfe7d1a26ff408f99e:comment";

fn schema_with(comment: rinch_editor_core::schema::MarkSpecBuilder) -> Rc<Schema> {
    let comment = comment.attr("id", AttrSpec::required()).build();
    Rc::new(
        Schema::starter_kit_builder()
            .mark("comment", comment)
            .build(),
    )
}

/// A comment may lie over another.
fn schema() -> Rc<Schema> {
    schema_with(MarkSpec::builder("comment"))
}

/// A text has one comment: what is written under the type's own name.
fn once() -> Rc<Schema> {
    schema_with(MarkSpec::builder("comment").excludes("comment"))
}

struct Peer {
    schema: Rc<Schema>,
    state: EditorState,
    session: CollabSession,
}

impl Peer {
    fn host(schema: &Rc<Schema>, texts: &[&str]) -> Peer {
        let paras = texts.iter().map(|text| {
            let text = schema.text(text).unwrap();
            schema
                .branch("paragraph", Fragment::from_node(text))
                .unwrap()
        });
        let doc = schema
            .branch("doc", Fragment::from_children(paras.collect()))
            .unwrap();
        let state = EditorState::create(schema.clone(), doc, plugins());
        let session = session_with_client_id(&state, 1).unwrap();
        Peer {
            schema: schema.clone(),
            state,
            session,
        }
    }

    fn join(schema: &Rc<Schema>, snapshot: &[u8], id: u64) -> Peer {
        let session = session_from_bytes_with_client_id(snapshot, id).unwrap();
        let doc = session.projected_doc(schema).unwrap();
        Peer {
            schema: schema.clone(),
            state: EditorState::create(schema.clone(), doc, plugins()),
            session,
        }
    }

    fn commit(&mut self, next: EditorState) {
        self.session
            .record_local_edit(&self.schema, &self.state.doc, &next.doc, &[])
            .expect("projects");
        self.state = next;
        // What the text now holds is what the model holds.
        assert_eq!(
            self.session.projected_doc(&self.schema).unwrap(),
            self.state.doc
        );
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction)) {
        let mut tr = self.state.tr();
        f(&mut tr);
        let next = self.state.apply(tr);
        self.commit(next);
    }

    fn type_at(&mut self, at: usize, s: &str) {
        self.edit(|tr| {
            tr.set_selection(Selection::cursor(Pos(at)));
            tr.insert_text(s).unwrap();
        });
    }

    fn comment(&mut self, from: usize, to: usize, id: &str) {
        let mark = self.mark(id);
        self.edit(|tr| {
            tr.add_mark(from, to, mark).unwrap();
        });
    }

    fn resolve(&mut self, from: usize, to: usize, id: &str) {
        let mark = self.mark(id);
        self.edit(|tr| {
            tr.remove_mark(from, to, mark).unwrap();
        });
    }

    fn mark(&self, id: &str) -> Mark {
        let attrs = Attrs::from_iter([("id", AttrValue::from(id))]);
        Mark::new(self.schema.mark_type("comment").unwrap().clone(), attrs)
    }

    fn receive(&mut self, delta: &[u8]) {
        if let Some(next) = self
            .session
            .integrate_incremental(&self.state, delta)
            .unwrap()
        {
            self.state = next;
        }
        assert_eq!(
            self.session.projected_doc(&self.schema).unwrap(),
            self.state.doc
        );
    }

    fn holds(&self, bytes: &str) -> bool {
        let all = self.session.snapshot();
        all.windows(bytes.len()).any(|w| w == bytes.as_bytes())
    }

    fn runs(&self) -> Vec<String> {
        runs(&self.state.doc)
    }
}

fn plugins() -> Vec<Rc<dyn Plugin>> {
    let mut p = default_plugins();
    p.push(Rc::new(CollabPlugin));
    p
}

/// Each run of text, then its comments: `lo[1 2]`.
fn runs(doc: &Node) -> Vec<String> {
    let mut out = Vec::new();
    for block in doc.content().children() {
        for run in block.content().children() {
            let ids: Vec<&str> = run
                .marks()
                .iter()
                .filter_map(|m| m.attrs.get_str("id"))
                .collect();
            let text = run.text().unwrap_or("?");
            out.push(match ids.is_empty() {
                true => text.to_string(),
                false => format!("{text}[{}]", ids.join(" ")),
            });
        }
    }
    out
}

/// Each peer takes what the other wrote since they last met.
fn sync(a: &mut Peer, b: &mut Peer) {
    let to_b = a.session.sync_diff(&b.session.state_vector()).unwrap();
    let to_a = b.session.sync_diff(&a.session.state_vector()).unwrap();
    b.receive(&to_b);
    a.receive(&to_a);
    assert_eq!(a.runs(), b.runs(), "converged");
}

fn commented_pair() -> (Peer, Peer) {
    let mut host = Peer::host(&schema(), &["hello world"]);
    host.comment(1, 6, "1");
    host.comment(4, 9, "2");
    let guest = Peer::join(&schema(), &host.session.snapshot(), 2);
    (host, guest)
}

#[test]
fn two_comments_that_overlap_reach_the_guest_and_survive_its_edits() {
    let (mut host, mut guest) = commented_pair();
    let both = ["hel[1]", "lo[1 2]", " wo[2]", "rld"];
    assert_eq!(host.runs(), both);
    assert_eq!(guest.runs(), both);
    assert!(host.holds(KEY_OF_1));

    guest.type_at(5, "X");
    guest.type_at(12, "Y");
    sync(&mut host, &mut guest);
    assert_eq!(host.runs(), ["hel[1]", "lXo[1 2]", " wo[2]", "rlYd"]);

    // One goes, and the other stays.
    guest.resolve(1, 7, "1");
    sync(&mut host, &mut guest);
    assert_eq!(host.runs(), ["hel", "lXo wo[2]", "rlYd"]);
}

#[test]
fn a_comment_removed_by_one_peer_does_not_return_with_the_others_typing() {
    let (mut host, mut guest) = commented_pair();
    host.resolve(1, 6, "1");
    guest.type_at(5, "X");
    guest.type_at(3, "Y");
    sync(&mut host, &mut guest);
    assert_eq!(host.runs(), ["heYl", "lXo wo[2]", "rld"]);
}

#[test]
fn comments_both_peers_make_at_once_are_both_kept() {
    let mut host = Peer::host(&schema(), &["hello world"]);
    let mut guest = Peer::join(&schema(), &host.session.snapshot(), 2);
    host.comment(1, 6, "1");
    guest.comment(4, 9, "2");
    sync(&mut host, &mut guest);
    assert_eq!(host.runs(), ["hel[1]", "lo[1 2]", " wo[2]", "rld"]);
}

#[test]
fn comments_live_through_undo_a_split_and_a_join() {
    let (mut host, mut guest) = commented_pair();
    let before = host.runs();
    host.resolve(1, 6, "1");
    sync(&mut host, &mut guest);
    let undone = host.state.run("undo").unwrap();
    host.commit(undone);
    sync(&mut host, &mut guest);
    assert_eq!(guest.runs(), before);

    guest.edit(|tr| {
        tr.split(5, 1, None).unwrap();
    });
    sync(&mut host, &mut guest);
    assert_eq!(host.runs(), ["hel[1]", "l[1 2]", "o[1 2]", " wo[2]", "rld"]);
    host.edit(|tr| {
        tr.delete(5, 7).unwrap();
    });
    sync(&mut host, &mut guest);
    assert_eq!(guest.runs(), before);
}

/// Text typed at the end of a comment that takes in no typed text stays out of it, and
/// stays in one that goes on.
#[test]
fn typing_at_the_end_of_a_comment_that_is_not_inclusive() {
    let s = schema_with(MarkSpec::builder("comment").inclusive(false));
    let mut host = Peer::host(&s, &["hello world"]);
    host.comment(1, 6, "1");
    host.comment(4, 9, "2");
    let mut guest = Peer::join(&s, &host.session.snapshot(), 2);
    guest.type_at(6, "X");
    guest.type_at(10, "Y");
    sync(&mut host, &mut guest);
    assert_eq!(host.runs(), ["hel[1]", "lo[1 2]", "X wo[2]", "Yrld"]);
}

/// A document in which comments are under their type's name (written before the keys, or
/// by an app that then let comments overlap) opens, and is not written anew by typing: a
/// peer's removal at the same time holds.
#[test]
fn a_comment_under_its_plain_name_still_opens_and_is_left_alone() {
    let mut old = Peer::host(&once(), &["hello world"]);
    old.comment(1, 6, "1");
    assert!(!old.holds("@mark:"));
    let mut new = Peer::join(&schema(), &old.session.snapshot(), 2);
    assert_eq!(new.runs(), ["hello[1]", " world"]);

    new.type_at(3, "X");
    new.type_at(7, "Y");
    assert!(!new.holds("@mark:"));
    old.resolve(1, 6, "1");
    sync(&mut old, &mut new);
    assert_eq!(new.runs(), ["heXlloY world"]);
}

#[test]
fn a_second_comment_over_one_under_its_plain_name() {
    let mut old = Peer::host(&once(), &["hello world"]);
    old.comment(1, 6, "1");
    let mut new = Peer::join(&schema(), &old.session.snapshot(), 2);
    new.comment(4, 9, "2");
    let both = ["hel[1]", "lo[1 2]", " wo[2]", "rld"];
    assert_eq!(new.runs(), both);

    // A peer whose own schema has one comment on a text keeps what it was sent.
    sync(&mut old, &mut new);
    assert_eq!(old.runs(), both);
    old.type_at(5, "X");
    sync(&mut old, &mut new);
    assert_eq!(new.runs(), ["hel[1]", "lXo[1 2]", " wo[2]", "rld"]);

    // Both ways of writing one mark are one mark, and go together.
    new.resolve(1, 13, "1");
    sync(&mut old, &mut new);
    assert_eq!(old.runs(), ["hel", "lXo wo[2]", "rld"]);
}

/// A peer that does not know the mark stops, and says which mark it is. It never writes,
/// so it takes nothing away.
#[test]
fn a_peer_without_the_mark_refuses_the_document() {
    let (host, _) = commented_pair();
    let plain = Schema::starter_kit();
    let session = CollabSession::from_bytes(&host.session.snapshot()).unwrap();
    let error = session.projected_doc(&plain).unwrap_err().to_string();
    assert!(error.contains("unknown mark type `comment`"), "{error}");
}

/// What a document without such marks is stored as, to the byte: written by the build
/// from before the keys (9ee627e92) for these same edits.
#[test]
fn a_document_without_such_marks_is_stored_as_before() {
    let mut host = Peer::host(&once(), &["hello world", "next"]);
    host.comment(1, 6, "1");
    let mark =
        |name: &str, attrs: Attrs| Mark::new(host.schema.mark_type(name).unwrap().clone(), attrs);
    let marks = [
        mark("bold", Attrs::new()),
        mark(
            "text_color",
            Attrs::new().with("color", AttrValue::from("red")),
        ),
        mark(
            "link",
            Attrs::new().with("href", AttrValue::from("https://a.b")),
        ),
    ];
    for (i, m) in marks.into_iter().enumerate() {
        host.edit(|tr| {
            tr.add_mark(3 + i, 8 + i, m).unwrap();
        });
    }
    host.type_at(4, "X");
    host.resolve(1, 3, "1");
    let hex: String = host
        .session
        .snapshot()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let was: Vec<u8> = (0..BEFORE.len() / 2)
        .map(|i| u8::from_str_radix(&BEFORE[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    assert!(same_crdt(&was, &host.session.snapshot()), "{hex}");
}

const BEFORE: &str = "\
    011d01002801046d65746106666f726d617401771972696e63682d656469746f722d636f6c6c61622f797273\
    2d31070107636f6e74656e740128000101047479706501770970617261677261706827000101056174747273\
    012700010104746578740204000104026865840106016c840107016c840108016f84010902207784010b016f\
    84010c017284010d026c64870101012800011004747970650177097061726167726170682700011005617474\
    7273012700011004746578740204000113046e65787441010501c10109010a01c60106010704626f6c640474\
    727565c6010b010c04626f6c64046e756c6cc6010701080a746578745f636f6c6f720f7b22636f6c6f72223a\
    22726564227dc6010c010d0a746578745f636f6c6f72046e756c6cc601080109046c696e6b167b2268726566\
    223a2268747470733a2f2f612e62227dc6010d010e046c696e6b046e756c6cc40107011c0158c60106011a07\
    636f6d6d656e740a7b226964223a2231227dc60119010a07636f6d6d656e74046e756c6c0101011802";

/// Two peers make, resolve and type over comments at random, apart for a few edits at a
/// time. Each peer's model stays what its text holds (`commit`, `receive`), and they
/// always meet.
#[test]
fn random_comments_converge() {
    for seed in 0..60u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        // Every third pair begins with a comment under its plain name.
        let mut a = if seed % 3 == 0 {
            let mut old = Peer::host(&once(), &["hello world", "again"]);
            old.comment(2, 9, "1");
            Peer::join(&schema(), &old.session.snapshot(), 3)
        } else {
            Peer::host(&schema(), &["hello world", "again"])
        };
        let mut b = Peer::join(&schema(), &a.session.snapshot(), 2);
        for _ in 0..12 {
            for peer in [&mut a, &mut b] {
                for _ in 0..below(4) {
                    let len = peer.state.doc.child(0).content().size();
                    let (x, y) = (1 + below(len + 1), 1 + below(len + 1));
                    let (from, to) = (x.min(y), x.max(y));
                    let id = ["1", "2", "3"][below(3)];
                    match below(5) {
                        0 | 1 if from < to => peer.comment(from, to, id),
                        2 if from < to => peer.resolve(from, to, id),
                        3 if from < to && len > 6 => peer.edit(|tr| {
                            tr.delete(from, to.min(from + 2)).unwrap();
                        }),
                        _ => peer.type_at(from, "z"),
                    }
                }
            }
            sync(&mut a, &mut b);
        }
    }
}

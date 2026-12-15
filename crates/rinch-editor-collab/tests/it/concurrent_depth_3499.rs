//! Concurrent edits at the depth limit merge within it (#3499).
//!
//! Each replica refuses a step that would nest past `serialize::MAX_DEPTH`
//! (#3484), and the collaboration read refuses a shared document past it
//! (#3475). The worry was that two wraps, each within the limit on its own
//! replica, merge past it: peer A wraps the deepest paragraph while peer B
//! wraps an outer quote.
//!
//! They cannot, by the projection's shape. A node is a yrs map in its
//! parent's `content` array, and yrs never moves an item: its parent is fixed
//! when it is created, so how deep it sits in the shared document is how deep
//! it sat in the replica that created it, on every replica and after every
//! merge. A wrap cannot slide a container between existing maps. It writes
//! new maps, and may reuse old maps of the same type in place, each taking a
//! role a level further up (`write_child_diff` pairs changed children), but
//! no map changes depth: in the first case below every old quote map is
//! reused, and A's wrap survives beside B's new copy, as deep as A made it.
//! The local bound is therefore the merged bound: only a peer that writes
//! past the limit itself (by hand, or a build without #3484) can put the
//! shared document past it, and the read's refusal is for that peer.
//!
//! These merge every shape of deepening against another at the limit, both
//! ways round and with the client ids swapped (they break yrs's ties), and
//! require each merge to integrate, converge, stay within the limit and be
//! joinable from a snapshot.

use std::rc::Rc;

use rinch_editor_collab::testing::{session_from_bytes_with_client_id, session_with_client_id};
use rinch_editor_collab::{CollabPlugin, CollabSession};
use rinch_editor_core::serialize::MAX_DEPTH;
use rinch_editor_core::{
    EditorState, Fragment, Node, Plugin, Pos, Schema, Selection, default_plugins,
};

fn plugins() -> Vec<Rc<dyn Plugin>> {
    let mut p = default_plugins();
    p.push(Rc::new(CollabPlugin));
    p
}

fn para(s: &Schema, text: &str) -> Node {
    s.branch("paragraph", Fragment::from_node(s.text(text).unwrap()))
        .unwrap()
}

fn branch(s: &Schema, type_name: &str, children: Vec<Node>) -> Node {
    s.branch(type_name, Fragment::from_children(children))
        .unwrap()
}

/// `children` inside `levels` nested quotes.
fn quoted(s: &Schema, levels: usize, children: Vec<Node>) -> Node {
    let mut node = branch(s, "blockquote", children);
    for _ in 1..levels {
        node = branch(s, "blockquote", vec![node]);
    }
    node
}

/// How many containers below the document its deepest textblock is in.
fn depth(doc: &Node) -> usize {
    fn below(n: &Node) -> usize {
        if n.is_textblock() || n.is_leaf() {
            return 0;
        }
        1 + (0..n.child_count())
            .map(|i| below(n.child(i)))
            .max()
            .unwrap_or(0)
    }
    below(doc) - 1
}

/// The model position of the first char of `needle`.
fn pos_of(doc: &Node, needle: &str) -> usize {
    fn walk(node: &Node, start: usize, needle: &str) -> Option<usize> {
        let mut at = start;
        for i in 0..node.child_count() {
            let child = node.child(i);
            if let Some(text) = child.text() {
                if let Some(byte) = text.find(needle) {
                    return Some(at + text[..byte].chars().count());
                }
            } else if let Some(found) = walk(child, at + 1, needle) {
                return Some(found);
            }
            at += child.node_size();
        }
        None
    }
    walk(doc, 0, needle).unwrap_or_else(|| panic!("`{needle}` is not in the document"))
}

struct Peer {
    schema: Rc<Schema>,
    state: EditorState,
    session: CollabSession,
}

impl Peer {
    /// Select from the start of `from` to the end of `to` and run `command`.
    fn run(&mut self, from: &str, to: &str, command: &str) {
        let doc = &self.state.doc;
        let (anchor, head) = (pos_of(doc, from), pos_of(doc, to) + to.chars().count());
        let mut tr = self.state.tr();
        tr.set_selection(Selection::text(Pos(anchor), Pos(head)));
        let next = self
            .state
            .apply(tr)
            .run(command)
            .unwrap_or_else(|| panic!("`{command}` runs over {from:?}..{to:?}"));
        self.session
            .record_local(&self.schema, &self.state.doc, &next.doc)
            .expect("the edit projects");
        self.state = next;
    }

    fn receive(&mut self, delta: &[u8]) {
        if let Some(next) = self
            .session
            .integrate_incremental(&self.state, delta)
            .expect("the merge integrates, and does not poison the session")
        {
            self.state = next;
        }
        let projected = self.session.projected_doc(&self.schema).unwrap();
        assert_eq!(self.state.doc, projected, "model ≡ project(model)");
    }
}

/// An edit: the selection's start and end text, and the command run over it.
type Edit = (&'static str, &'static str, &'static str);

/// Make `a` and `b` concurrently on two replicas of `doc` (`a` reaching the
/// limit), then merge them and check the result, for both client-id orders.
fn merge_at_the_limit(doc: impl Fn(&Schema) -> Node, a: Edit, b: Edit) {
    for (ida, idb) in [(11u64, 22u64), (22, 11)] {
        let schema = Rc::new(Schema::starter_kit());
        let state = EditorState::create(schema.clone(), doc(&schema), plugins());
        let mut pa = Peer {
            schema: schema.clone(),
            session: session_with_client_id(&state, ida).unwrap(),
            state,
        };
        let joined = session_from_bytes_with_client_id(&pa.session.snapshot(), idb).unwrap();
        let mut pb = Peer {
            schema: schema.clone(),
            state: EditorState::create(
                schema.clone(),
                joined.projected_doc(&schema).unwrap(),
                plugins(),
            ),
            session: joined,
        };
        let _ = pa.session.save_incremental().unwrap();

        let before = depth(&pa.state.doc);
        pa.run(a.0, a.1, a.2);
        pb.run(b.0, b.1, b.2);
        // Positive controls: each edit deepens its replica, and A's reaches
        // the limit there.
        assert_eq!(depth(&pa.state.doc), MAX_DEPTH, "{a:?} reaches the limit");
        assert!(depth(&pb.state.doc) > before, "{b:?} deepens its replica");

        let da = pa.session.save_incremental().unwrap();
        let db = pb.session.save_incremental().unwrap();
        pb.receive(&da);
        pa.receive(&db);
        assert_eq!(pa.state.doc, pb.state.doc, "the peers converge");
        let merged = depth(&pa.state.doc);
        assert!(
            merged <= MAX_DEPTH,
            "{a:?} and {b:?} merged {merged} containers deep"
        );
        // And the merged document stays loadable: a new peer joins from it.
        let joiner = session_from_bytes_with_client_id(&pa.session.snapshot(), 33)
            .expect("a peer joins the merged document");
        assert_eq!(joiner.projected_doc(&schema).unwrap(), pa.state.doc);
    }
}

const WRAP: &str = "wrapInBlockquote";

/// The issue's case: A wraps the deepest paragraph while B wraps the quote
/// around it, together with a block beside it.
#[test]
fn wrapping_the_deepest_block_and_an_outer_quote_at_once() {
    let doc = |s: &Schema| {
        branch(
            s,
            "doc",
            vec![
                quoted(s, MAX_DEPTH - 1, vec![para(s, "deep")]),
                para(s, "top"),
            ],
        )
    };
    merge_at_the_limit(doc, ("deep", "deep", WRAP), ("deep", "top", WRAP));
    merge_at_the_limit(doc, ("deep", "top", WRAP), ("deep", "deep", WRAP));
}

/// A wraps the deepest paragraph while B wraps it with its sibling, one
/// level up the same path.
#[test]
fn wrapping_a_block_and_a_range_around_it_at_once() {
    let doc = |s: &Schema| {
        branch(
            s,
            "doc",
            vec![quoted(
                s,
                MAX_DEPTH - 1,
                vec![para(s, "deep"), para(s, "side")],
            )],
        )
    };
    merge_at_the_limit(doc, ("deep", "deep", WRAP), ("deep", "side", WRAP));
    merge_at_the_limit(doc, ("deep", "deep", WRAP), ("deep", "deep", WRAP));
}

/// A sinks a list item (two levels: a list and an item) while B wraps the
/// list, with the paragraph above it, in a quote; and both sink it.
#[test]
fn sinking_a_list_item_and_wrapping_its_list_at_once() {
    let doc = |s: &Schema| {
        let item = |t: &str| branch(s, "list_item", vec![para(s, t)]);
        let list = branch(s, "bullet_list", vec![item("one"), item("two")]);
        let deepest = vec![para(s, "intro"), list];
        branch(s, "doc", vec![quoted(s, MAX_DEPTH - 4, deepest)])
    };
    let sink = ("two", "two", "sinkListItem");
    merge_at_the_limit(doc, sink, ("intro", "two", WRAP));
    merge_at_the_limit(doc, sink, sink);
}

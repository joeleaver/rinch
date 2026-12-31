//! Issue #3988: a shared document with content its schema forbids, which a stored one
//! can bring in. Every peer has the same document, whatever the schema says of it: a
//! local step may be refused, a peer's change never is.

use std::rc::Rc;

use rinch_editor_collab::testing::session_with_client_id;
use rinch_editor_core::schema::AttrSpec;
use rinch_editor_core::{
    AttrValue, Attrs, EditorState, Fragment, Node, NodeSpec, Pos, Schema, Selection, Slice,
};

use crate::support::peer::{Peer, Rng, doc_of, para, plugins, schema, text_pos};

fn branch(s: &Schema, name: &str, inside: Vec<Node>) -> Node {
    s.branch(name, Fragment::from_children(inside)).unwrap()
}

fn cut(peer: &mut Peer, from: usize, to: usize) {
    peer.local(|tr| {
        tr.replace(from, to, Slice::empty()).unwrap();
    });
}

/// `undo` or `redo`, if there is something the document lets it do.
fn history(peer: &mut Peer, name: &str) {
    if let Some(next) = peer.state.run(name) {
        peer.commit(next);
    }
}

/// Each peer gets what the other did, both made without the other's.
fn exchange(a: &mut Peer, b: &mut Peer, what: &str) {
    let (from_a, from_b) = (a.send(), b.send());
    a.receive(&from_b);
    b.receive(&from_a);
    assert_eq!(a.state.doc, b.state.doc, "{what}");
}

/// #3988: a stored picture in a code block has moved out before the host shares it, so
/// every peer has it at one place. (A shared document that holds one there, from an older
/// host, reads without it on every peer, as a merged one does above.) A schema with no
/// place for it is not shared: the peers would not see it, and the host would lose it.
#[test]
fn a_picture_in_an_old_code_block_is_shared_beside_it() {
    let s = schema();
    let image = |s: &Schema| {
        let attrs = Attrs::new().with("src", AttrValue::from("a.png"));
        s.create_node("image", attrs, Fragment::empty()).unwrap()
    };
    let code = |s: &Schema| {
        let inside = vec![s.text("a").unwrap(), image(s), s.text("b").unwrap()];
        s.branch("code_block", Fragment::from_children(inside))
            .unwrap()
    };
    let mut host = Peer::host(&s, vec![code(&s)], 11);
    host.assert_model_is_projection("once loaded");
    let mut guest = host.join(22);
    let _ = host.send();
    assert_eq!(host.state.doc, guest.state.doc);
    assert_eq!(host.state.doc.child(1).child(0).type_name(), "image");
    assert!(guest.send().is_empty(), "a join writes nothing");
    guest.type_at(2, "X");
    host.receive(&guest.send());
    host.type_at(2, "Y");
    guest.receive(&host.send());
    assert_eq!(host.state.doc, guest.state.doc);
    assert_eq!(host.state.doc.child_count(), 3);

    let node = |name: &str, content: &str| NodeSpec::builder(name).content(content);
    let only_code = Schema::builder()
        .node("doc", node("doc", "code_block+").build())
        .node("code_block", node("code_block", "text*").code(true).build())
        .node("text", NodeSpec::builder("text").inline().build())
        .node(
            "image",
            NodeSpec::builder("image")
                .inline()
                .attr("src", AttrSpec::required())
                .build(),
        )
        .build();
    let only_code = Rc::new(only_code);
    let doc = doc_of(&only_code, vec![code(&only_code)]);
    let state = EditorState::create(only_code, doc.clone(), plugins());
    assert_eq!(state.doc, doc);
    assert!(session_with_client_id(&state, 11).is_err());
}

/// #3988: a block its parent does not take is shared as it is. Edits beside it, its
/// removal and the undo of that reach the other peer, whichever side makes them.
#[test]
fn a_block_in_the_wrong_parent_is_shared_and_edited_as_it_is() {
    let s = schema();
    let branch = |name: &str, inside| s.branch(name, Fragment::from_children(inside)).unwrap();
    let heading = branch("heading", vec![s.text("hd").unwrap()]);
    let stray = branch("list_item", vec![heading]);
    let quote = branch("blockquote", vec![stray.clone(), para(&s, "q")]);
    let mut host = Peer::host(&s, vec![para(&s, "a"), stray.clone(), quote], 11);
    let mut guest = host.join(22);
    let _ = host.send();
    assert_eq!(host.state.doc.child(1), &stray);
    assert_eq!(host.state.doc, guest.state.doc);
    let start = host.state.doc.clone();
    for turn in 0..2 {
        let (me, peer) = match turn {
            0 => (&mut host, &mut guest),
            _ => (&mut guest, &mut host),
        };
        for (from, to) in [(3, 9), (10, 16), (3, 20)] {
            me.local(|tr| {
                tr.replace(from, to, Slice::empty()).unwrap();
            });
            peer.receive(&me.send());
            assert_eq!(me.state.doc, peer.state.doc, "{from}..{to} cut");
            me.run(1, "undo");
            peer.receive(&me.send());
            assert_eq!(me.state.doc, start, "{from}..{to} back");
            assert_eq!(peer.state.doc, start, "{from}..{to} back at the peer");
        }
        me.type_at(6, "X");
        peer.receive(&me.send());
        assert_eq!(me.state.doc, peer.state.doc);
        me.run(1, "undo");
        peer.receive(&me.send());
        assert_eq!(peer.state.doc, start);
    }
}

/// The last block the document takes goes, and what it does not take is all there is:
/// one more thing wrong with it, which the other peer has to take over all the same.
#[test]
fn a_document_left_with_forbidden_blocks_only_is_the_same_on_both_sides() {
    let s = schema();
    let stray = || branch(&s, "list_item", vec![para(&s, "x")]);
    for ids in [(11, 22), (22, 11)] {
        // Everything replaced, and put back.
        let mut a = Peer::host(&s, vec![stray()], ids.0);
        let mut b = a.join(ids.1);
        let _ = a.send();
        let start = a.state.doc.clone();
        a.local(|tr| {
            let new = Slice::new(Fragment::from_node(para(&s, "new")), 0, 0);
            tr.replace(0, start.content_size(), new).unwrap();
        });
        let replaced = a.state.doc.clone();
        exchange(&mut a, &mut b, "replaced");
        for _ in 0..2 {
            a.run(1, "undo");
            exchange(&mut a, &mut b, "undone");
            assert_eq!(b.state.doc, start);
            a.run(1, "redo");
            exchange(&mut a, &mut b, "redone");
            assert_eq!(b.state.doc, replaced);
        }
        a.run(1, "undo");
        exchange(&mut a, &mut b, "undone");
        a.type_at(2, "A");
        b.type_at(3, "B");
        exchange(&mut a, &mut b, "typed after");
        assert_eq!(a.state.doc.child(0).child(0), &para(&s, "AxB"));

        // The two allowed blocks deleted at the same time, one by each.
        let mut a = Peer::host(&s, vec![para(&s, "1"), stray(), para(&s, "2")], ids.0);
        let mut b = a.join(ids.1);
        let _ = a.send();
        let start = a.state.doc.clone();
        cut(&mut a, 0, 3);
        cut(&mut b, 8, 11);
        exchange(&mut a, &mut b, "both deleted");
        assert_eq!(a.state.doc, doc_of(&s, vec![stray()]));
        a.type_at(2, "A");
        b.type_at(3, "B");
        exchange(&mut a, &mut b, "typed after");
        for _ in 0..2 {
            history(&mut a, "undo");
            history(&mut b, "undo");
            exchange(&mut a, &mut b, "both undone");
        }
        assert_eq!(a.state.doc, start);
        for _ in 0..2 {
            history(&mut a, "redo");
            history(&mut b, "redo");
            exchange(&mut a, &mut b, "both redone");
        }
    }
}

/// A list emptied of its last child is nothing a shared document can hold, so the
/// deletion is refused here too, not only at the projection, which would keep the
/// peers on the document before it.
#[test]
fn the_last_forbidden_child_is_not_deleted_from_its_parent() {
    let s = schema();
    let list = branch(&s, "bullet_list", vec![para(&s, "x")]);
    let mut a = Peer::host(&s, vec![list, para(&s, "y")], 11);
    let mut b = a.join(22);
    let _ = a.send();
    let mut tr = a.state.tr();
    assert!(tr.replace(1, 4, Slice::empty()).is_err());
    cut(&mut a, 0, 5);
    exchange(&mut a, &mut b, "the list whole");
    a.run(1, "undo");
    exchange(&mut a, &mut b, "and back");
}

/// One random edit: typing, Enter, a node cut out or replaced, a wrap, undo, redo.
fn random_edit(rng: &mut Rng, peer: &mut Peer) {
    let st = &peer.state;
    let mut tr = st.tr();
    let mut nodes = Vec::new();
    st.doc
        .nodes_between(0, st.doc.content_size(), &mut |n, pos, _| {
            if !n.is_text() {
                nodes.push((pos, pos + n.node_size()));
            }
            true
        });
    let (from, to) = nodes[rng.below(nodes.len())];
    let caret = text_pos(rng, &st.doc);
    let next = match (rng.below(10), caret) {
        (0..=1, _) => st.run("undo"),
        (2, _) => st.run("redo"),
        (3..=4, _) => {
            let cut = tr.replace(from, to, Slice::empty()).is_ok();
            cut.then(|| st.apply(tr))
        }
        (5, _) => {
            let new = Slice::new(Fragment::from_node(para(&peer.schema, "n")), 0, 0);
            let replaced = tr.replace(from, to, new).is_ok();
            replaced.then(|| st.apply(tr))
        }
        (_, None) => None,
        (kind, Some(at)) => {
            tr.set_selection(Selection::cursor(Pos(at)));
            match kind {
                6 => st.apply(tr).run("splitBlock"),
                7 => st.apply(tr).run("wrapInBlockquote"),
                _ => {
                    let letter = char::from(b'a' + rng.below(26) as u8);
                    tr.insert_text(&letter.to_string()).unwrap();
                    Some(st.apply(tr))
                }
            }
        }
    };
    if let Some(next) = next {
        peer.commit(next);
    }
}

#[test]
fn random_edits_of_a_forbidden_document_converge() {
    let s = schema();
    let item = |x: &str| branch(&s, "list_item", vec![para(&s, x)]);
    let heading = || branch(&s, "heading", vec![s.text("hd").unwrap()]);
    let list = |inside| branch(&s, "bullet_list", inside);
    let starts = [
        vec![item("ab")],
        vec![para(&s, "a"), item("bc"), para(&s, "d")],
        vec![list(vec![para(&s, "ab"), item("c")]), item("d")],
        vec![list(vec![para(&s, "ab")]), para(&s, "e")],
        vec![branch(&s, "list_item", vec![heading()]), item("x")],
        vec![branch(&s, "blockquote", vec![item("ab"), item("c")])],
    ];
    for (which, start) in starts.iter().enumerate() {
        for seed in 1..=20u64 {
            let mut rng = Rng(seed * 7919 + which as u64);
            let (one, two) = [(11, 22), (22, 11)][rng.below(2)];
            let mut a = Peer::host(&s, start.clone(), one);
            let mut b = a.join(two);
            let _ = a.send();
            for round in 0..15 {
                for _ in 0..rng.below(4) {
                    random_edit(&mut rng, &mut a);
                }
                for _ in 0..rng.below(4) {
                    random_edit(&mut rng, &mut b);
                }
                let what = format!("document {which}, seed {seed}, round {round}");
                exchange(&mut a, &mut b, &what);
            }
        }
    }
}

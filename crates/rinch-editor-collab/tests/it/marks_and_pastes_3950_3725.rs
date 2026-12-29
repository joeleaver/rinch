//! A mark that takes the place of another (#3950) and a paste out of a table
//! cell (#3725, #3726) leave the shared document what the local one is,
//! through undo and redo, and for the other peer.
use rinch_editor_collab::testing::{session_from_bytes_with_client_id, session_with_client_id};
use rinch_editor_collab::{CollabPlugin, CollabSession};
use rinch_editor_core::serialize::{node_to_html, slice_from_html, slice_from_pasted_html};
use rinch_editor_core::{
    AttrValue, Attrs, EditorState, Mark, Plugin, Pos, Schema, Selection, Transaction,
    default_plugins,
};
use std::rc::Rc;

struct Peer {
    schema: Rc<Schema>,
    state: EditorState,
    session: CollabSession,
}

fn plugins() -> Vec<Rc<dyn Plugin>> {
    let mut p = default_plugins();
    p.push(Rc::new(CollabPlugin));
    p
}

impl Peer {
    fn host(html: &str) -> Peer {
        let schema = Rc::new(Schema::starter_kit());
        let doc = schema
            .branch("doc", slice_from_html(&schema, html).unwrap().content)
            .unwrap();
        let state = EditorState::create(schema.clone(), doc, plugins());
        let session = session_with_client_id(&state, 1).unwrap();
        Peer {
            schema,
            state,
            session,
        }
    }

    fn guest(&self) -> Peer {
        let schema = Rc::new(Schema::starter_kit());
        let session = session_from_bytes_with_client_id(&self.session.snapshot(), 2).unwrap();
        let doc = session.projected_doc(&schema).unwrap();
        Peer {
            state: EditorState::create(schema.clone(), doc, plugins()),
            schema,
            session,
        }
    }

    /// `next` is the document now, and the shared one is it.
    fn commit(&mut self, next: EditorState) {
        self.session
            .record_local_edit(&self.schema, &self.state.doc, &next.doc, &[])
            .expect("projects");
        self.state = next;
        self.agrees();
    }

    fn agrees(&self) {
        let shared = self.session.projected_doc(&self.schema).unwrap();
        assert_eq!(shared, self.state.doc);
    }

    fn edit(&mut self, f: impl FnOnce(&Schema, &mut Transaction)) {
        let mut tr = self.state.tr();
        f(&self.schema, &mut tr);
        let next = self.state.apply(tr);
        self.commit(next);
    }

    fn run(&mut self, command: &str) {
        let next = self.state.run(command).expect("the command applies");
        self.commit(next);
    }

    fn mark(&mut self, from: usize, to: usize, name: &str, value: &str) {
        self.edit(|s, tr| {
            tr.add_mark(from, to, mark(s, name, value)).unwrap();
        });
    }

    fn html(&self) -> String {
        node_to_html(&self.state.doc)
    }
}

fn mark(s: &Schema, name: &str, value: &str) -> Mark {
    let attr = match name {
        "link" => "href",
        "highlight" | "text_color" => "color",
        _ => return Mark::simple(s.mark_type(name).unwrap().clone()),
    };
    let mt = s.mark_type(name).unwrap().clone();
    let given = Attrs::from_iter([(attr, AttrValue::from(value))]);
    let attrs = mt.compute_attrs(&given).unwrap();
    Mark::new(mt, attrs)
}

/// Each takes what the other wrote.
fn sync(a: &mut Peer, b: &mut Peer) {
    let to_b = a.session.sync_diff(&b.session.state_vector()).unwrap();
    let to_a = b.session.sync_diff(&a.session.state_vector()).unwrap();
    for (peer, delta) in [(&mut *b, to_b), (&mut *a, to_a)] {
        if let Some(next) = peer
            .session
            .integrate_incremental(&peer.state, &delta)
            .unwrap()
        {
            peer.state = next;
        }
        peer.agrees();
    }
    assert_eq!(a.html(), b.html(), "converged");
}

/// #3950: every pair of a mark and one that takes its place, over a part of
/// it, all of it and past its end.
#[test]
fn a_mark_in_place_of_another_is_one_in_both_documents() {
    for (first, second) in [
        (("link", "https://a.x/"), ("link", "https://b.x/")),
        (("highlight", "red"), ("highlight", "blue")),
        (("text_color", "#ff0000"), ("text_color", "#0000ff")),
        (("bold", ""), ("code", "")),
        (("link", "https://a.x/"), ("code", "")),
        (("subscript", ""), ("superscript", "")),
        (("superscript", ""), ("subscript", "")),
    ] {
        for (from, to) in [(3, 4), (2, 5), (4, 7), (1, 7)] {
            let mut host = Peer::host("<p>abcdef</p>");
            host.mark(2, 5, first.0, first.1);
            let mut guest = host.guest();
            let before = host.html();
            host.mark(from, to, second.0, second.1);
            let after = host.html();
            host.state
                .doc
                .child(0)
                .content()
                .children()
                .iter()
                .for_each(|run| {
                    assert!(run.marks().len() <= 1, "{after}");
                });
            sync(&mut host, &mut guest);
            assert_eq!(guest.html(), after);
            host.run("undo");
            assert_eq!(host.html(), before);
            sync(&mut host, &mut guest);
            host.run("redo");
            assert_eq!(host.html(), after);
            sync(&mut host, &mut guest);
        }
    }
}

/// Two peers put a link over one link at the same time, and one takes its
/// own back: each holds one link on a text throughout.
#[test]
fn two_peers_link_over_one_link() {
    let mut host = Peer::host("<p>abcdef</p>");
    host.mark(1, 7, "link", "https://a.x/");
    let mut guest = host.guest();
    host.mark(1, 5, "link", "https://b.x/");
    guest.mark(3, 7, "link", "https://c.x/");
    sync(&mut host, &mut guest);
    host.run("undo");
    sync(&mut host, &mut guest);
    guest.run("undo");
    sync(&mut host, &mut guest);
    for run in host.state.doc.child(0).content().children() {
        assert_eq!(run.marks().len(), 1, "{}", host.html());
    }
}

/// #3725, #3726: pastes out of a cell, by each of the fits they take.
#[test]
fn a_paste_out_of_a_cell_is_the_same_in_both_documents() {
    for (cell, after, clip) in [
        (
            "<p>ab</p>",
            "<blockquote><p>cd</p></blockquote>",
            "<p>1</p><hr>",
        ),
        ("<p>ab</p>", "<ul><li><p>cd</p></li></ul>", "<hr>"),
        ("<h2>ab</h2>", "<p>cd</p>", "<p>1</p><p>2</p>"),
        (
            "<h2>ab</h2>",
            "<blockquote><p>cd</p></blockquote>",
            "<h3>1</h3>",
        ),
        ("<pre>ab</pre>", "<p>cd</p>", "<p><strong>1</strong></p>"),
        (
            "<ul><li><p>ab</p></li></ul>",
            "<p>cd</p>",
            "<ul><li><p>1</p><hr></li></ul>",
        ),
    ] {
        let doc = format!(
            "<table><tr><td><p>q</p></td><td><p>r</p></td></tr>\
             <tr><td>{cell}</td><td><p>x</p></td></tr></table>{after}"
        );
        let mut texts = Vec::new();
        let probe = Peer::host(&doc).state.doc;
        probe.nodes_between(0, probe.content_size(), &mut |n, pos, _| {
            texts.extend(n.text().map(|t| (t.to_string(), pos)));
            true
        });
        let at = |t: &str| texts.iter().find(|(text, _)| text == t).unwrap().1;
        for (from, to) in [(0, 1), (0, 2), (1, 1), (1, 2), (2, 2)] {
            let mut host = Peer::host(&doc);
            let mut guest = host.guest();
            let (from, to) = (at("ab") + from, at("cd") + to);
            host.edit(|s, tr| {
                tr.set_selection(Selection::text(Pos(from), Pos(to)));
                tr.replace_selection(slice_from_pasted_html(s, clip).unwrap())
                    .unwrap();
            });
            let pasted = host.html();
            assert!(
                pasted.contains("</td><td><p></p></td></tr></table>"),
                "{doc} {from}..{to} + {clip}: {pasted}"
            );
            // The other peer types in the first row meanwhile.
            let q = at("q");
            guest.edit(|_, tr| {
                tr.set_selection(Selection::cursor(Pos(q)));
                tr.insert_text("G").unwrap();
            });
            sync(&mut host, &mut guest);
            assert_eq!(host.html(), pasted.replace("<p>q</p>", "<p>Gq</p>"));
            host.run("undo");
            assert_eq!(host.html(), doc.replace("<p>q</p>", "<p>Gq</p>"));
            sync(&mut host, &mut guest);
        }
    }
}

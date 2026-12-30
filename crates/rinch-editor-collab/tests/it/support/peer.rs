//! An editor in a shared document, its deltas carried by hand.

use std::rc::Rc;

use rinch_editor_collab::testing::{session_from_bytes_with_client_id, session_with_client_id};
use rinch_editor_collab::{CollabPlugin, CollabSession};
use rinch_editor_core::{
    EditorState, Fragment, Node, Plugin, Pos, Schema, Selection, Slice, Transaction,
    default_plugins,
};

pub fn plugins() -> Vec<Rc<dyn Plugin>> {
    let mut p = default_plugins();
    p.push(Rc::new(CollabPlugin));
    p
}

pub fn schema() -> Rc<Schema> {
    Rc::new(Schema::starter_kit())
}

pub fn para(s: &Schema, text: &str) -> Node {
    s.branch("paragraph", Fragment::from_node(s.text(text).unwrap()))
        .unwrap()
}

pub fn doc_of(s: &Schema, blocks: Vec<Node>) -> Node {
    s.branch("doc", Fragment::from_children(blocks)).unwrap()
}

pub struct Peer {
    pub schema: Rc<Schema>,
    pub state: EditorState,
    pub session: CollabSession,
}

impl Peer {
    pub fn host(schema: &Rc<Schema>, blocks: Vec<Node>, client_id: u64) -> Peer {
        let state = EditorState::create(schema.clone(), doc_of(schema, blocks), plugins());
        let session = session_with_client_id(&state, client_id).unwrap();
        Peer {
            schema: schema.clone(),
            state,
            session,
        }
    }

    pub fn join(&self, client_id: u64) -> Peer {
        let session =
            session_from_bytes_with_client_id(&self.session.snapshot(), client_id).unwrap();
        let doc = session.projected_doc(&self.schema).unwrap();
        Peer {
            schema: self.schema.clone(),
            state: EditorState::create(self.schema.clone(), doc, plugins()),
            session,
        }
    }

    pub fn commit(&mut self, next: EditorState) {
        self.session
            .record_local(&self.schema, &self.state.doc, &next.doc)
            .expect("the edit projects");
        self.state = next;
        self.assert_model_is_projection("after a local edit");
    }

    pub fn local(&mut self, f: impl FnOnce(&mut Transaction)) {
        let mut tr = self.state.tr();
        f(&mut tr);
        let next = self.state.apply(tr);
        self.commit(next);
    }

    pub fn run_at(&mut self, sel: Selection, name: &str) {
        let mut tr = self.state.tr();
        tr.set_selection(sel);
        let placed = self.state.apply(tr);
        let next = placed
            .run(name)
            .unwrap_or_else(|| panic!("`{name}` applies"));
        self.commit(next);
    }

    pub fn run(&mut self, pos: usize, name: &str) {
        self.run_at(Selection::cursor(Pos(pos)), name);
    }

    pub fn insert_node(&mut self, pos: usize, node: Node) {
        self.local(|tr| {
            tr.replace(pos, pos, Slice::new(Fragment::from_node(node), 0, 0))
                .unwrap();
        });
    }

    pub fn type_at(&mut self, pos: usize, text: &str) {
        self.local(|tr| {
            tr.set_selection(Selection::cursor(Pos(pos)));
            tr.insert_text(text).unwrap();
        });
    }

    pub fn send(&mut self) -> Vec<u8> {
        self.session.save_incremental().unwrap()
    }

    pub fn receive(&mut self, delta: &[u8]) {
        if let Some(next) = self
            .session
            .integrate_incremental(&self.state, delta)
            .unwrap()
        {
            self.state = next;
        }
        self.assert_model_is_projection("after a remote change");
    }

    pub fn assert_model_is_projection(&self, what: &str) {
        let projected = self.session.projected_doc(&self.schema).unwrap();
        assert_eq!(self.state.doc, projected, "{what}: model ≡ project(model)");
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// A random position whose parent is a textblock.
pub fn text_pos(rng: &mut Rng, doc: &Node) -> Option<usize> {
    let p = rng.below(doc.content_size() + 1);
    doc.resolve(Pos(p))
        .ok()
        .filter(|r| r.parent().is_textblock())
        .map(|_| p)
}

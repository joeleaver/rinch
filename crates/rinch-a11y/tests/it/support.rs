//! A document, its accessibility tree, and the AccessKit consumer the platform
//! adapters read, kept in step the way the shell keeps them.

use accesskit::TreeId;
use accesskit::{NodeId, Role, TreeUpdate};
use accesskit_consumer::{Node, Tree, TreeChangeHandler as ChangeHandler};
use rinch_a11y::A11yTree;
use rinch_core::dom::{DomContent, DomTree, NodeId as DomId};
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::perf::Counter;

pub const W: f32 = 800.0;
pub const H: f32 = 600.0;

/// Counts nothing: the consumer requires a handler.
struct Quiet;
impl ChangeHandler for Quiet {
    fn node_added(&mut self, _: &Node) {}
    fn node_updated(&mut self, _: &Node, _: &Node) {}
    fn focus_moved(&mut self, _: Option<&Node>, _: Option<&Node>) {}
    fn node_removed(&mut self, _: &Node) {}
}

pub struct Harness {
    pub doc: RinchDocument,
    pub a11y: A11yTree,
    pub consumer: Tree,
    pub focus: Option<RawNodeId>,
    /// The window title, as a full rebuild needs it.
    pub title: String,
    /// The editors handed over, as a full rebuild needs them.
    pub editors: Vec<(RawNodeId, TreeUpdate)>,
}

impl Harness {
    /// `html` in the body, laid out, with assistive technology attached.
    pub fn new(html: &str) -> Self {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        doc.set_inner_html(body, html);
        // Each `data-rid` in the markup names a live handler, as an app's
        // do: the tree offers `Click` only through a registered one (#3770).
        for n in doc.query_selector_all("[data-rid]") {
            let id = live_handler();
            doc.set_attribute(n, "data-rid", &id);
        }
        doc.resolve_layout(W, H);
        doc.tree.enable_a11y_changes();
        let mut a11y = A11yTree::new(&doc.tree);
        a11y.set_title("Test window");
        let first = a11y.update(&mut doc.tree, None).expect("the first update");
        assert!(first.tree.is_some(), "the first update is a full tree");
        let consumer = Tree::new(first, true);
        Self {
            doc,
            a11y,
            consumer,
            focus: None,
            title: "Test window".into(),
            editors: Vec::new(),
        }
    }

    /// Lay out, take the turn's update into the consumer, check it agrees
    /// with a tree built from nothing, and answer how many nodes it sent
    /// (`None`: no update).
    pub fn sync(&mut self) -> Option<usize> {
        self.sync_counting(None).0
    }

    /// [`Self::sync`], and how much `counter` grew in the update itself (not
    /// in the layout before it or the rebuild that checks it).
    pub fn sync_counting(&mut self, counter: Option<Counter>) -> (Option<usize>, u64) {
        self.doc.resolve_layout(W, H);
        let count = |h: &Self| counter.map_or(0, |c| h.doc.tree.perf.get(c));
        let before = count(self);
        let update = self.a11y.update(&mut self.doc.tree, self.focus);
        let grew = count(self) - before;
        (self.take(update), grew)
    }

    fn take(&mut self, update: Option<TreeUpdate>) -> Option<usize> {
        let Some(update) = update else {
            // Nothing sent: what was sent before must still be right.
            self.assert_matches_full_rebuild();
            return None;
        };
        assert!(update.tree.is_none(), "a later update is an increment");
        let sent = update.nodes.len();
        self.consumer.update_and_process_changes(update, &mut Quiet);
        self.assert_matches_full_rebuild();
        Some(sent)
    }

    /// The incremental tree is the tree a full build gives.
    pub fn assert_matches_full_rebuild(&self) {
        let mut fresh = A11yTree::new(&self.doc.tree);
        fresh.set_title(&self.title);
        for (container, update) in &self.editors {
            assert!(fresh.set_editor(*container, update));
        }
        let full = fresh.full_update(&self.doc.tree, self.focus);
        let rebuilt = Tree::new(full, true);
        assert_eq!(
            dump(&rebuilt.state().root()),
            dump(&self.consumer.state().root()),
            "the incremental tree differs from a full rebuild"
        );
        let focus = |t: &Tree| {
            let s = t.state();
            s.focus_id().and_then(|f| s.locate_node(f)).map(|l| l.0)
        };
        assert_eq!(focus(&rebuilt), focus(&self.consumer), "focus");
    }

    pub fn set_title(&mut self, title: &str) {
        self.a11y.set_title(title);
        self.title = title.into();
    }

    /// Hand the tree an editor's tree, as the shell does.
    pub fn set_editor(&mut self, container: RawNodeId, update: TreeUpdate) {
        assert!(self.a11y.set_editor(container, &update));
        self.editors.retain(|(c, _)| *c != container);
        self.editors.push((container, update));
    }

    pub fn remove_editor(&mut self, container: RawNodeId) {
        self.a11y.remove_editor(container);
        self.editors.retain(|(c, _)| *c != container);
    }

    pub fn by_selector(&self, sel: &str) -> RawNodeId {
        self.doc
            .query_selector(sel)
            .unwrap_or_else(|| panic!("no {sel}"))
            .0
    }

    pub fn dom(&self, sel: &str) -> DomId {
        DomId(self.by_selector(sel))
    }

    /// The consumer's node for the element `sel` matches.
    pub fn node(&self, sel: &str) -> Node<'_> {
        let raw = self.by_selector(sel);
        self.by_id(NodeId(raw + 1))
            .unwrap_or_else(|| panic!("{sel} is not in the tree"))
    }

    /// The consumer's node for AccessKit id `id`.
    pub fn by_id(&self, id: NodeId) -> Option<Node<'_>> {
        self.consumer
            .state()
            .node_by_tree_local_id(id, TreeId::ROOT)
    }

    /// The AccessKit id of a consumer node.
    pub fn local(&self, node: &Node) -> NodeId {
        self.consumer
            .state()
            .locate_node(node.id())
            .expect("in the tree")
            .0
    }

    /// The AccessKit id of the focus.
    pub fn focus_id(&self) -> Option<NodeId> {
        let state = self.consumer.state();
        state
            .focus_id()
            .map(|f| state.locate_node(f).expect("in the tree").0)
    }

    /// Every node with `role`, in tree order, outside hidden subtrees
    /// (generic containers and text runs included, which the platform
    /// filter would make transparent).
    pub fn with_role(&self, role: Role) -> Vec<Node<'_>> {
        let mut out = Vec::new();
        collect(self.consumer.state().root(), role, &mut out);
        out
    }

    /// Set an attribute. A `data-rid` gets a live handler of its own, as
    /// the markup's do (`value` is not read).
    pub fn set_attr(&mut self, sel: &str, name: &str, value: &str) {
        let n = self.dom(sel);
        if name == "data-rid" {
            self.doc.set_attribute(n, name, &live_handler());
        } else {
            self.doc.set_attribute(n, name, value);
        }
    }

    /// Free the click handler `sel`'s `data-rid` names, as disposing its
    /// scope does, leaving the attribute behind (a stale `data-rid`).
    pub fn free_handler(&mut self, sel: &str) {
        let node = self.by_selector(sel);
        let id = self
            .doc
            .tree
            .get(node)
            .and_then(|n| n.attributes().get("data-rid"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("{sel} has no data-rid"));
        rinch_core::events::unregister_handler(rinch_core::events::EventHandlerId(id));
    }

    pub fn set_text(&mut self, sel: &str, text: &str) {
        let n = self.dom(sel);
        self.doc.set_text_content(n, text);
    }
}

/// A newly registered click handler that does nothing, as a `data-rid`
/// value.
fn live_handler() -> String {
    rinch_core::events::register_handler(std::rc::Rc::new(|| {})).to_string()
}

fn collect<'a>(node: Node<'a>, role: Role, out: &mut Vec<Node<'a>>) {
    if node.is_hidden() {
        return;
    }
    if node.role() == role {
        out.push(node);
    }
    for c in node.children() {
        collect(c, role, out);
    }
}

/// A node and its subtree as text: every property, so two trees that print
/// alike are alike. The ids are left out (the structure is the nesting, and a
/// text position prints its run's text), since an editor's ids depend on the
/// order the editors were numbered in. A hidden node's subtree is what no
/// screen reader sees, and is not compared.
pub fn dump(node: &Node) -> String {
    let mut data = node.data().clone();
    data.clear_children();
    let sel = data.text_selection().copied();
    data.clear_text_selection();
    let mut s = format!("{data:?}");
    if let Some(sel) = sel {
        let run = |id: NodeId| {
            node.tree_state
                .node_by_tree_local_id(id, TreeId::ROOT)
                .and_then(|n| n.value())
        };
        s.push_str(&format!(
            " selection {:?}@{} {:?}@{}",
            run(sel.anchor.node),
            sel.anchor.character_index,
            run(sel.focus.node),
            sel.focus.character_index
        ));
    }
    s.push('\n');
    if node.is_hidden() {
        return s;
    }
    for c in node.children() {
        s.push_str(&dump(&c));
    }
    s
}

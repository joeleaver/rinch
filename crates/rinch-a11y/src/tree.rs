//! [`A11yTree`]: the window's AccessKit tree, kept in step with its document
//! (design 3.2).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use accesskit::{Affine, Node as AkNode, NodeId, Role, Tree, TreeId, TreeUpdate};
use rinch_dom::NodeTree;
use rinch_dom::node::RawNodeId;

use crate::derive::{Ctx, Deps, Index, derive_node, index_keys};
use crate::editor::EditorNodes;
use crate::ids::{ROOT, dom_id, dom_node};
use crate::place::Placement;
use crate::role::is_emitted;

mod moved;

type Keys = (Option<String>, Option<String>);

/// What the tree last sent for one emitted DOM node.
#[derive(Debug)]
struct Sent {
    node: AkNode,
    /// Its emitted DOM children, in order (empty under an editor).
    children: Vec<RawNodeId>,
    deps: Deps,
    keys: Keys,
    /// Whether it was `visibility: hidden` when last derived
    /// (`text::is_invisible`): its text children's hiding follows it.
    invisible: bool,
    /// What it was to its descendants' `Click` when last derived
    /// (`actions::click_gate`): a change re-derives its subtree.
    gate: crate::actions::ClickGate,
    /// What it handed its children's boxes when the walk last looked
    /// (`place::Frame`); `None` for a text node.
    frame: Option<crate::place::Frame>,
}

/// One window's accessibility tree. Made when assistive technology activates
/// the window and dropped when it goes; [`Self::update`] once per turn.
#[derive(Debug)]
pub struct A11yTree {
    root: RawNodeId,
    title: String,
    scale: f64,
    nodes: HashMap<RawNodeId, Sent>,
    index: Index,
    /// Who read each node's subtree (design 2.3).
    watch_nodes: HashMap<RawNodeId, HashSet<RawNodeId>>,
    /// Who read each node's own attributes (`Deps::attrs`).
    watch_attrs: HashMap<RawNodeId, HashSet<RawNodeId>>,
    /// Who looked up each id.
    watch_ids: HashMap<String, HashSet<RawNodeId>>,
    editors: HashMap<RawNodeId, EditorNodes>,
    /// Each editor's number in the id space (`ids::editor_id`), and back.
    editor_numbers: HashMap<RawNodeId, u32>,
    editor_by_number: HashMap<u32, RawNodeId>,
    next_editor: u32,
    /// Parents to re-list and nodes to re-derive for reasons the document's
    /// recorder does not see (an editor added or removed, the title).
    pending_children: HashSet<RawNodeId>,
    pending_attrs: HashSet<RawNodeId>,
    focus: NodeId,
    sent_full: bool,
    /// The damage path's moved roots for this turn, and the walk's visited
    /// set (`moved.rs`), kept for their room.
    moved: Vec<RawNodeId>,
    visited: HashMap<RawNodeId, bool>,
    /// The turn's places and hidden ancestors (`place.rs`), emptied at the
    /// end of each update and kept for their room.
    placement: RefCell<Placement>,
}

impl A11yTree {
    /// A tree for `tree`'s document. Turn the document's recorder on with it
    /// (`NodeTree::enable_a11y_changes`): the first [`Self::update`] is the
    /// full tree, and every later one is built from what the recorder saw.
    pub fn new(tree: &NodeTree) -> Self {
        Self {
            root: tree.root_id,
            title: String::new(),
            scale: 1.0,
            nodes: HashMap::new(),
            index: Index::default(),
            watch_nodes: HashMap::new(),
            watch_attrs: HashMap::new(),
            watch_ids: HashMap::new(),
            editors: HashMap::new(),
            editor_numbers: HashMap::new(),
            editor_by_number: HashMap::new(),
            next_editor: 0,
            pending_children: HashSet::new(),
            pending_attrs: HashSet::new(),
            focus: ROOT,
            sent_full: false,
            moved: Vec::new(),
            visited: HashMap::new(),
            placement: RefCell::default(),
        }
    }

    /// The window's title, the root's name.
    pub fn set_title(&mut self, title: &str) {
        if self.title != title {
            self.title = title.to_string();
            self.pending_attrs.insert(self.root);
        }
    }

    /// The window's scale factor: bounds are logical pixels, and the root's
    /// transform scales them to the window's physical ones.
    pub fn set_scale_factor(&mut self, scale: f64) {
        if self.scale != scale {
            self.scale = scale;
            self.pending_attrs.insert(self.root);
        }
    }

    /// Hand over the editor at DOM node `container`'s whole tree, in its own
    /// ids (`rinch_editor_core::a11y::build_tree_update`). The container's
    /// node becomes the editor's root, and its DOM is no longer exposed. An
    /// editor whose ids do not fit the window's space is refused (`false`)
    /// and stays exposed as its DOM.
    pub fn set_editor(&mut self, container: RawNodeId, update: &TreeUpdate) -> bool {
        let number = match self.editor_numbers.get(&container) {
            Some(&n) => Some(n),
            None if self.next_editor <= crate::ids::EDITOR_MAX => {
                let n = self.next_editor;
                self.next_editor += 1;
                self.editor_numbers.insert(container, n);
                self.editor_by_number.insert(n, container);
                Some(n)
            }
            None => None,
        };
        let remapped = number.and_then(|n| EditorNodes::remap(update, n, container, self.root));
        let Some(mut next) = remapped else {
            debug_assert!(false, "editor ids past the window's id space");
            self.remove_editor(container);
            return false;
        };
        match self.editors.remove(&container) {
            Some(prev) => next.sent = prev.sent,
            None => {
                self.pending_children.insert(container);
            }
        }
        self.editors.insert(container, next);
        self.pending_attrs.insert(container);
        true
    }

    /// The editor at `container` went: its DOM is exposed again.
    pub fn remove_editor(&mut self, container: RawNodeId) {
        if let Some(n) = self.editor_numbers.remove(&container) {
            self.editor_by_number.remove(&n);
        }
        if self.editors.remove(&container).is_some() {
            self.pending_children.insert(container);
            self.pending_attrs.insert(container);
        }
    }

    /// The containers of the editors this tree holds.
    pub fn editor_containers(&self) -> impl Iterator<Item = RawNodeId> + '_ {
        self.editors.keys().copied()
    }

    /// The DOM node an AccessKit id names, if this tree emitted it: the only
    /// targets an action may reach.
    pub fn dom_target(&self, id: NodeId) -> Option<RawNodeId> {
        dom_node(id, self.root).filter(|n| self.nodes.contains_key(n))
    }

    /// The DOM node an `action` request may reach: one this tree sent,
    /// whose node as last sent offers that action (`actions.rs`). A request
    /// for anything else (a disabled control's click, a stale id) is
    /// dropped.
    pub fn action_target(&self, id: NodeId, action: accesskit::Action) -> Option<RawNodeId> {
        let raw = self.dom_target(id)?;
        self.nodes
            .get(&raw)
            .is_some_and(|sent| sent.node.supports_action(action))
            .then_some(raw)
    }

    /// The editor and the editor's own id an AccessKit id names, if this tree
    /// sent it: the editor's root is its container's id (local id `0`).
    /// Turns an action's target, or a text position, back into the editor's
    /// terms (`rinch_editor_core::a11y::accesskit_selection_to_model`).
    pub fn editor_target(&self, id: NodeId) -> Option<(RawNodeId, NodeId)> {
        if let Some(raw) = self.dom_target(id) {
            return self.editors.contains_key(&raw).then_some((raw, NodeId(0)));
        }
        let (number, local) = crate::ids::decode_editor_id(id)?;
        let container = *self.editor_by_number.get(&number)?;
        let editor = self.editors.get(&container)?;
        (self.nodes.contains_key(&container) && editor.sent.contains_key(&id))
            .then_some((container, local))
    }

    /// A text selection an assistive technology asked for, in the editor's
    /// own ids, with the container of the editor it is in. `None` when its
    /// ends are not both in one editor this tree sent.
    pub fn editor_selection(
        &self,
        selection: &accesskit::TextSelection,
    ) -> Option<(RawNodeId, accesskit::TextSelection)> {
        let (container, anchor) = self.editor_target(selection.anchor.node)?;
        let (focus_container, focus) = self.editor_target(selection.focus.node)?;
        (container == focus_container).then_some((
            container,
            accesskit::TextSelection {
                anchor: accesskit::TextPosition {
                    node: anchor,
                    character_index: selection.anchor.character_index,
                },
                focus: accesskit::TextPosition {
                    node: focus,
                    character_index: selection.focus.character_index,
                },
            },
        ))
    }

    /// The update for this turn: the full tree the first time, then what
    /// changed since. `focus` is the DOM node holding the keyboard (an
    /// editor's container for an editor), mapped to its nearest emitted
    /// ancestor; `None` is the window itself. `None` back when nothing
    /// changed and the focus did not move.
    pub fn update(&mut self, tree: &mut NodeTree, focus: Option<RawNodeId>) -> Option<TreeUpdate> {
        debug_assert!(
            self.placement.get_mut().is_empty(),
            "the last update kept its places"
        );
        let mut changes = Changes::default();
        if let Some(c) = tree.a11y_changes.as_deref_mut() {
            changes.attrs.extend(c.attrs.drain());
            changes.children.extend(c.children.drain());
        }
        let mut moved = std::mem::take(&mut self.moved);
        let everything = tree.take_a11y_moves(&mut moved);
        let tree: &NodeTree = tree;
        if !self.sent_full {
            self.moved = moved;
            return Some(self.full_update(tree, focus));
        }
        changes.attrs.extend(self.pending_attrs.drain());
        changes.children.extend(self.pending_children.drain());
        self.restyled(tree, &mut moved, everything, &mut changes);
        self.moved = moved;
        let mut out = Vec::new();
        self.apply(tree, changes, &mut out);
        self.placement.get_mut().finish(tree);
        let focus = self.focus_id(tree, focus);
        if out.is_empty() && focus == self.focus {
            return None;
        }
        self.focus = focus;
        Some(TreeUpdate {
            nodes: out,
            tree: None,
            tree_id: TreeId::ROOT,
            focus,
        })
    }

    /// The whole tree, from nothing.
    pub fn full_update(&mut self, tree: &NodeTree, focus: Option<RawNodeId>) -> TreeUpdate {
        self.nodes.clear();
        self.index = Index::default();
        self.watch_nodes.clear();
        self.watch_attrs.clear();
        self.watch_ids.clear();
        self.pending_attrs.clear();
        self.pending_children.clear();
        for e in self.editors.values_mut() {
            e.sent.clear();
        }
        let mut derive = HashSet::new();
        let mut touched = HashSet::new();
        self.emit_subtree(tree, self.root, &mut derive, &mut touched);
        let mut out = Vec::new();
        self.derive_all(tree, derive, &mut out);
        self.placement.get_mut().finish(tree);
        self.sent_full = true;
        self.focus = self.focus_id(tree, focus);
        let mut root = Tree::new(ROOT);
        root.toolkit_name = Some("rinch".into());
        root.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
        TreeUpdate {
            nodes: out,
            tree: Some(root),
            tree_id: TreeId::ROOT,
            focus: self.focus,
        }
    }

    fn apply(&mut self, tree: &NodeTree, changes: Changes, out: &mut Vec<(NodeId, AkNode)>) {
        let mut derive: HashSet<RawNodeId> = HashSet::new();
        let mut touched: HashSet<String> = HashSet::new();

        // Structure: forget what left (every parent's), then emit what came.
        // A raw id carries its slot's generation, so a node freed and its
        // slot reused is a new id here: it arrives, the old one leaves.
        let mut parents: Vec<RawNodeId> = changes.children.iter().copied().collect();
        let mut leaving = Vec::new();
        parents.sort_unstable();
        parents.dedup();
        let mut lists = Vec::new();
        let mut legend_moved = Vec::new();
        for p in parents {
            let Some(sent) = self.nodes.get(&p) else {
                continue;
            };
            let new = self.emitted_children(tree, p);
            leaving.extend(sent.children.iter().filter(|c| !new.contains(c)));
            lists.push((p, new));
        }
        for l in leaving {
            self.forget_subtree(l, &mut derive, &mut touched);
        }
        for (p, new) in lists {
            if !self.nodes.contains_key(&p) {
                continue;
            }
            for &c in &new {
                if !self.nodes.contains_key(&c) {
                    self.emit_subtree(tree, c, &mut derive, &mut touched);
                }
            }
            self.nodes.get_mut(&p).expect("checked").children = new;
            derive.insert(p);
            // A disabled fieldset's first legend may be another child now,
            // and only the controls inside that one are enabled.
            if tree
                .get(p)
                .is_some_and(|n| crate::actions::click_gate(tree, n).disables_inside())
            {
                legend_moved.push(p);
            }
        }

        // Ids that moved, before anything reads them; and a click handler,
        // a `disabled` or an `aria-disabled` that came or went, which
        // everything below it reads (`actions::inherits_click`,
        // `disabled::is_disabled`).
        let mut regated = legend_moved;
        for &a in &changes.attrs {
            let Some(sent) = self.nodes.get_mut(&a) else {
                continue;
            };
            if tree
                .get(a)
                .is_some_and(|n| crate::actions::click_gate(tree, n) != sent.gate)
            {
                regated.push(a);
            }
            let keys = index_keys(tree, a);
            if keys != sent.keys {
                self.index.remove(a, &sent.keys);
                touch(&mut touched, &sent.keys);
                self.index.insert(a, &keys);
                touch(&mut touched, &keys);
                sent.keys = keys;
            }
        }

        for root in regated {
            let mut stack = vec![root];
            while let Some(n) = stack.pop() {
                if let Some(sent) = self.nodes.get(&n) {
                    derive.insert(n);
                    stack.extend(sent.children.iter().copied());
                }
            }
        }

        // What must be derived again: the changed nodes, and whoever read
        // them (their subtrees, through the ancestors) or their ids.
        let mut seen = HashSet::new();
        for &n in changes
            .attrs
            .iter()
            .chain(&changes.children)
            .chain(&changes.hidden_flips)
        {
            derive.insert(n);
            if let Some(w) = self.watch_attrs.get(&n) {
                derive.extend(w.iter().copied());
            }
            let mut cur = Some(n);
            while let Some(a) = cur {
                if !seen.insert(a) {
                    break;
                }
                if let Some(w) = self.watch_nodes.get(&a) {
                    derive.extend(w.iter().copied());
                }
                cur = tree.get(a).and_then(|x| x.parent);
            }
        }
        for id in &touched {
            if let Some(w) = self.watch_ids.get(id) {
                derive.extend(w.iter().copied());
            }
        }
        self.derive_all(tree, derive, out);
    }

    /// Derive each of `derive` this tree emits, and push what differs from
    /// what was sent; then the editors' own nodes.
    fn derive_all(
        &mut self,
        tree: &NodeTree,
        derive: HashSet<RawNodeId>,
        out: &mut Vec<(NodeId, AkNode)>,
    ) {
        let mut derive: Vec<RawNodeId> = derive
            .into_iter()
            .filter(|n| self.nodes.contains_key(n))
            .collect();
        derive.sort_unstable();
        for raw in derive {
            let mut deps = Deps::default();
            let mut node = if raw == self.root {
                self.root_node()
            } else {
                let ctx = Ctx {
                    tree,
                    index: &self.index,
                    placement: &self.placement,
                };
                derive_node(&ctx, raw, &mut deps)
            };
            let sent = self.nodes.get(&raw).expect("filtered");
            let children: Vec<NodeId> = sent
                .children
                .iter()
                .map(|&c| dom_id(c, self.root))
                .collect();
            node.set_children(children);
            if let Some(editor) = self.editors.get(&raw) {
                editor.overlay(&mut node);
            }
            let old_deps = std::mem::take(&mut self.nodes.get_mut(&raw).expect("filtered").deps);
            if old_deps != deps {
                self.unwatch(raw, &old_deps);
                self.watch(raw, &deps);
            }
            let sent = self.nodes.get_mut(&raw).expect("filtered");
            sent.deps = deps;
            if let Some(n) = tree.get(raw) {
                sent.invisible = crate::text::is_invisible(n);
                sent.gate = crate::actions::click_gate(tree, n);
            }
            if sent.node != node {
                out.push((dom_id(raw, self.root), node.clone()));
                sent.node = node;
            }
        }
        for (container, editor) in &mut self.editors {
            if editor.dirty && self.nodes.contains_key(container) {
                editor.take_changed(false, out);
            }
        }
    }

    fn root_node(&self) -> AkNode {
        let mut root = AkNode::new(Role::Window);
        if !self.title.is_empty() {
            root.set_label(self.title.as_str());
        }
        if self.scale != 1.0 {
            root.set_transform(Affine::scale(self.scale));
        }
        root
    }

    /// `raw`'s emitted DOM children: none under an editor, whose own tree
    /// stands in for them.
    fn emitted_children(&self, tree: &NodeTree, raw: RawNodeId) -> Vec<RawNodeId> {
        // An editor's container shows the editor's own tree, and a
        // textarea's text is its value: neither exposes its DOM children.
        // An `svg`'s children are presentational (HTML-AAM): unlabelled it
        // is itself presentational, and labelled it is an image, whose
        // children ARIA makes presentational (#3671).
        if self.editors.contains_key(&raw)
            || tree
                .get(raw)
                .is_some_and(|n| matches!(n.tag(), Some("textarea" | "svg")))
        {
            return Vec::new();
        }
        tree.get(raw).map_or_else(Vec::new, |n| {
            n.children
                .iter()
                .copied()
                .filter(|&c| tree.get(c).is_some_and(is_emitted))
                .collect()
        })
    }

    /// Emit `raw`'s subtree: entries, index keys, and every node to derive.
    fn emit_subtree(
        &mut self,
        tree: &NodeTree,
        raw: RawNodeId,
        derive: &mut HashSet<RawNodeId>,
        touched: &mut HashSet<String>,
    ) {
        let mut stack = vec![raw];
        while let Some(n) = stack.pop() {
            if self.nodes.contains_key(&n) {
                continue;
            }
            let children = self.emitted_children(tree, n);
            stack.extend(children.iter().copied());
            let keys = index_keys(tree, n);
            self.index.insert(n, &keys);
            touch(touched, &keys);
            if let Some(e) = self.editors.get_mut(&n) {
                e.sent.clear();
                e.dirty = true;
            }
            self.nodes.insert(
                n,
                Sent {
                    node: AkNode::new(Role::Unknown),
                    children,
                    deps: Deps::default(),
                    keys,
                    invisible: false,
                    gate: Default::default(),
                    frame: self.placement.get_mut().frame(tree, n),
                },
            );
            derive.insert(n);
        }
    }

    /// Forget `raw`'s subtree as last sent; whoever read a node of it is
    /// derived again.
    fn forget_subtree(
        &mut self,
        raw: RawNodeId,
        derive: &mut HashSet<RawNodeId>,
        touched: &mut HashSet<String>,
    ) {
        let mut stack = vec![raw];
        while let Some(n) = stack.pop() {
            let Some(sent) = self.nodes.remove(&n) else {
                continue;
            };
            self.index.remove(n, &sent.keys);
            touch(touched, &sent.keys);
            self.unwatch(n, &sent.deps);
            if let Some(w) = self.watch_nodes.remove(&n) {
                derive.extend(w);
            }
            if let Some(w) = self.watch_attrs.remove(&n) {
                derive.extend(w);
            }
            if let Some(e) = self.editors.get_mut(&n) {
                e.sent.clear();
            }
            stack.extend(sent.children);
        }
    }

    fn watch(&mut self, raw: RawNodeId, deps: &Deps) {
        for &n in &deps.nodes {
            self.watch_nodes.entry(n).or_default().insert(raw);
        }
        for &n in &deps.attrs {
            self.watch_attrs.entry(n).or_default().insert(raw);
        }
        for id in &deps.ids {
            self.watch_ids.entry(id.clone()).or_default().insert(raw);
        }
    }

    fn unwatch(&mut self, raw: RawNodeId, deps: &Deps) {
        for (list, map) in [
            (&deps.nodes, &mut self.watch_nodes),
            (&deps.attrs, &mut self.watch_attrs),
        ] {
            for n in list {
                if let Some(w) = map.get_mut(n) {
                    w.remove(&raw);
                    if w.is_empty() {
                        map.remove(n);
                    }
                }
            }
        }
        for id in &deps.ids {
            if let Some(w) = self.watch_ids.get_mut(id) {
                w.remove(&raw);
                if w.is_empty() {
                    self.watch_ids.remove(id);
                }
            }
        }
    }

    /// The focus's id: its nearest emitted ancestor-or-self, the root when
    /// none is.
    fn focus_id(&self, tree: &NodeTree, focus: Option<RawNodeId>) -> NodeId {
        let mut cur = focus;
        while let Some(n) = cur {
            if self.nodes.contains_key(&n) {
                return dom_id(n, self.root);
            }
            cur = tree.get(n).and_then(|x| x.parent);
        }
        ROOT
    }
}

/// One turn's changes.
#[derive(Default)]
struct Changes {
    attrs: HashSet<RawNodeId>,
    children: HashSet<RawNodeId>,
    hidden_flips: HashSet<RawNodeId>,
}

fn touch(touched: &mut HashSet<String>, keys: &Keys) {
    if let Some(k) = &keys.0 {
        touched.insert(k.clone());
    }
    if let Some(k) = &keys.1 {
        touched.insert(k.clone());
    }
}

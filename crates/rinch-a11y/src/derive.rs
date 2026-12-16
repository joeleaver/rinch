//! One AccessKit node from one DOM node (design 2): the role, the name, the
//! states and the bounds. The children are the tree's to set (`tree.rs`).

use std::collections::HashMap;

use accesskit::{Node as AkNode, Rect, Role};
use rinch_dom::node::RawNodeId;
use rinch_dom::{NodeKind, NodeTree};

use crate::name::{NameFrom, description, name};
use crate::role::element_role;
use crate::states::apply_states;
use crate::text::{is_hidden, is_invisible, push_collapsed};

/// What a derivation reads besides the node itself.
pub(crate) struct Ctx<'a> {
    pub tree: &'a NodeTree,
    /// Emitted elements by `id` attribute, and `<label>`s by `for`.
    pub index: &'a Index,
}

/// What a node's derivation read: the subtrees (a change inside any of them
/// re-derives it), the elements whose own attributes it read (a write to one
/// re-derives it: a `header`'s ancestors, for their `role`), and the ids it
/// looked up (an element arriving with one, or leaving, re-derives it).
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Deps {
    pub nodes: Vec<RawNodeId>,
    pub attrs: Vec<RawNodeId>,
    pub ids: Vec<String>,
}

/// The emitted elements by `id`, and the `<label>`s by `for`, kept by the
/// tree as nodes are emitted, re-derived and forgotten.
#[derive(Debug, Default)]
pub(crate) struct Index {
    pub ids: HashMap<String, Vec<RawNodeId>>,
    pub label_for: HashMap<String, Vec<RawNodeId>>,
}

impl Index {
    /// The first element in tree order whose `id` is `id`.
    pub(crate) fn element_by_id(&self, tree: &NodeTree, id: &str) -> Option<RawNodeId> {
        first_in_tree_order(tree, self.ids.get(id)?)
    }

    /// Note `node`'s `id` and, for a label, its `for`, as now `(id, for)`.
    pub(crate) fn insert(&mut self, node: RawNodeId, keys: &(Option<String>, Option<String>)) {
        if let Some(id) = &keys.0 {
            self.ids.entry(id.clone()).or_default().push(node);
        }
        if let Some(f) = &keys.1 {
            self.label_for.entry(f.clone()).or_default().push(node);
        }
    }

    /// Forget what [`Self::insert`] noted for `node`.
    pub(crate) fn remove(&mut self, node: RawNodeId, keys: &(Option<String>, Option<String>)) {
        fn drop_from(map: &mut HashMap<String, Vec<RawNodeId>>, key: &str, node: RawNodeId) {
            if let Some(list) = map.get_mut(key) {
                list.retain(|&n| n != node);
                if list.is_empty() {
                    map.remove(key);
                }
            }
        }
        if let Some(id) = &keys.0 {
            drop_from(&mut self.ids, id, node);
        }
        if let Some(f) = &keys.1 {
            drop_from(&mut self.label_for, f, node);
        }
    }
}

/// A node's index keys: its `id`, and its `for` when it is a `<label>`.
pub(crate) fn index_keys(tree: &NodeTree, node: RawNodeId) -> (Option<String>, Option<String>) {
    let Some(n) = tree.get(node).filter(|n| n.is_element()) else {
        return (None, None);
    };
    let attrs = n.attributes();
    let id = attrs
        .get("id")
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let label_for = (n.tag() == Some("label"))
        .then(|| {
            attrs
                .get("for")
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        })
        .flatten();
    (id, label_for)
}

/// The first of `nodes` in tree order (they are rarely more than one).
pub(crate) fn first_in_tree_order(tree: &NodeTree, nodes: &[RawNodeId]) -> Option<RawNodeId> {
    let mut best = *nodes.first()?;
    for &n in &nodes[1..] {
        if precedes(tree, n, best) {
            best = n;
        }
    }
    Some(best)
}

/// `nodes` sorted into tree order.
pub(crate) fn in_tree_order(tree: &NodeTree, nodes: &[RawNodeId]) -> Vec<RawNodeId> {
    let mut out = nodes.to_vec();
    out.sort_by(|&a, &b| {
        if a == b {
            std::cmp::Ordering::Equal
        } else if precedes(tree, a, b) {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    out
}

/// Whether `a` comes before `b` in tree order.
fn precedes(tree: &NodeTree, a: RawNodeId, b: RawNodeId) -> bool {
    let path = |mut n: RawNodeId| {
        let mut p = vec![n];
        while let Some(parent) = tree.get(n).and_then(|x| x.parent) {
            p.push(parent);
            n = parent;
        }
        p.reverse();
        p
    };
    let (pa, pb) = (path(a), path(b));
    let common = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
    if common == 0 {
        // Not in one tree: no order to speak of.
        return false;
    }
    match (pa.get(common), pb.get(common)) {
        (Some(ca), Some(cb)) => {
            let parent = &tree.nodes[pa[common - 1]];
            let ia = parent.children.iter().position(|c| c == ca);
            let ib = parent.children.iter().position(|c| c == cb);
            ia < ib
        }
        // An ancestor precedes its descendants.
        (None, Some(_)) => true,
        _ => false,
    }
}

/// The AccessKit node for DOM node `raw` (not the document: that is the
/// tree's root, `tree.rs`), without its children.
pub(crate) fn derive_node(ctx: &Ctx<'_>, raw: RawNodeId, deps: &mut Deps) -> AkNode {
    let Some(node) = ctx.tree.get(raw) else {
        // Freed since it was recorded; its parent's diff drops it.
        let mut ak = AkNode::new(Role::GenericContainer);
        ak.set_hidden();
        return ak;
    };
    match &node.kind {
        NodeKind::Text(t) => {
            let mut ak = AkNode::new(Role::Label);
            let mut text = String::new();
            push_collapsed(&mut text, &t.content);
            let text = text.trim();
            let parent = node.parent.and_then(|p| ctx.tree.get(p));
            if text.is_empty() || parent.is_some_and(is_invisible) {
                ak.set_hidden();
            } else {
                ak.set_value(text);
                if crate::actions::inherits_click(ctx.tree, node) {
                    ak.add_action(accesskit::Action::Click);
                }
            }
            ak
        }
        _ if is_invisible(node) && !is_hidden(node) => invisible_node(ctx.tree, raw, node),
        _ => {
            let mut role = element_role(ctx.tree, node, &mut deps.attrs);
            let live = crate::live::live(node, role);
            if live.is_some() {
                role = crate::live::region_role(role);
            }
            let mut ak = AkNode::new(role);
            let (mut label, mut from) = name(ctx, raw, node, role, deps);
            if let Some((politeness, atomic)) = live {
                ak.set_live(politeness);
                if atomic {
                    ak.set_live_atomic();
                }
                // AT-SPI announces a live node when its name changes, so a
                // region is named by its text unless its author named it
                // (`aria-label`, `aria-labelledby`), and the dependency walk
                // re-derives it when any text inside changes (design 4.3). A
                // `title` is then its description (#3683).
                if from != NameFrom::Aria {
                    let text = crate::text::subtree_text(ctx, raw, None, deps);
                    if !text.is_empty() {
                        label = Some(text);
                        from = NameFrom::Other;
                    }
                }
            }
            let used_title = from == NameFrom::Title;
            if let Some(label) = label {
                ak.set_label(label);
            }
            if let Some(d) = description(ctx, node, used_title, deps) {
                ak.set_description(d);
            }
            apply_states(ctx, raw, node, role, &mut ak, deps);
            let hidden = is_hidden(node);
            // Only its own hiding: a hidden ancestor's subtree is not
            // re-derived when it flips (design 3.2), and an adapter drops
            // a hidden subtree's nodes whatever they offer.
            crate::actions::add_actions(ctx.tree, node, role, &mut ak, hidden);
            if hidden {
                ak.set_hidden();
            }
            place(ctx.tree, raw, node, &mut ak);
            ak
        }
    }
}

/// An element `visibility: hidden` (or `collapse`) leaves unpainted. Chrome
/// leaves it out of the tree but keeps the descendants that are visible
/// again (`visibility: visible` undoes an ancestor's), so it is sent as a
/// generic container (transparent to AT-SPI's filter) with no name, states
/// or actions, and its own text hidden, rather than as a hidden node, which
/// would take its whole subtree with it (#3671).
fn invisible_node(tree: &NodeTree, raw: RawNodeId, node: &rinch_dom::Node) -> AkNode {
    let mut ak = AkNode::new(Role::GenericContainer);
    place(tree, raw, node, &mut ak);
    ak
}

/// An element's bounds (none under a hidden ancestor) and its tag.
fn place(tree: &NodeTree, raw: RawNodeId, node: &rinch_dom::Node, ak: &mut AkNode) {
    if !under_hidden(tree, raw)
        && let Some(b) = bounds(tree, raw)
    {
        ak.set_bounds(b);
    }
    if let Some(tag) = node.tag() {
        ak.set_html_tag(tag);
    }
}

/// Whether an ancestor of `raw` is hidden. A hidden subtree is out of the
/// tree a screen reader sees, so its nodes carry no bounds, and hiding or
/// moving it re-sends nothing inside it (design 3.2).
pub(crate) fn under_hidden(tree: &NodeTree, raw: RawNodeId) -> bool {
    let mut cur = tree.get(raw).and_then(|n| n.parent);
    while let Some(p) = cur {
        let Some(n) = tree.get(p) else { return false };
        if n.is_element() && is_hidden(n) {
            return true;
        }
        cur = n.parent;
    }
    false
}

/// An element's painted border box, in logical pixels in window space.
pub(crate) fn bounds(tree: &NodeTree, raw: RawNodeId) -> Option<Rect> {
    let r = rinch_dom::paint::painted_border_box(tree, raw, 1.0);
    (r.width() > 0.0 || r.height() > 0.0).then(|| Rect::new(r.x0, r.y0, r.x1, r.y1))
}

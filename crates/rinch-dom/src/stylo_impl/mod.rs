//! Stylo CSS engine integration for rinch-dom.
//!
//! Implements Stylo's TNode and TElement traits to enable CSS cascade,
//! specificity, and custom property inheritance.

use style::context::QuirksMode;
use style::dom::{NodeInfo, OpaqueNode, TDocument, TNode, TShadowRoot};
use style::properties::PropertyDeclarationBlock;
use style::servo_arc::Arc;
use style::shared_lock::{Locked, SharedRwLock};

// The selectors Element trait expects raw Atom types, not GenericAtomIdent wrappers
// Use web_atoms directly for these borrowed types
type BorrowedLocalName = web_atoms::LocalName;
type BorrowedNamespaceUrl = web_atoms::Namespace;

use crate::node::{Node, NodeKind, NodeTree, RawNodeId};

mod element_state;
mod selector_element;
mod style_element;

pub(crate) use element_state::{STATE_ATTRIBUTES, element_state, lang_tag_matches, resolve_lang};
pub use style_element::ChildrenIterator;

/// A handle to a node that implements Stylo's traits.
///
/// This is a thin wrapper around a node reference and tree reference
/// that provides navigation and style data access.
#[derive(Clone, Copy)]
pub struct RinchNode<'a> {
    /// The node ID.
    pub id: RawNodeId,
    /// Reference to the node tree.
    pub tree: &'a NodeTree,
}

impl<'a> RinchNode<'a> {
    /// Create a new RinchNode wrapper.
    pub fn new(id: RawNodeId, tree: &'a NodeTree) -> Self {
        Self { id, tree }
    }

    /// Get the underlying Node reference.
    pub fn node(&self) -> &'a Node {
        &self.tree.nodes[self.id]
    }

    /// The declarations this cell's table maps onto it, one parsed block per
    /// distinct mapping for the life of the document.
    fn table_cell_hints(&self) -> Option<Arc<Locked<PropertyDeclarationBlock>>> {
        let mut p = self.node().parent;
        let table = loop {
            let n = self.tree.nodes.get(p?)?;
            if n.tag() == Some("table") {
                break n;
            }
            p = n.parent;
        };
        let css = crate::legacy_hints::cell_hints_css(table)?;
        Some(self.shared_hint_block(&css))
    }

    /// The parsed block for hint text `css`, one per distinct text for the
    /// life of the document (`NodeTree::cell_hints`).
    fn shared_hint_block(&self, css: &str) -> Arc<Locked<PropertyDeclarationBlock>> {
        let mut cache = self.tree.cell_hints.lock().unwrap();
        if let Some(block) = cache.get(css) {
            return block.clone();
        }
        let block = Arc::new(
            self.tree
                .guard
                .wrap(crate::dom_impl::parse_inline_style(css)),
        );
        cache.insert(css.to_owned(), block.clone());
        block
    }

    /// Create a RinchNode for a different node in the same tree.
    pub fn with(&self, id: RawNodeId) -> Self {
        Self {
            id,
            tree: self.tree,
        }
    }

    /// The previous sibling element of this node, which is at `at` in its
    /// parent's child list: what `prev_sibling_element` answers, for a caller
    /// that knows the index and so skips the scan for it (#3591).
    pub(crate) fn prev_sibling_element_at(&self, at: usize) -> Option<Self> {
        let parent = &self.tree.nodes[self.node().parent?];
        debug_assert_eq!(parent.children.get(at), Some(&self.id));
        parent.children[..at]
            .iter()
            .rev()
            .find(|&&c| is_matchable_element(&self.tree.nodes[c]))
            .map(|&c| self.with(c))
    }

    /// The next sibling element of this node, at `at` in its parent's child
    /// list: [`Self::prev_sibling_element_at`]'s other side.
    pub(crate) fn next_sibling_element_at(&self, at: usize) -> Option<Self> {
        let parent = &self.tree.nodes[self.node().parent?];
        debug_assert_eq!(parent.children.get(at), Some(&self.id));
        parent.children[at + 1..]
            .iter()
            .find(|&&c| is_matchable_element(&self.tree.nodes[c]))
            .map(|&c| self.with(c))
    }

    /// This node's index in its parent's child list.
    fn index_in_parent(&self) -> Option<usize> {
        let parent = &self.tree.nodes[self.node().parent?];
        parent.children.iter().position(|&c| c == self.id)
    }

    /// Navigate forward by n siblings.
    fn forward(&self, n: usize) -> Option<Self> {
        let parent_id = self.node().parent?;
        let parent = &self.tree.nodes[parent_id];
        let pos = parent.children.iter().position(|&c| c == self.id)?;
        let sibling_id = parent.children.get(pos + n)?;
        Some(self.with(*sibling_id))
    }

    /// Navigate backward by n siblings.
    fn backward(&self, n: usize) -> Option<Self> {
        let parent_id = self.node().parent?;
        let parent = &self.tree.nodes[parent_id];
        let pos = parent.children.iter().position(|&c| c == self.id)?;
        if pos < n {
            return None;
        }
        let sibling_id = parent.children.get(pos - n)?;
        Some(self.with(*sibling_id))
    }
}

impl std::fmt::Debug for RinchNode<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RinchNode").field("id", &self.id).finish()
    }
}

impl PartialEq for RinchNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && std::ptr::eq(self.tree, other.tree)
    }
}

impl std::hash::Hash for RinchNode<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.id);
    }
}

impl Eq for RinchNode<'_> {}

// === NodeInfo trait ===

impl NodeInfo for RinchNode<'_> {
    fn is_element(&self) -> bool {
        matches!(self.node().kind, NodeKind::Element(_))
    }

    fn is_text_node(&self) -> bool {
        matches!(self.node().kind, NodeKind::Text(_))
    }
}

// === TDocument trait ===

impl<'a> TDocument for RinchNode<'a> {
    type ConcreteNode = RinchNode<'a>;

    fn as_node(&self) -> Self::ConcreteNode {
        *self
    }

    fn is_html_document(&self) -> bool {
        true
    }

    fn quirks_mode(&self) -> QuirksMode {
        QuirksMode::NoQuirks
    }

    fn shared_lock(&self) -> &SharedRwLock {
        &self.node().guard
    }
}

// === TShadowRoot trait ===

impl<'a> TShadowRoot for RinchNode<'a> {
    type ConcreteNode = RinchNode<'a>;

    fn as_node(&self) -> Self::ConcreteNode {
        *self
    }

    fn host(&self) -> <Self::ConcreteNode as TNode>::ConcreteElement {
        // Shadow DOM not implemented
        unimplemented!("Shadow DOM not supported")
    }

    fn style_data<'b>(&self) -> Option<&'b style::stylist::CascadeData>
    where
        Self: 'b,
    {
        // Shadow DOM not implemented
        None
    }
}

// === TNode trait ===

impl<'a> TNode for RinchNode<'a> {
    type ConcreteElement = RinchNode<'a>;
    type ConcreteDocument = RinchNode<'a>;
    type ConcreteShadowRoot = RinchNode<'a>;

    fn parent_node(&self) -> Option<Self> {
        self.node().parent.map(|id| self.with(id))
    }

    fn first_child(&self) -> Option<Self> {
        self.node().children.first().map(|&id| self.with(id))
    }

    fn last_child(&self) -> Option<Self> {
        self.node().children.last().map(|&id| self.with(id))
    }

    fn prev_sibling(&self) -> Option<Self> {
        self.backward(1)
    }

    fn next_sibling(&self) -> Option<Self> {
        self.forward(1)
    }

    fn owner_doc(&self) -> Self::ConcreteDocument {
        // Document is always node 0
        self.with(self.tree.root_id)
    }

    fn is_in_document(&self) -> bool {
        true
    }

    fn traversal_parent(&self) -> Option<Self::ConcreteElement> {
        self.parent_node().and_then(|node| node.as_element())
    }

    fn opaque(&self) -> OpaqueNode {
        // The whole packed id on a 64-bit target; the slot alone on a 32-bit one
        // (Stylo identifies a node by it within one restyle, during which no
        // slot is freed).
        OpaqueNode(self.id as usize)
    }

    fn debug_id(self) -> usize {
        self.id as usize
    }

    fn as_element(&self) -> Option<Self::ConcreteElement> {
        match self.node().kind {
            NodeKind::Element(_) => Some(*self),
            _ => None,
        }
    }

    fn as_document(&self) -> Option<Self::ConcreteDocument> {
        match self.node().kind {
            NodeKind::Document => Some(*self),
            _ => None,
        }
    }

    fn as_shadow_root(&self) -> Option<Self::ConcreteShadowRoot> {
        // Shadow DOM not implemented
        None
    }
}

/// An element child as selectors count children: an element, and not a
/// generated pseudo-element box.
fn is_matchable_element(node: &Node) -> bool {
    matches!(node.kind, NodeKind::Element(_)) && !node.is_pseudo_element
}

/// `:empty`: no child element other than a generated pseudo-element box, and
/// no text node with any text. Comments do not count.
pub(crate) fn node_is_empty(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.nodes[id]
        .children
        .iter()
        .all(|&c| !child_defeats_empty(&tree.nodes[c]))
}

/// Whether `node`, as a child, makes its parent not `:empty`.
pub(crate) fn child_defeats_empty(child: &Node) -> bool {
    match &child.kind {
        NodeKind::Element(_) => !child.is_pseudo_element,
        NodeKind::Text(t) => !t.content.is_empty(),
        _ => false,
    }
}

/// Whether some child of `id` other than `except` keeps `id` from being
/// `:empty`.
pub(crate) fn other_children_defeat_empty(
    tree: &NodeTree,
    id: RawNodeId,
    except: RawNodeId,
) -> bool {
    tree.nodes[id]
        .children
        .iter()
        .any(|&c| c != except && child_defeats_empty(&tree.nodes[c]))
}

/// Whether one child change (an insertion, a removal, a text edit) can have
/// flipped `id`'s `:empty`: only if, after it, at most one child keeps `id`
/// from being empty. Anything more and `id` was non-empty before the change
/// and is after it. What keeps a list build under an `:empty` rule from
/// restyling the list (and its subtree) on every row.
pub(crate) fn empty_can_have_flipped(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.nodes[id]
        .children
        .iter()
        .filter(|&&c| child_defeats_empty(&tree.nodes[c]))
        .nth(1)
        .is_none()
}

/// Intern an arbitrary tag name into a `'static` [`BorrowedLocalName`] so stylo's
/// type-selector matching recognizes it. The hardcoded fast-path arms in
/// `local_name` cover the common tags lock-free; this
/// handles the long tail (table cells `td`/`tr`/`th`, custom elements, …) by
/// interning on first use and caching the leaked atom. The set of distinct tag
/// names a document uses is small and finite, so the bounded leak is intentional.
fn intern_local_name(tag: &str) -> &'static BorrowedLocalName {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<String, &'static BorrowedLocalName>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&name) = map.get(tag) {
        return name;
    }
    let leaked: &'static BorrowedLocalName = Box::leak(Box::new(BorrowedLocalName::from(tag)));
    map.insert(tag.to_string(), leaked);
    leaked
}

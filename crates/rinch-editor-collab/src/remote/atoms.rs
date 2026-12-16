//! Leaf atoms (block and inline) and the CRDT ids that tell one atom from
//! another across a remote change.

use rinch_editor_core::Node;

use crate::projection::BlockId;

/// The CRDT block of every **leaf block atom** (an `embed`, a `horizontal_rule`) of
/// the old document and of the converged one, in document order — what proves a
/// leaf block atom is the same atom on both sides, whether its attributes changed
/// or not. Read by `CollabDoc::to_doc_with_atom_ids`; each list is as long as its
/// document has leaf block atoms ([`AtomIds::fits`]).
pub(crate) struct AtomIds<'a> {
    pub(crate) old: &'a [BlockId],
    pub(crate) new: &'a [BlockId],
    /// The identity of every **inline atom** (an `image`, a `hard_break`) of the
    /// old document and the converged one, in document order, when known
    /// ([`InlineIds`]).
    pub(crate) inline: Option<InlineIds<'a>>,
    /// Both documents are known to hold no atom of either kind (#1241): every list
    /// is empty and fits, and no walk counts what the documents hold. Set only from
    /// what the session knows of the old document and a read of the new one, never
    /// guessed.
    pub(crate) none: bool,
}

/// The identity (`crate::atoms`) of every inline atom of the old document and of
/// the converged one, in document order: `None` where it is not known (an atom
/// the model made since the last read). A picture whose attributes a peer changed
/// is the same identity on both sides, and gets `SetNodeAttrStep`s, so a node
/// view drawn for it stays mounted; another identity at its place — a moved,
/// re-inserted or replaced picture — is replaced, and the view remounted. An
/// unknown identity never proves sameness for an attribute change: on doubt the
/// block is replaced.
#[derive(Clone, Copy)]
pub(crate) struct InlineIds<'a> {
    pub(crate) old: &'a [Option<String>],
    pub(crate) new: &'a [Option<String>],
}

impl AtomIds<'_> {
    /// Whether the lists describe `old` and `target`: one id per leaf block atom.
    pub(crate) fn fits(&self, old: &Node, target: &Node) -> bool {
        if self.none {
            return self.old.is_empty() && self.new.is_empty();
        }
        self.old.len() == block_atoms(old) && self.new.len() == block_atoms(target)
    }

    /// The inline identities, when they describe `old` and `target`.
    pub(super) fn inline_fitting(&self, old: &Node, target: &Node) -> Option<InlineIds<'_>> {
        if self.none {
            return self.inline.filter(|i| i.old.is_empty() && i.new.is_empty());
        }
        self.inline
            .filter(|i| i.old.len() == inline_atoms(old) && i.new.len() == inline_atoms(target))
    }
}

/// Whether `node` is an inline atom (an inline leaf that is not text).
pub(super) fn is_inline_atom(node: &Node) -> bool {
    node.is_inline() && node.is_leaf() && !node.is_text()
}

/// How many inline atoms `node` is or holds, in document order.
pub(crate) fn inline_atoms(node: &Node) -> usize {
    if is_inline_atom(node) {
        1
    } else if node.is_leaf() {
        0
    } else {
        node.content().children().iter().map(inline_atoms).sum()
    }
}

/// The inline atoms `node` is or holds, in document order.
pub(crate) fn inline_atom_nodes(node: &Node, out: &mut Vec<Node>) {
    if is_inline_atom(node) {
        out.push(node.clone());
    } else if !node.is_leaf() {
        for child in node.content().children() {
            inline_atom_nodes(child, out);
        }
    }
}

/// Whether `node` holds one inline atom node (`Node::same_ref`) at two places.
pub(super) fn holds_an_inline_atom_twice(node: &Node) -> bool {
    let mut atoms = Vec::new();
    inline_atom_nodes(node, &mut atoms);
    let mut seen = std::collections::HashSet::with_capacity(atoms.len());
    !atoms
        .iter()
        .all(|a| seen.insert(crate::projection::node_key(a)))
}

/// Whether `node` is a leaf block atom (the projection's predicate).
pub(super) fn is_block_atom(node: &Node) -> bool {
    crate::projection::is_leaf_block_atom(node.node_type())
}

/// How many leaf block atoms `node` is or holds.
pub(crate) fn block_atoms(node: &Node) -> usize {
    if is_block_atom(node) {
        1
    } else if node.is_textblock() || node.is_leaf() {
        0 // a textblock's inline content holds no block
    } else {
        node.content().children().iter().map(block_atoms).sum()
    }
}

/// Whether `node` is or holds an atom of either kind.
pub(crate) fn holds_atoms(node: &Node) -> bool {
    is_block_atom(node)
        || is_inline_atom(node)
        || (!node.is_leaf() && node.content().children().iter().any(holds_atoms))
}

/// The leaf block atoms `node` is or holds, in the order [`block_atoms`] counts
/// them (document order).
pub(crate) fn atom_nodes(node: &Node, out: &mut Vec<Node>) {
    if is_block_atom(node) {
        out.push(node.clone());
    } else if !(node.is_textblock() || node.is_leaf()) {
        for child in node.content().children() {
            atom_nodes(child, out);
        }
    }
}

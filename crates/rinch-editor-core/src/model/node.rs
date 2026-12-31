//! The [`Node`] value type: a single node in the persistent document tree.
//!
//! A node is an `Rc`-shared, immutable value. It is either a **text** node
//! (carrying a string + marks) or a **non-text** node (carrying typed attrs and a
//! [`Fragment`] of children). Every edit produces a *new* tree that structurally
//! shares unchanged subtrees with the old one, so cloning a `Node` is a refcount
//! bump and the view can diff two trees by `Rc::ptr_eq` (amendment A12).
//!
//! ## Position space
//!
//! There is exactly one integer position space over the tree (amendment A2 /
//! §3), measured in **Unicode scalar values (chars)** inside text — never bytes,
//! which designs out the audit's byte/char (S3) bug class. A node's
//! [`Node::node_size`] is:
//!
//! - a **text** node: its length in chars;
//! - a **leaf** non-text node (`hr`, `image` — no `content` expression): 1;
//! - any other node: `2 + content.size()` (an open token + content + a close
//!   token).

use crate::EditorError;
use crate::model::{Attrs, Fragment, Mark, NodeType};
use crate::pos::{Pos, ResolvedPos};
use crate::schema::Schema;
use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

mod rebind;

pub(crate) struct NodeInner {
    typ: NodeType,
    attrs: Attrs,
    content: Fragment,
    marks: Vec<Mark>,
    text: Option<Box<str>>,
    /// Length of `text` in chars (0 for non-text). Cached so `node_size` is O(1).
    text_len: usize,
    /// Set once the schema has been found to take `content` in `typ`, marks
    /// included ([`Node::set_checked`]). Neither ever changes, so it holds as long
    /// as the node does.
    checked: Cell<bool>,
}

/// A node in the document tree.
#[derive(Clone)]
pub struct Node(Rc<NodeInner>);

impl Node {
    /// Construct a non-text (branch or atom) node.
    pub(crate) fn new_branch(typ: NodeType, attrs: Attrs, content: Fragment) -> Node {
        debug_assert!(!typ.is_text(), "use new_text for text nodes");
        let attrs = crate::schema::data_attrs::bound_node_data_attrs(typ.spec(), attrs);
        Node(Rc::new(NodeInner {
            typ,
            attrs,
            content,
            marks: Vec::new(),
            text: None,
            text_len: 0,
            checked: Cell::new(false),
        }))
    }

    /// Construct a text node with the given marks.
    pub(crate) fn new_text(typ: NodeType, text: Box<str>, marks: Vec<Mark>) -> Node {
        debug_assert!(typ.is_text(), "new_text requires the `text` node type");
        let text_len = text.chars().count();
        Node(Rc::new(NodeInner {
            typ,
            attrs: Attrs::new(),
            content: Fragment::empty(),
            marks,
            text: Some(text),
            text_len,
            checked: Cell::new(false),
        }))
    }

    /// The node's type handle.
    pub fn node_type(&self) -> &NodeType {
        &self.0.typ
    }

    /// The node's type name (e.g. `"paragraph"`, `"text"`).
    pub fn type_name(&self) -> &str {
        self.0.typ.name()
    }

    /// The node's typed attributes.
    pub fn attrs(&self) -> &Attrs {
        &self.0.attrs
    }

    /// The node's content (children).
    pub fn content(&self) -> &Fragment {
        &self.0.content
    }

    /// The marks applied to this (inline/text) node.
    pub fn marks(&self) -> &[Mark] {
        &self.0.marks
    }

    /// The text of a text node, or `None`.
    pub fn text(&self) -> Option<&str> {
        self.0.text.as_deref()
    }

    /// True if this is a text node.
    pub fn is_text(&self) -> bool {
        self.0.text.is_some()
    }

    /// True for inline node types.
    pub fn is_inline(&self) -> bool {
        self.0.typ.is_inline()
    }

    /// True for block node types.
    pub fn is_block(&self) -> bool {
        self.0.typ.is_block()
    }

    /// True if this type permits no children (text, hr, image, hard_break).
    pub fn is_leaf(&self) -> bool {
        self.0.typ.is_leaf()
    }

    /// True for atom node types (opaque single unit: hr, image).
    pub fn is_atom(&self) -> bool {
        self.0.typ.is_atom()
    }

    /// True if this is a textblock (block-level node with inline content).
    pub fn is_textblock(&self) -> bool {
        self.0.typ.is_textblock()
    }

    /// True if this node already has the given type and attributes — used by
    /// `set_block_type` to skip nodes that need no change. Port of `Node.hasMarkup`
    /// (restricted to type + attrs).
    pub fn has_markup(&self, typ: &NodeType, attrs: &Attrs) -> bool {
        self.0.typ == *typ && self.0.attrs == *attrs
    }

    /// Visit every descendant node whose range overlaps `from..to`, calling
    /// `f(node, pos, parent)` with the node's document position and its parent.
    /// Returning `false` from `f` skips descending into that node's content. Port
    /// of `Node.nodesBetween`.
    pub fn nodes_between<F>(&self, from: usize, to: usize, f: &mut F)
    where
        F: FnMut(&Node, usize, Option<&Node>) -> bool,
    {
        nodes_between_frag(&self.0.content, from, to, 0, Some(self), f);
    }

    /// Number of children.
    pub fn child_count(&self) -> usize {
        self.0.content.child_count()
    }

    /// Child at index `i` (panics if out of range).
    pub fn child(&self, i: usize) -> &Node {
        self.0.content.child(i)
    }

    /// Length of a text node in chars (0 for non-text).
    pub fn text_len(&self) -> usize {
        self.0.text_len
    }

    /// This node's size in the position space (see the module docs).
    pub fn node_size(&self) -> usize {
        if self.is_text() {
            self.0.text_len
        } else if self.0.typ.is_leaf() {
            1
        } else {
            2 + self.0.content.size()
        }
    }

    /// The size of this node's content (0 for leaves).
    pub fn content_size(&self) -> usize {
        self.0.content.size()
    }

    /// Resolve a position (interpreting `self` as the document root) into a
    /// [`ResolvedPos`] giving the path/depth/parent-offset at that position.
    pub fn resolve(&self, pos: Pos) -> Result<ResolvedPos, EditorError> {
        ResolvedPos::resolve(self, pos)
    }

    /// Pointer-identity check — the view-diff fast path.
    pub fn same_ref(&self, other: &Node) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Whether [`Node::set_checked`] was called on this node.
    pub(crate) fn is_checked(&self) -> bool {
        self.0.checked.get()
    }

    /// Note that this node's content passed the schema's check
    /// (`transform::faults`), so that it is not looked at again.
    pub(crate) fn set_checked(&self) {
        self.0.checked.set(true);
    }

    /// True if `self` and `other` have the same type, attrs and marks — i.e. they
    /// differ only (possibly) in content. Used to decide whether two adjacent text
    /// runs may be merged. Port of ProseMirror's `Node.sameMarkup`.
    pub fn same_markup(&self, other: &Node) -> bool {
        self.0.typ == other.0.typ && self.0.attrs == other.0.attrs && self.0.marks == other.0.marks
    }

    /// A copy of this **non-text** node with new content, preserving type, attrs
    /// and marks (the persistent-tree `copy` primitive). The transform engine
    /// builds every new tree out of `copy_with_content` over shared subtrees.
    pub fn copy_with_content(&self, content: Fragment) -> Node {
        debug_assert!(!self.is_text(), "copy_with_content on a text node");
        Node(Rc::new(NodeInner {
            typ: self.0.typ.clone(),
            attrs: self.0.attrs.clone(),
            content,
            marks: self.0.marks.clone(),
            text: None,
            text_len: 0,
            checked: Cell::new(false),
        }))
    }

    /// A copy of this **text** node carrying `text` in place of its own, keeping
    /// the same marks. Port of `TextNode.withText`.
    pub(crate) fn with_text(&self, text: Box<str>) -> Node {
        debug_assert!(self.is_text(), "with_text on a non-text node");
        Node::new_text(self.0.typ.clone(), text, self.0.marks.clone())
    }

    /// Cut this node to a sub-range, slicing its text (text node, char offsets) or
    /// its content (non-text node, content offsets). Port of `Node.cut` /
    /// `TextNode.cut`.
    pub fn cut(&self, from: usize, to: usize) -> Node {
        if self.is_text() {
            if from == 0 && to == self.0.text_len {
                return self.clone();
            }
            let sliced: String = self
                .text()
                .unwrap()
                .chars()
                .skip(from)
                .take(to - from)
                .collect();
            return self.with_text(sliced.into());
        }
        if from == 0 && to == self.content_size() {
            return self.clone();
        }
        self.copy_with_content(self.0.content.cut(from, to))
    }

    /// The node that *starts* at `pos` (or the text node `pos` falls inside),
    /// interpreting `self` as the document root. `None` if `pos` is at the end of a
    /// parent's content. Port of `Node.nodeAt`.
    pub fn node_at(&self, pos: usize) -> Option<Node> {
        let mut node = self.clone();
        let mut pos = pos;
        loop {
            let (index, offset) = node.content().find_index(pos);
            let child = node.content().maybe_child(index)?.clone();
            if offset == pos || child.is_text() {
                return Some(child);
            }
            pos -= offset + 1;
            node = child;
        }
    }

    /// A copy of this node with the given mark list (text node keeps its text,
    /// non-text node keeps its content). Port of `Node.mark`.
    ///
    /// **Public**, unlike its `with_attrs` sibling, and named for the value it
    /// returns rather than for an action it does not perform: it puts marks on a
    /// **non-text** node directly, which [`Schema::text_with_marks`] cannot do
    /// (`Schema::node_from_doc`, under the `serde` feature, can too, but only from a
    /// serialized `DocNode`).
    /// An inline atom carrying a mark — a linked `image` — is built this way, by the
    /// HTML parser here and by the collab adapter rebuilding one out of a CRDT.
    ///
    /// Like `text_with_marks`, it **validates nothing**: the list is stored as given,
    /// whether or not the parent's content allows those marks and whatever its order.
    pub fn with_marks(&self, marks: Vec<Mark>) -> Node {
        if self.is_text() {
            Node::new_text(self.0.typ.clone(), self.0.text.clone().unwrap(), marks)
        } else {
            Node(Rc::new(NodeInner {
                typ: self.0.typ.clone(),
                attrs: self.0.attrs.clone(),
                content: self.0.content.clone(),
                marks,
                text: None,
                text_len: 0,
                checked: Cell::new(false),
            }))
        }
    }

    /// Re-home this node (and its subtree) onto `schema`: match each node and
    /// mark type by **name** against `schema`'s own interned `NodeType`/
    /// `MarkType` handles, recursively, and rebuild through them. Needed
    /// because `NodeType`/`MarkType` equality is `Rc::ptr_eq`
    /// (`model/types.rs`) — a node or mark built by a *different* `Schema`
    /// instance never compares equal to one this schema builds, even one
    /// built from an identical spec (e.g. another call to
    /// `Schema::starter_kit()`), however many fields match.
    ///
    /// This is what [`EditorHandle::load_doc`](crate) must call before
    /// installing a caller-supplied `Node` (#440): without it, a document
    /// handed to one editor by another (`b.load_doc(a.doc())`, the documented
    /// move-content-between-editors pair) carries marks the receiving
    /// schema's `is_mark_active`/`Transform::add_mark` can never recognize as
    /// present, so `toggleBold` over already-bold text takes the *add* branch
    /// and the run ends up carrying two `bold` marks — silent corruption, not
    /// a no-op.
    ///
    /// Returns [`EditorError::SchemaValidation`] for a node or mark type
    /// `schema` does not know by name — the same validation
    /// `Schema::node_from_doc` applies to the wire format, without the JSON
    /// round trip. A subtree whose types already belong to `schema` (the
    /// overwhelmingly common case: every normal `load_doc` of a document the
    /// handle itself produced, and the collaboration guest join, which
    /// already projects through the receiving schema) costs one pointer
    /// comparison per node and mark and returns via cheap `Rc` clone with no
    /// reallocation — only a genuinely foreign subtree pays a rebuild.
    pub fn rebind(&self, schema: &Schema) -> Result<Node, EditorError> {
        rebind::rebind(schema, self)
    }

    /// A copy of this **non-text** node with replaced attrs, keeping content and
    /// marks. The attr-step primitive.
    pub(crate) fn with_attrs(&self, attrs: Attrs) -> Node {
        debug_assert!(!self.is_text(), "with_attrs on a text node");
        let attrs = crate::schema::data_attrs::bound_node_data_attrs(self.0.typ.spec(), attrs);
        Node(Rc::new(NodeInner {
            typ: self.0.typ.clone(),
            attrs,
            content: self.0.content.clone(),
            marks: self.0.marks.clone(),
            text: None,
            text_len: 0,
            checked: Cell::new(false),
        }))
    }

    /// Extract a `Slice` of the content between two positions (interpreting
    /// `self` as the document root), recording the open depths at each end. Port of
    /// `Node.slice`. Used by `ReplaceStep::invert` to recover the replaced content.
    pub fn slice(&self, from: usize, to: usize) -> Result<crate::model::Slice, EditorError> {
        use crate::model::Slice;
        if from == to {
            return Ok(Slice::empty());
        }
        let r_from = self.resolve(Pos(from))?;
        let r_to = self.resolve(Pos(to))?;
        let depth = r_from.shared_depth(Pos(to));
        let start = r_from.start(depth);
        let node = r_from.node(depth);
        let content = node.content().cut(from - start, to - start);
        Ok(Slice::new(
            content,
            r_from.depth() - depth,
            r_to.depth() - depth,
        ))
    }
}

/// Recursive worker for [`Node::nodes_between`].
fn nodes_between_frag<F>(
    frag: &Fragment,
    from: usize,
    to: usize,
    node_start: usize,
    parent: Option<&Node>,
    f: &mut F,
) where
    F: FnMut(&Node, usize, Option<&Node>) -> bool,
{
    let mut pos = 0usize;
    for child in frag.children() {
        if pos >= to {
            break;
        }
        let end = pos + child.node_size();
        if end > from {
            let descend = f(child, node_start + pos, parent) && child.content_size() > 0;
            if descend {
                let start = pos + 1;
                nodes_between_frag(
                    child.content(),
                    from.saturating_sub(start),
                    (to.saturating_sub(start)).min(child.content_size()),
                    node_start + start,
                    Some(child),
                    f,
                );
            }
        }
        pos = end;
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
            || (self.0.typ == other.0.typ
                && self.0.attrs == other.0.attrs
                && self.0.text == other.0.text
                && self.0.marks == other.0.marks
                && self.0.content == other.0.content)
    }
}
impl Eq for Node {}

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(t) = self.text() {
            if self.0.marks.is_empty() {
                write!(f, "text({t:?})")
            } else {
                let names: Vec<&str> = self.0.marks.iter().map(Mark::type_name).collect();
                write!(f, "text({t:?}, marks={names:?})")
            }
        } else if self.0.content.is_empty() {
            write!(f, "{}", self.type_name())
        } else {
            write!(f, "{}({:?})", self.type_name(), self.0.content)
        }
    }
}

/// Document-building factory methods on the schema. These are the only way to
/// mint a [`Node`]: the schema owns the type handles every node references.
///
/// M1 note: `branch`/`node` do **not** validate content against the schema —
/// validation happens at the `Step` boundary in M2. They are for constructing
/// initial/test documents.
impl Schema {
    /// Create a text node (no marks).
    ///
    /// Returns `Err(UnknownNodeType("text"))` if the schema has no `text` node
    /// type — fallible (not a panic) because a custom schema may legitimately omit
    /// it (e.g. a structural-only schema).
    pub fn text(&self, text: &str) -> Result<Node, EditorError> {
        self.text_with_marks(text, Vec::new())
    }

    /// Create a text node carrying `marks`.
    pub fn text_with_marks(&self, text: &str, marks: Vec<Mark>) -> Result<Node, EditorError> {
        let typ = self
            .node_type("text")
            .ok_or_else(|| EditorError::UnknownNodeType("text".to_string()))?
            .clone();
        Ok(Node::new_text(typ, text.into(), marks))
    }

    /// Create a non-text node of `type_name` with `attrs` and `content`.
    ///
    /// Named `create_node` (not `node`) to avoid colliding with
    /// [`Schema::node`], which looks up a `NodeSpec`.
    pub fn create_node(
        &self,
        type_name: &str,
        attrs: Attrs,
        content: Fragment,
    ) -> Result<Node, EditorError> {
        let typ = self
            .node_type(type_name)
            .ok_or_else(|| EditorError::UnknownNodeType(type_name.to_string()))?
            .clone();
        Ok(Node::new_branch(typ, attrs, content))
    }

    /// Convenience: a non-text node with default (empty) attrs.
    pub fn branch(&self, type_name: &str, content: Fragment) -> Result<Node, EditorError> {
        self.create_node(type_name, Attrs::new(), content)
    }
}

#[cfg(test)]
mod tests;

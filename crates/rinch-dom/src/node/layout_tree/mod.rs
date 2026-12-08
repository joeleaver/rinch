//! [`LayoutTree`]: rinch's own layout tree, kept beside Taffy's.
//!
//! The layout tree is not the DOM tree. `display: contents` elements are
//! spliced out, an inline run beside blocks is wrapped in an anonymous block
//! box, an IFC root's inline content is detached (its lines are measured on
//! the root, or on a measure leaf no DOM node stands for), out-of-flow boxes
//! inside inlines are hoisted to the IFC root, table rows are `contents`,
//! and atomic inlines are laid out as roots of their own. Until stage 1 of
//! `docs/design/taffy-own-storage.md`, that shape existed only as Taffy's
//! edges. Now rinch holds it too, in [`LayoutBoxes`]: each box's layout
//! parent, its layout children and its node context, by [`LayoutBoxId`].
//!
//! **One choke point.** `NodeTree::taffy` is this type, and it gives out
//! Taffy only as `&TaffyTree` (through `Deref`): every edit of a Taffy edge
//! goes through a method here that makes it on both trees, so no structure
//! code can change one and forget the other. The shape reads (`parent`,
//! `children`, `child_count`, `child_at_index`) and the context reads are
//! answered from rinch's side table; the same names on Taffy are shadowed.
//! Each Taffy node's context is its [`LayoutBoxId`] (eight bytes, where the
//! [`NodeContext`] it carried was sixteen), so a Taffy id leads back to its
//! box, and the measure functions get the box's [`NodeContext`] from the
//! side table.
//!
//! **Layout runs over rinch's side.** Since stage 3, Taffy's algorithms lay
//! the tree out through [`view::LayoutView`], over the boxes' child lists,
//! with each box's cache and unrounded layout in the side table
//! ([`results::BoxLayoutState`]); `TaffyTree` still holds the styles (and,
//! unused, its own layout slots) until stage 4 removes it. The layout reads
//! (`layout`, `unrounded_layout`, `dirty`) are shadowed like the shape
//! reads, so every reader reads rinch's state, and every edit that dirties
//! a Taffy node dirties its box the same way.
//!
//! `RinchDocument::layout_tree_violations` checks after every layout under
//! `RINCH_TREE_CHECK` that the two trees agree edge for edge, that every
//! Taffy node is a box, and that `Node::taffy_id` and
//! `IfcState::ifc_measure_leaves` name the boxes' Taffy nodes.

mod box_id;
mod boxes;
mod check;
mod overrides;
mod results;
mod styles;
mod view;

pub use box_id::{LayoutBoxId, LayoutBoxKind};
pub(crate) use boxes::LayoutBox;
use boxes::LayoutBoxes;
pub use overrides::{OverrideSource, StyleOverrides};

use super::NodeContext;

/// Taffy's tree, and rinch's layout tree beside it (see the module docs).
#[derive(Debug)]
pub struct LayoutTree {
    /// The Taffy tree. Each node's context is the box it lays out.
    taffy: taffy::TaffyTree<LayoutBoxId>,
    /// The layout tree's boxes.
    boxes: LayoutBoxes,
    /// What each box's stored Taffy style holds beyond its base (see
    /// [`overrides`]), for the few boxes that hold anything: most hold
    /// nothing, so a map costs them no bytes.
    overrides: rustc_hash::FxHashMap<LayoutBoxId, Box<StyleOverrides>>,
}

/// Taffy, to read. There is deliberately no `DerefMut`: an edit goes
/// through [`LayoutTree`]'s own methods.
impl std::ops::Deref for LayoutTree {
    type Target = taffy::TaffyTree<LayoutBoxId>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.taffy
    }
}

#[cold]
#[inline(never)]
#[track_caller]
fn not_a_box(node: taffy::NodeId) -> ! {
    panic!("Taffy node {node:?} is not a box of the layout tree")
}

impl Default for LayoutTree {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutTree {
    /// An empty tree.
    pub fn new() -> Self {
        Self {
            taffy: taffy::TaffyTree::new(),
            boxes: LayoutBoxes::default(),
            overrides: rustc_hash::FxHashMap::default(),
        }
    }

    /// Taffy's tree itself, for the check that compares it with rinch's.
    pub fn raw(&self) -> &taffy::TaffyTree<LayoutBoxId> {
        &self.taffy
    }

    /// How many boxes the layout tree holds (equal to Taffy's node count).
    pub fn box_count(&self) -> usize {
        self.boxes.len()
    }

    /// Every box, in no particular order.
    pub(crate) fn boxes(&self) -> impl Iterator<Item = &LayoutBox> + '_ {
        self.boxes.iter()
    }

    /// Every node slot's box, an earlier generation's included: for the
    /// check.
    pub(crate) fn slot_boxes(&self) -> impl Iterator<Item = &LayoutBox> + '_ {
        self.boxes.slot_entries()
    }

    // ---- Boxes and Taffy ids -------------------------------------------

    /// The box Taffy node `node` lays out; `None` for a removed node.
    #[inline]
    pub fn box_of(&self, node: taffy::NodeId) -> Option<LayoutBoxId> {
        let id = *self.taffy.get_node_context(node)?;
        // `TaffyTree::remove` leaves the removed node's context in Taffy's
        // map, so the box must still be laid out by `node`.
        (self.boxes.get(id)?.taffy == node).then_some(id)
    }

    #[inline]
    #[track_caller]
    fn expect_box(&self, node: taffy::NodeId) -> LayoutBoxId {
        match self.box_of(node) {
            Some(id) => id,
            None => not_a_box(node),
        }
    }

    /// The Taffy node laying box `id` out.
    #[inline]
    pub fn taffy_of(&self, id: LayoutBoxId) -> Option<taffy::NodeId> {
        self.boxes.get(id).map(|b| b.taffy)
    }

    #[inline]
    #[track_caller]
    fn expect_taffy(&self, id: LayoutBoxId) -> taffy::NodeId {
        match self.boxes.get(id) {
            Some(b) => b.taffy,
            None => panic!("{id:?} is listed in the layout tree but is not in it"),
        }
    }

    // ---- The shape, read from rinch's side -----------------------------

    /// Box `id`'s layout parent.
    pub fn layout_parent(&self, id: LayoutBoxId) -> Option<LayoutBoxId> {
        self.boxes.get(id)?.parent.some()
    }

    /// Box `id`'s layout children, in order (empty for a box not in the
    /// tree).
    pub fn layout_children(&self, id: LayoutBoxId) -> &[LayoutBoxId] {
        self.boxes.get(id).map_or(&[], |b| &b.children)
    }

    /// The Taffy node of `node`'s layout parent, read from rinch's tree
    /// (shadows `TaffyTree::parent`, and panics as it does on a node not in
    /// the tree).
    #[track_caller]
    pub fn parent(&self, node: taffy::NodeId) -> Option<taffy::NodeId> {
        let id = self.expect_box(node);
        let parent = self.boxes.get(id).and_then(|b| b.parent.some())?;
        Some(self.expect_taffy(parent))
    }

    /// The Taffy nodes of `node`'s layout children, read from rinch's tree
    /// (shadows `TaffyTree::children`).
    #[track_caller]
    pub fn children(&self, node: taffy::NodeId) -> taffy::TaffyResult<Vec<taffy::NodeId>> {
        let id = self.expect_box(node);
        Ok(self
            .layout_children(id)
            .iter()
            .map(|&c| self.expect_taffy(c))
            .collect())
    }

    /// How many layout children `node` has (shadows Taffy's
    /// `TraversePartialTree::child_count`).
    #[track_caller]
    pub fn child_count(&self, node: taffy::NodeId) -> usize {
        self.layout_children(self.expect_box(node)).len()
    }

    /// `node`'s layout child at `index` (shadows
    /// `TaffyTree::child_at_index`).
    #[track_caller]
    pub fn child_at_index(
        &self,
        node: taffy::NodeId,
        index: usize,
    ) -> taffy::TaffyResult<taffy::NodeId> {
        let children = self.layout_children(self.expect_box(node));
        match children.get(index) {
            Some(&c) => Ok(self.expect_taffy(c)),
            None => Err(taffy::TaffyError::ChildIndexOutOfBounds {
                parent: node,
                child_index: index,
                child_count: children.len(),
            }),
        }
    }

    // ---- Node contexts, held by rinch -----------------------------------

    /// Box `id`'s context.
    #[inline]
    pub fn context_of(&self, id: LayoutBoxId) -> Option<&NodeContext> {
        self.boxes.context(id)
    }

    /// The context of the box Taffy node `node` lays out (shadows
    /// `TaffyTree::get_node_context`).
    #[inline]
    pub fn get_node_context(&self, node: taffy::NodeId) -> Option<&NodeContext> {
        self.boxes.context(self.box_of(node)?)
    }

    /// That context, to change in place: Taffy's cache is left alone.
    #[inline]
    pub fn get_node_context_mut(&mut self, node: taffy::NodeId) -> Option<&mut NodeContext> {
        let id = self.box_of(node)?;
        self.boxes.context_mut(id)
    }

    /// Set the context of `node`'s box and mark `node` dirty, as
    /// `TaffyTree::set_node_context` does: its measure is a different one.
    pub fn set_node_context(
        &mut self,
        node: taffy::NodeId,
        context: Option<NodeContext>,
    ) -> taffy::TaffyResult<()> {
        let id = self.expect_box(node);
        self.taffy.mark_dirty(node)?;
        self.boxes.set_context(id, context);
        self.boxes.mark_dirty(id);
        Ok(())
    }

    // ---- Edits, made on both trees -------------------------------------

    /// Make box `id`, laid out by a new childless Taffy node with `style`,
    /// measured with `context`.
    pub fn new_box(
        &mut self,
        id: LayoutBoxId,
        style: taffy::Style,
        context: Option<NodeContext>,
    ) -> taffy::TaffyResult<taffy::NodeId> {
        // `remove` drops a box's overrides with it; a new box under the same
        // id starts with none.
        debug_assert!(
            !self.overrides.contains_key(&id),
            "{id:?} is built again with the overrides of a box never removed"
        );
        let node = self.taffy.new_leaf_with_context(style, id)?;
        self.boxes.insert(id, node, context);
        Ok(node)
    }

    /// Append `child` to `parent`'s children (`TaffyTree::add_child`, whose
    /// quirk it keeps: a child another parent lists stays listed there).
    pub fn add_child(
        &mut self,
        parent: taffy::NodeId,
        child: taffy::NodeId,
    ) -> taffy::TaffyResult<()> {
        let (p, c) = (self.expect_box(parent), self.expect_box(child));
        self.taffy.add_child(parent, child)?;
        self.boxes.add_child(p, c);
        Ok(())
    }

    /// Insert `child` at `index` of `parent`'s children
    /// (`TaffyTree::insert_child_at_index`, which refuses an index past the
    /// end).
    pub fn insert_child_at_index(
        &mut self,
        parent: taffy::NodeId,
        index: usize,
        child: taffy::NodeId,
    ) -> taffy::TaffyResult<()> {
        let (p, c) = (self.expect_box(parent), self.expect_box(child));
        self.taffy.insert_child_at_index(parent, index, child)?;
        self.boxes.insert_child_at(p, index, c);
        Ok(())
    }

    /// Make `children` exactly `parent`'s children, each leaving its old
    /// parent (`TaffyTree::set_children`).
    pub fn set_children(
        &mut self,
        parent: taffy::NodeId,
        children: &[taffy::NodeId],
    ) -> taffy::TaffyResult<()> {
        let p = self.expect_box(parent);
        let boxes: Vec<LayoutBoxId> = children.iter().map(|&c| self.expect_box(c)).collect();
        self.taffy.set_children(parent, children)?;
        self.boxes.set_children(p, &boxes);
        Ok(())
    }

    /// Detach `child` from `parent` (`TaffyTree::remove_child`).
    pub fn remove_child(
        &mut self,
        parent: taffy::NodeId,
        child: taffy::NodeId,
    ) -> taffy::TaffyResult<taffy::NodeId> {
        let (p, c) = (self.expect_box(parent), self.expect_box(child));
        let removed = self.taffy.remove_child(parent, child)?;
        self.boxes.remove_child(p, c);
        Ok(removed)
    }

    /// Remove `node` and its box; its children are detached, not removed
    /// (`TaffyTree::remove`).
    pub fn remove(&mut self, node: taffy::NodeId) -> taffy::TaffyResult<taffy::NodeId> {
        let id = self.expect_box(node);
        let removed = self.taffy.remove(node)?;
        self.boxes.remove(id);
        self.overrides.remove(&id);
        Ok(removed)
    }

    // ---- Dirtying and laying out -----------------------------------------

    /// Mark the box `node` lays out, and its ancestors, as needing layout
    /// (`TaffyTree::mark_dirty`, made on both trees).
    #[inline]
    #[track_caller]
    pub fn mark_dirty(&mut self, node: taffy::NodeId) -> taffy::TaffyResult<()> {
        let id = self.expect_box(node);
        self.taffy.mark_dirty(node)?;
        self.boxes.mark_dirty(id);
        Ok(())
    }

    /// Lay out the subtree under `root` (`TaffyTree::
    /// compute_layout_with_block_measure`, run over rinch's own boxes by
    /// [`view::LayoutView`]): each childless box is measured with
    /// `measure`, handed its `TaffyTree` node and its context, and
    /// `places_floats` says which leaves place the floats right before
    /// them. Each box's parent rounding origin is recorded after, so its
    /// rounded layout reads as `round_layout` would have left it.
    pub fn compute_layout_with_block_measure<M, P>(
        &mut self,
        root: taffy::NodeId,
        available_space: taffy::Size<taffy::AvailableSpace>,
        measure: M,
        places_floats: P,
    ) -> taffy::TaffyResult<()>
    where
        M: FnMut(
            taffy::LayoutInput,
            taffy::NodeId,
            Option<&NodeContext>,
            &taffy::Style,
            Option<&mut taffy::BlockContext<'_>>,
        ) -> taffy::LayoutOutput,
        P: Fn(taffy::NodeId, Option<&NodeContext>) -> bool,
    {
        let root_box = self.expect_box(root);
        let mut view = view::LayoutView {
            taffy: &self.taffy,
            boxes: &mut self.boxes,
            measure,
            places_floats,
        };
        taffy::compute_root_layout(&mut view, root_box.view_node(), available_space);
        view::record_rounding_origins(&mut self.boxes, root_box, taffy::Point::ZERO);
        Ok(())
    }

    /// The same compute run by `TaffyTree` over its own storage, as rinch
    /// laid out before stage 3: for the tests that check the two agree.
    #[cfg(test)]
    pub(crate) fn compute_layout_with_taffy_tree<M, P>(
        &mut self,
        root: taffy::NodeId,
        available_space: taffy::Size<taffy::AvailableSpace>,
        mut measure: M,
        places_floats: P,
    ) -> taffy::TaffyResult<()>
    where
        M: FnMut(
            taffy::LayoutInput,
            taffy::NodeId,
            Option<&NodeContext>,
            &taffy::Style,
            Option<&mut taffy::BlockContext<'_>>,
        ) -> taffy::LayoutOutput,
        P: Fn(taffy::NodeId, Option<&NodeContext>) -> bool,
    {
        let boxes = &self.boxes;
        self.taffy.compute_layout_with_block_measure(
            root,
            available_space,
            |inputs, node, id: Option<&mut LayoutBoxId>, style, block_ctx| {
                let context = id.and_then(|id| boxes.context(*id));
                measure(inputs, node, context, style, block_ctx)
            },
            |node, id: Option<&LayoutBoxId>| {
                places_floats(node, id.and_then(|id| boxes.context(*id)))
            },
        )
    }
}

#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;

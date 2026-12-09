//! A `TaffyTree` built beside a [`LayoutTree`], in the tests only.
//!
//! Until stage 4 of `docs/design/taffy-own-storage.md` rinch kept Taffy's
//! own tree beside its layout tree and edited both. Stage 4 removed it from
//! the build; the tests keep the comparison that showed the layout tree
//! edits and lays out as `TaffyTree` does. [`Mirrored`] makes each edit on
//! both trees, and reads `TaffyTree`'s answers back in the layout tree's
//! ids, so a test compares the two directly.

use std::collections::HashMap;

use taffy::{NodeId, TaffyTree};

use super::{LayoutBoxId, LayoutResult, LayoutTree};
use crate::node::NodeContext;

/// A layout tree and a `TaffyTree` edited alike. Reads of the layout tree
/// go through `Deref`; edits through the methods here, which make them on
/// both. Each `TaffyTree` node holds its box's context, as the layout tree
/// does.
pub(crate) struct Mirrored {
    /// The layout tree under test.
    pub(crate) tree: LayoutTree,
    /// The oracle.
    pub(crate) taffy: TaffyTree<NodeContext>,
    /// Each box's `TaffyTree` node, by the box's Taffy id.
    theirs: HashMap<NodeId, NodeId>,
    /// The way back.
    ours: HashMap<NodeId, NodeId>,
}

impl std::ops::Deref for Mirrored {
    type Target = LayoutTree;

    fn deref(&self) -> &LayoutTree {
        &self.tree
    }
}

impl Mirrored {
    /// Two empty trees.
    pub(crate) fn new() -> Self {
        Self {
            tree: LayoutTree::new(),
            taffy: TaffyTree::new(),
            theirs: HashMap::new(),
            ours: HashMap::new(),
        }
    }

    /// `node`'s `TaffyTree` node.
    #[track_caller]
    pub(crate) fn theirs(&self, node: NodeId) -> NodeId {
        self.theirs[&node]
    }

    /// The box a `TaffyTree` node stands for.
    #[track_caller]
    pub(crate) fn ours(&self, node: NodeId) -> NodeId {
        self.ours[&node]
    }

    /// Every box's id by its `TaffyTree` node, for a measure handed the
    /// `TaffyTree`'s ids of the floats pending for it.
    pub(crate) fn ours_by_theirs(&self) -> HashMap<NodeId, NodeId> {
        self.ours.clone()
    }

    /// `TaffyTree`'s parent of `node`, as a box.
    pub(crate) fn their_parent(&self, node: NodeId) -> Option<NodeId> {
        self.taffy.parent(self.theirs(node)).map(|p| self.ours(p))
    }

    /// `TaffyTree`'s children of `node`, as boxes.
    pub(crate) fn their_children(&self, node: NodeId) -> Vec<NodeId> {
        let children = self.taffy.children(self.theirs(node)).unwrap();
        children.into_iter().map(|c| self.ours(c)).collect()
    }

    /// Whether `TaffyTree` holds `node` dirty.
    pub(crate) fn their_dirty(&self, node: NodeId) -> bool {
        self.taffy.dirty(self.theirs(node)).unwrap()
    }

    /// `TaffyTree`'s rounded layout of `node`.
    pub(crate) fn their_layout(&self, node: NodeId) -> taffy::Layout {
        self.taffy.layout(self.theirs(node)).unwrap()
    }

    /// `TaffyTree`'s unrounded layout of `node`.
    pub(crate) fn their_unrounded_layout(&self, node: NodeId) -> taffy::Layout {
        *self.taffy.unrounded_layout(self.theirs(node))
    }

    /// `TaffyTree`'s style of `node`.
    pub(crate) fn their_style(&self, node: NodeId) -> &taffy::Style {
        self.taffy.style(self.theirs(node)).unwrap()
    }

    /// [`LayoutTree::new_box`], and a `TaffyTree` leaf beside it.
    pub(crate) fn new_box(
        &mut self,
        id: LayoutBoxId,
        style: taffy::Style,
        context: Option<NodeContext>,
    ) -> LayoutResult<NodeId> {
        let node = self.tree.new_box(id, style.clone(), context.clone())?;
        let theirs = self.taffy.new_leaf(style).unwrap();
        if let Some(context) = context {
            self.taffy.set_node_context(theirs, Some(context)).unwrap();
        }
        // A new leaf is dirty; setting its context keeps it so.
        self.theirs.insert(node, theirs);
        self.ours.insert(theirs, node);
        Ok(node)
    }

    /// [`LayoutTree::add_child`] on both.
    pub(crate) fn add_child(&mut self, parent: NodeId, child: NodeId) -> LayoutResult<()> {
        self.taffy
            .add_child(self.theirs(parent), self.theirs(child))
            .unwrap();
        self.tree.add_child(parent, child)
    }

    /// [`LayoutTree::insert_child_at_index`] on both, which refuse alike.
    pub(crate) fn insert_child_at_index(
        &mut self,
        parent: NodeId,
        index: usize,
        child: NodeId,
    ) -> LayoutResult<()> {
        let theirs =
            self.taffy
                .insert_child_at_index(self.theirs(parent), index, self.theirs(child));
        let ours = self.tree.insert_child_at_index(parent, index, child);
        assert_eq!(
            ours.is_ok(),
            theirs.is_ok(),
            "{ours:?} where Taffy {theirs:?}"
        );
        ours
    }

    /// [`LayoutTree::set_children`] on both.
    pub(crate) fn set_children(&mut self, parent: NodeId, children: &[NodeId]) -> LayoutResult<()> {
        let theirs: Vec<NodeId> = children.iter().map(|&c| self.theirs(c)).collect();
        self.taffy
            .set_children(self.theirs(parent), &theirs)
            .unwrap();
        self.tree.set_children(parent, children)
    }

    /// [`LayoutTree::remove_child`] on both.
    pub(crate) fn remove_child(&mut self, parent: NodeId, child: NodeId) -> LayoutResult<NodeId> {
        self.taffy
            .remove_child(self.theirs(parent), self.theirs(child))
            .unwrap();
        self.tree.remove_child(parent, child)
    }

    /// [`LayoutTree::remove`] on both.
    pub(crate) fn remove(&mut self, node: NodeId) -> LayoutResult<NodeId> {
        let theirs = self.theirs.remove(&node).unwrap();
        self.ours.remove(&theirs);
        self.taffy.remove(theirs).unwrap();
        self.tree.remove(node)
    }

    /// [`LayoutTree::mark_dirty`] on both.
    pub(crate) fn mark_dirty(&mut self, node: NodeId) -> LayoutResult<()> {
        self.taffy.mark_dirty(self.theirs(node)).unwrap();
        self.tree.mark_dirty(node)
    }

    /// [`LayoutTree::set_base_style`], and `TaffyTree::set_style`.
    pub(crate) fn set_base_style(&mut self, node: NodeId, style: taffy::Style) -> LayoutResult<()> {
        self.taffy
            .set_style(self.theirs(node), style.clone())
            .unwrap();
        self.tree.set_base_style(node, style)
    }

    /// [`LayoutTree::override_style`] on both: `TaffyTree` is written only
    /// when ours wrote, as an override equal to the stored style writes
    /// nothing and marks nothing dirty.
    pub(crate) fn override_style(
        &mut self,
        node: NodeId,
        source: super::OverrideSource,
        style: taffy::Style,
    ) -> LayoutResult<bool> {
        let wrote = self.tree.override_style(node, source, style.clone())?;
        if wrote {
            self.taffy.set_style(self.theirs(node), style).unwrap();
        }
        Ok(wrote)
    }

    /// [`LayoutTree::set_pinned_style`] on both.
    pub(crate) fn set_pinned_style(
        &mut self,
        node: NodeId,
        style: taffy::Style,
    ) -> LayoutResult<()> {
        self.taffy
            .set_style(self.theirs(node), style.clone())
            .unwrap();
        self.tree.set_pinned_style(node, style)
    }

    /// [`LayoutTree::restore_pinned_style`] on both.
    pub(crate) fn restore_pinned_style(
        &mut self,
        node: NodeId,
        style: taffy::Style,
    ) -> LayoutResult<()> {
        self.taffy
            .set_style(self.theirs(node), style.clone())
            .unwrap();
        self.tree.restore_pinned_style(node, style)
    }

    /// [`LayoutTree::set_node_context`] on both.
    pub(crate) fn set_node_context(
        &mut self,
        node: NodeId,
        context: Option<NodeContext>,
    ) -> LayoutResult<()> {
        self.taffy
            .set_node_context(self.theirs(node), context.clone())
            .unwrap();
        self.tree.set_node_context(node, context)
    }

    /// Lay `root` out with `TaffyTree`'s own compute, as rinch did before
    /// stage 3: `measure` and `places_floats` are handed the box's id, not
    /// the `TaffyTree` node's.
    pub(crate) fn compute_with_taffy_tree<M, P>(
        &mut self,
        root: NodeId,
        available_space: taffy::Size<taffy::AvailableSpace>,
        mut measure: M,
        places_floats: P,
    ) where
        M: FnMut(
            taffy::LayoutInput,
            NodeId,
            Option<&NodeContext>,
            &taffy::Style,
            Option<&mut taffy::BlockContext<'_>>,
        ) -> taffy::LayoutOutput,
        P: Fn(NodeId, Option<&NodeContext>) -> bool,
    {
        let ours = &self.ours;
        self.taffy
            .compute_layout_with_block_measure(
                self.theirs[&root],
                available_space,
                |inputs, node, context, style, block_ctx| {
                    measure(inputs, ours[&node], context.map(|c| &*c), style, block_ctx)
                },
                |node, context| places_floats(ours[&node], context),
            )
            .unwrap();
    }
}

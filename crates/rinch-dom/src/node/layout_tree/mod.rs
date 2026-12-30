//! [`LayoutTree`]: rinch's layout tree, the tree Taffy's algorithms lay out.
//!
//! The layout tree is not the DOM tree. `display: contents` elements are
//! spliced out, an inline run beside blocks is wrapped in an anonymous block
//! box, an IFC root's inline content is detached (its lines are measured on
//! the root, or on a measure leaf no DOM node stands for), out-of-flow boxes
//! inside inlines are hoisted to the IFC root, table rows are `contents`,
//! and atomic inlines are laid out as roots of their own. [`LayoutBoxes`]
//! holds that shape: each box's layout parent, its layout children, its
//! node context, its Taffy style and its layout state, by [`LayoutBoxId`].
//!
//! **Taffy ids are box ids.** Taffy's algorithms name a box by a
//! [`taffy::NodeId`]; here that id is the box's [`LayoutBoxId`]'s bits
//! (`LayoutBoxId::view_node`), so the way from an id to its box is an index
//! into the slot table, with nothing to look up. The rest of rinch-dom
//! names boxes the same way (`taffy_of_node`, the measure's node argument),
//! through the methods here, which keep the names Taffy's `TaffyTree` gave
//! them (`parent`, `children`, `style`, `layout`, `mark_dirty`, …).
//!
//! **No `TaffyTree`.** Until stage 4 of `docs/design/taffy-own-storage.md`
//! rinch kept Taffy's own tree beside this one, editing both; stage 3 moved
//! the compute onto [`view::LayoutView`], and stage 4 removed the Taffy
//! tree. The edits still follow `TaffyTree`'s step for step, quirks and
//! dirty marking included, and the tests check them, and the layouts they
//! lead to, against a `TaffyTree` built beside the tree in the test only
//! (`oracle`).
//!
//! **No ids beside it.** A node keeps no id of its box, and an IFC root none
//! of its measure leaf: both are named by the node's id
//! ([`LayoutBoxId::node`], [`LayoutBoxId::measure_leaf`]), and whether one
//! exists is whether the tree holds it ([`LayoutTree::taffy_of_node`],
//! [`LayoutTree::measure_leaf_of`]).
//!
//! `NodeTree::layout_tree_violations` checks after every layout under
//! `RINCH_TREE_CHECK` that the boxes' links agree, and that no box outlives
//! the node it is named by.

mod box_id;
mod boxes;
mod check;
mod error;
mod measure_log;
mod overrides;
mod results;
mod stored_style;
mod styles;
mod view;

pub use box_id::{LayoutBoxId, LayoutBoxKind};
pub(crate) use boxes::LayoutBox;
use boxes::LayoutBoxes;
pub use error::{LayoutError, LayoutResult};
pub(crate) use measure_log::MeasureLog;
pub use overrides::{OverrideSource, StyleOverrides};
pub(crate) use view::LeafFacts;

use super::{NodeContext, RawNodeId};

/// Rinch's layout tree (see the module docs).
#[derive(Debug, Default)]
pub struct LayoutTree {
    /// The layout tree's boxes.
    boxes: LayoutBoxes,
    /// What each box's stored Taffy style holds beyond its base (see
    /// [`overrides`]), for the few boxes that hold anything: most hold
    /// nothing, so a map costs them no bytes.
    overrides: rustc_hash::FxHashMap<LayoutBoxId, Box<StyleOverrides>>,
    /// Whether the next compute's measures are logged (#3313): set by the
    /// root compute around its call, the only compute whose measure
    /// function a text write's check runs again.
    logs_measures: bool,
}

#[cold]
#[inline(never)]
#[track_caller]
fn not_a_box(node: taffy::NodeId) -> ! {
    panic!(
        "{:?} is not a box of the layout tree",
        LayoutBoxId::of_view_node(node)
    )
}

impl LayoutTree {
    /// An empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many boxes the layout tree holds.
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

    /// The box Taffy id `node` names; `None` when there is no such box (a
    /// removed one, or an earlier generation's).
    #[inline]
    pub fn box_of(&self, node: taffy::NodeId) -> Option<LayoutBoxId> {
        let id = LayoutBoxId::of_view_node(node);
        self.boxes.get(id).map(|_| id)
    }

    /// The box `node` names, which must be in the tree.
    #[inline]
    #[track_caller]
    fn expect_box(&self, node: taffy::NodeId) -> LayoutBoxId {
        match self.box_of(node) {
            Some(id) => id,
            None => not_a_box(node),
        }
    }

    /// The Taffy id naming box `id`, if it is in the tree.
    #[inline]
    pub fn taffy_of(&self, id: LayoutBoxId) -> Option<taffy::NodeId> {
        self.boxes.get(id).map(|_| id.view_node())
    }

    /// The Taffy id naming node `node`'s own box; `None` when the node has
    /// none (a text node inside an IFC, a freed node, an earlier
    /// generation's id). A node's box is named by the node's id
    /// ([`LayoutBoxId::node`]), so this is an index into the slot table:
    /// the node keeps no id of it.
    #[inline]
    pub fn taffy_of_node(&self, node: RawNodeId) -> Option<taffy::NodeId> {
        self.boxes
            .get_node(node)
            .map(|_| LayoutBoxId::node(node).view_node())
    }

    /// The Taffy id naming IFC root `root`'s measure leaf, if it has one
    /// (`LayoutBoxId::measure_leaf`, #466).
    #[inline]
    pub fn measure_leaf_of(&self, root: RawNodeId) -> Option<taffy::NodeId> {
        if !self.boxes.has_leaves() {
            return None;
        }
        self.taffy_of(LayoutBoxId::measure_leaf(root))
    }

    /// The IFC roots that have a measure leaf, in no particular order.
    pub fn measure_leaf_roots(&self) -> impl Iterator<Item = RawNodeId> + '_ {
        self.boxes.leaf_roots()
    }

    // ---- The shape -------------------------------------------------------

    /// Box `id`'s layout parent.
    pub fn layout_parent(&self, id: LayoutBoxId) -> Option<LayoutBoxId> {
        self.boxes.get(id)?.parent.some()
    }

    /// Box `id`'s layout children, in order (empty for a box not in the
    /// tree).
    pub fn layout_children(&self, id: LayoutBoxId) -> &[LayoutBoxId] {
        self.boxes.get(id).map_or(&[], |b| &b.children)
    }

    /// `node`'s layout parent (panics on a node not in the tree, as
    /// `TaffyTree::parent` did).
    #[track_caller]
    pub fn parent(&self, node: taffy::NodeId) -> Option<taffy::NodeId> {
        let id = self.expect_box(node);
        Some(self.boxes.get(id)?.parent.some()?.view_node())
    }

    /// `node`'s layout children.
    #[track_caller]
    pub fn children(&self, node: taffy::NodeId) -> LayoutResult<Vec<taffy::NodeId>> {
        let id = self.expect_box(node);
        Ok(self
            .layout_children(id)
            .iter()
            .map(|c| c.view_node())
            .collect())
    }

    /// How many layout children `node` has.
    #[track_caller]
    pub fn child_count(&self, node: taffy::NodeId) -> usize {
        self.layout_children(self.expect_box(node)).len()
    }

    /// `node`'s layout child at `index`.
    #[track_caller]
    pub fn child_at_index(&self, node: taffy::NodeId, index: usize) -> LayoutResult<taffy::NodeId> {
        let children = self.layout_children(self.expect_box(node));
        match children.get(index) {
            Some(c) => Ok(c.view_node()),
            None => Err(LayoutError::ChildIndexOutOfBounds {
                parent: node,
                child_index: index,
                child_count: children.len(),
            }),
        }
    }

    // ---- Node contexts ---------------------------------------------------

    /// Box `id`'s context.
    #[inline]
    pub fn context_of(&self, id: LayoutBoxId) -> Option<&NodeContext> {
        self.boxes.context(id)
    }

    /// The context of `node`'s box.
    #[inline]
    pub fn get_node_context(&self, node: taffy::NodeId) -> Option<&NodeContext> {
        self.boxes.context(LayoutBoxId::of_view_node(node))
    }

    /// That context, to change in place: the box's cache is left alone.
    #[inline]
    pub fn get_node_context_mut(&mut self, node: taffy::NodeId) -> Option<&mut NodeContext> {
        self.boxes.context_mut(LayoutBoxId::of_view_node(node))
    }

    /// Set the context of `node`'s box and mark it dirty, as
    /// `TaffyTree::set_node_context` did: its measure is a different one.
    #[track_caller]
    pub fn set_node_context(
        &mut self,
        node: taffy::NodeId,
        context: Option<NodeContext>,
    ) -> LayoutResult<()> {
        let id = self.expect_box(node);
        self.boxes.set_context(id, context);
        self.boxes.mark_dirty(id);
        Ok(())
    }

    // ---- Edits -----------------------------------------------------------

    /// Make box `id`, childless, with `style`, measured with `context`; the
    /// Taffy id that names it.
    pub fn new_box(
        &mut self,
        id: LayoutBoxId,
        style: taffy::Style,
        context: Option<NodeContext>,
    ) -> LayoutResult<taffy::NodeId> {
        // `remove` drops a box's overrides with it; a new box under the same
        // id starts with none.
        debug_assert!(
            !self.overrides.contains_key(&id),
            "{id:?} is built again with the overrides of a box never removed"
        );
        self.boxes.insert(id, style, context);
        Ok(id.view_node())
    }

    /// Append `child` to `parent`'s children (`TaffyTree::add_child`, whose
    /// quirk it keeps: a child another parent lists stays listed there).
    #[track_caller]
    pub fn add_child(&mut self, parent: taffy::NodeId, child: taffy::NodeId) -> LayoutResult<()> {
        let (p, c) = (self.expect_box(parent), self.expect_box(child));
        self.boxes.add_child(p, c);
        Ok(())
    }

    /// Insert `child` at `index` of `parent`'s children
    /// (`TaffyTree::insert_child_at_index`, which refused an index past the
    /// end, changing nothing).
    #[track_caller]
    pub fn insert_child_at_index(
        &mut self,
        parent: taffy::NodeId,
        index: usize,
        child: taffy::NodeId,
    ) -> LayoutResult<()> {
        let (p, c) = (self.expect_box(parent), self.expect_box(child));
        let child_count = self.layout_children(p).len();
        if index > child_count {
            return Err(LayoutError::ChildIndexOutOfBounds {
                parent,
                child_index: index,
                child_count,
            });
        }
        self.boxes.insert_child_at(p, index, c);
        Ok(())
    }

    /// Make `children` exactly `parent`'s children, each leaving its old
    /// parent (`TaffyTree::set_children`).
    #[track_caller]
    pub fn set_children(
        &mut self,
        parent: taffy::NodeId,
        children: &[taffy::NodeId],
    ) -> LayoutResult<()> {
        let p = self.expect_box(parent);
        let boxes: Vec<LayoutBoxId> = children.iter().map(|&c| self.expect_box(c)).collect();
        self.boxes.set_children(p, &boxes);
        Ok(())
    }

    /// Detach `child` from `parent` (`TaffyTree::remove_child`).
    #[track_caller]
    pub fn remove_child(
        &mut self,
        parent: taffy::NodeId,
        child: taffy::NodeId,
    ) -> LayoutResult<taffy::NodeId> {
        let (p, c) = (self.expect_box(parent), self.expect_box(child));
        self.boxes.remove_child(p, c);
        Ok(child)
    }

    /// Remove `node`'s box; its children are detached, not removed
    /// (`TaffyTree::remove`).
    #[track_caller]
    pub fn remove(&mut self, node: taffy::NodeId) -> LayoutResult<taffy::NodeId> {
        let id = self.expect_box(node);
        self.boxes.remove(id);
        self.overrides.remove(&id);
        Ok(node)
    }

    /// The work of finding and taking out the children removed so far
    /// ([`LastRemoved::steps`](crate::node::LastRemoved)).
    pub(crate) fn child_removal_steps(&self) -> u64 {
        self.boxes.last_removed.steps
    }

    // ---- Measure logs (#3313) ------------------------------------------

    /// Keep a [`MeasureLog`] for leaf `node` from now on, if it keeps none.
    /// The log starts empty, so the caller must empty the box's cache too
    /// ([`Self::mark_dirty`]): it then holds every answer anything above the
    /// box computes from.
    pub(crate) fn arm_measure_log(&mut self, node: taffy::NodeId) {
        let id = self.expect_box(node);
        self.boxes.logs.entry(id).or_insert_with(MeasureLog::new);
    }

    /// Leaf `node`'s log, if a text write armed it.
    pub(crate) fn measure_log(&self, node: taffy::NodeId) -> Option<&MeasureLog> {
        self.boxes.logs.get(&self.box_of(node)?)
    }

    /// Put measures of leaf `node`, taken with the root compute's measure
    /// function after its cache was emptied, into its cache and its log
    /// (#3313): the answers a text write's check took, which the compute
    /// that follows would otherwise take again.
    pub(crate) fn seed_measures(
        &mut self,
        node: taffy::NodeId,
        measures: &[(taffy::LayoutInput, taffy::LayoutOutput)],
    ) {
        let Some(id) = self.box_of(node) else {
            return;
        };
        for &(input, output) in measures {
            let reads_parent_height = taffy::reads_parent_height(self.boxes.style(id), &input);
            self.boxes
                .state_mut(id)
                .cache
                .store(&input, output, reads_parent_height);
            if let Some(log) = self.boxes.logs.get_mut(&id) {
                log.record(input, output);
            }
        }
    }

    /// Have the next compute log the measures of armed boxes: the root
    /// compute's (`run_taffy`). Any other compute that measures an armed box
    /// spoils its log.
    pub(crate) fn log_next_compute(&mut self) {
        self.logs_measures = true;
    }

    /// How many boxes keep a log: for tests.
    pub fn measure_log_count(&self) -> usize {
        self.boxes.logs.len()
    }

    /// Whether `node`'s box placed floats in its parent's block formatting
    /// context at its last layout, so that it is laid out afresh there
    /// (`taffy::Cache::places_floats`, #3339): for tests.
    pub fn places_floats(&self, node: taffy::NodeId) -> bool {
        self.box_of(node)
            .and_then(|id| self.boxes.try_state(id))
            .is_some_and(|s| s.cache.places_floats())
    }

    // ---- Dirtying and laying out -----------------------------------------

    /// Mark `node`'s box, and its ancestors, as needing layout
    /// (`TaffyTree::mark_dirty`).
    #[inline]
    #[track_caller]
    pub fn mark_dirty(&mut self, node: taffy::NodeId) -> LayoutResult<()> {
        let id = self.expect_box(node);
        self.boxes.mark_dirty(id);
        Ok(())
    }

    /// Lay out the subtree under `root` over rinch's own boxes
    /// (`view::LayoutView`): each childless box is measured with `measure`,
    /// handed its Taffy id, its context and its style, and `places_floats`
    /// says which leaves place the floats right before them. Each box's
    /// parent rounding origin is recorded after, so its rounded layout reads
    /// as `round_layout` would have left it.
    #[track_caller]
    pub fn compute_layout_with_block_measure<M, P>(
        &mut self,
        root: taffy::NodeId,
        available_space: taffy::Size<taffy::AvailableSpace>,
        measure: M,
        places_floats: P,
    ) -> LayoutResult<()>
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
        self.compute_layout_with_leaf_facts(root, available_space, measure, places_floats)
    }

    /// [`Self::compute_layout_with_block_measure`], told by `leaf_facts` which
    /// atomic inlines the leaves hold too.
    #[track_caller]
    pub(crate) fn compute_layout_with_leaf_facts<M, L>(
        &mut self,
        root: taffy::NodeId,
        available_space: taffy::Size<taffy::AvailableSpace>,
        measure: M,
        leaf_facts: L,
    ) -> LayoutResult<()>
    where
        M: FnMut(
            taffy::LayoutInput,
            taffy::NodeId,
            Option<&NodeContext>,
            &taffy::Style,
            Option<&mut taffy::BlockContext<'_>>,
        ) -> taffy::LayoutOutput,
        L: LeafFacts,
    {
        let root_box = self.expect_box(root);
        let mut view = view::LayoutView {
            boxes: &mut self.boxes,
            measure,
            leaf_facts,
            logs_measures: std::mem::take(&mut self.logs_measures),
        };
        taffy::compute_root_layout(&mut view, root, available_space);
        self.boxes.record_rounding_origins(root_box);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod oracle;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;

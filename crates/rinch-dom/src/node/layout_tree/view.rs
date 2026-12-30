//! [`LayoutView`]: Taffy's layout traits over rinch's own layout tree.
//!
//! Stage 3 of `docs/design/taffy-own-storage.md`. Taffy's algorithms (block,
//! flex, grid, leaf, hidden, root) run over this view, not over
//! `TaffyTree`: the shape comes from [`LayoutBoxes`]' child lists, each
//! box's cache and unrounded layout live in its [`BoxLayoutState`], and the
//! measure gets the box's [`NodeContext`]. The styles are the boxes' own
//! (since stage 4, [`super::stored_style`]), lent out as `&Style`, the same
//! style view `TaffyTree`'s own `TaffyView` handed the algorithms, so every
//! defaulted method of the fork's style traits answers exactly as it did.
//!
//! A box is named to the algorithms by its [`LayoutBoxId`]'s bits
//! ([`LayoutBoxId::view_node`]), the same id the rest of rinch-dom names it
//! by (`LayoutTree::taffy_of_node`), so finding a box is an index into the slot table.
//! The measure and `places_floats` closures are handed that id. A pending
//! float's id (`taffy::PendingFloat::node_id`, read through the block
//! context a measure is handed) is one too (`float_wrap::pending_float_id`).
//!
//! The glue is the fork's `TaffyView` (`taffy_tree.rs`) step for step: the
//! dispatch on display, the hidden layout, the cache bypass beside active
//! or pending floats, the block context handed to a leaf's measure, which
//! leaves place the floats before them, and the table baseline cache. Each
//! of the tree traits' defaulted methods that `TaffyView` overrides is
//! overridden here too: a default left in place compiles and lays out
//! differently, which the tests in `view_tests.rs` catch.

use taffy::{
    BlockContext, CacheTree, Display, Layout, LayoutBlockContainer, LayoutFlexboxContainer,
    LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId, RunMode, Style,
    TraversePartialTree, TraverseTree,
};

use super::LayoutBoxId;
use super::boxes::LayoutBoxes;
use super::results::BoxLayoutState;
use crate::node::NodeContext;

/// The box `node` names to the algorithms.
#[inline(always)]
fn box_of(node: NodeId) -> LayoutBoxId {
    LayoutBoxId::of_view_node(node)
}

/// What the layout tree does not know of an inline formatting context: which
/// boxes its lines hold. A closure answers for the floats alone.
pub(crate) trait LeafFacts {
    /// Whether `leaf` places the floats right before it.
    fn places_floats(&self, leaf: NodeId, context: Option<&NodeContext>) -> bool;

    /// The boxes of the atomic inlines on `root`'s lines, if it is an IFC
    /// root.
    fn atomic_inlines(&self, _root: LayoutBoxId) -> Vec<NodeId> {
        Vec::new()
    }
}

impl<F: Fn(NodeId, Option<&NodeContext>) -> bool> LeafFacts for F {
    fn places_floats(&self, leaf: NodeId, context: Option<&NodeContext>) -> bool {
        self(leaf, context)
    }
}

/// Taffy's layout traits over rinch's layout tree, with the measure and
/// leaf facts of `compute_layout_with_leaf_facts`.
pub(super) struct LayoutView<'t, M, P> {
    /// The boxes: shape, contexts and layout state.
    pub(super) boxes: &'t mut LayoutBoxes,
    /// Measures a childless box.
    pub(super) measure: M,
    /// What the lines of a box hold.
    pub(super) leaf_facts: P,
    /// Whether this compute's measures may be logged (#3313): the root
    /// compute's, whose measure function a text write's check runs again.
    /// A measure of an armed box by any other compute spoils its log.
    pub(super) logs_measures: bool,
}

/// Box `node`'s stored style.
#[inline(always)]
#[track_caller]
fn style_of(boxes: &LayoutBoxes, node: NodeId) -> &Style {
    boxes.style(box_of(node))
}

impl<M, P> LayoutView<'_, M, P>
where
    M: FnMut(
        LayoutInput,
        NodeId,
        Option<&NodeContext>,
        &Style,
        Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput,
    P: LeafFacts,
{
    #[inline(always)]
    fn state_mut(&mut self, node: NodeId) -> &mut BoxLayoutState {
        self.boxes.state_mut(box_of(node))
    }

    /// What `LayoutPartialTree::compute_child_layout` and
    /// `LayoutBlockContainer::compute_block_child_layout` both run
    /// (`TaffyView::compute_child_layout` in the fork).
    #[inline(always)]
    fn compute_child(
        &mut self,
        node: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        // An ancestor is `display: none`: hidden, whatever this box's own
        // display.
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return taffy::compute_hidden_layout(self, node);
        }
        let mut block_ctx = block_ctx;
        // A box laid out beside floats of its block formatting context
        // depends on where they are, which the cache key does not say. A box
        // that places floats in that context (`Cache::places_floats`, #3339)
        // has an effect on it that a cached size does not carry: the floats,
        // which the blocks after it are placed beside. Either is computed
        // afresh each time.
        if let Some(ctx) = block_ctx.as_deref()
            && (ctx.has_active_floats(0.0)
                || !ctx.pending_floats().is_empty()
                || self.boxes.expect(box_of(node)).layout.cache.places_floats())
        {
            self.state_mut(node).cache.clear_for_uncached_compute();
            self.spoil_log(node);
            let out = self.compute_uncached(node, inputs, block_ctx.as_deref_mut());
            self.note_float_placer(node, block_ctx.as_deref());
            return out;
        }
        taffy::compute_cached_layout(self, node, inputs, |tree, node, inputs| {
            let out = tree.compute_uncached(node, inputs, block_ctx.as_deref_mut());
            tree.note_float_placer(node, block_ctx.as_deref());
            out
        })
    }

    /// After an uncached compute of box `node` in `block_ctx`: record
    /// whether it placed floats there (`Cache::places_floats`, which the
    /// cache's clear forgets). A cache hit leaves the record alone: a box is
    /// answered from its cache in a block context only when its last
    /// uncached compute there recorded that it placed none (or it has had
    /// none there yet), and the answer places none either.
    #[inline]
    fn note_float_placer(&mut self, node: NodeId, block_ctx: Option<&BlockContext<'_>>) {
        if let Some(ctx) = block_ctx {
            self.state_mut(node)
                .cache
                .set_places_floats(ctx.has_placed_floats());
        }
    }

    /// Dispatch on the box's display and whether it has layout children.
    fn compute_uncached(
        &mut self,
        node: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        let display = style_of(self.boxes, node).display;
        let has_children = self.child_count(node) > 0;
        match (display, has_children) {
            (Display::None, _) => taffy::compute_hidden_layout(self, node),
            (Display::Block, true) => taffy::compute_block_layout(self, node, inputs, block_ctx),
            // A flow root starts a block formatting context of its own: the
            // floats outside it are not handed in.
            (Display::FlowRoot, true) => taffy::compute_block_layout(self, node, inputs, None),
            (Display::Flex, true) => taffy::compute_flexbox_layout(self, node, inputs),
            (Display::Grid, true) => taffy::compute_grid_layout(self, node, inputs),
            (_, false) => self.measure_leaf(node, inputs, block_ctx),
        }
    }

    /// [`Self::compute_uncached`]'s leaf arm: measure a childless box.
    ///
    /// Out of line because `compute_uncached` is on the recursion path of
    /// every nested container (#3177): each level of a deep tree holds its
    /// frame for as long as the levels below are laid out, and the measure
    /// closure inlined into it made that frame 1,280 bytes in a release
    /// build, about 40% of a level of nested flex boxes.
    #[inline(never)]
    fn measure_leaf(
        &mut self,
        node: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        // Whether the measure reads the block context: the floats beside the
        // box, or its width beside its own (#2326). The input does not say
        // where they are, so a log cannot hold such an answer.
        let reads_ctx = block_ctx.as_deref().is_some_and(|ctx| {
            ctx.is_intrinsic() || ctx.has_active_floats(0.0) || !ctx.pending_floats().is_empty()
        });
        let b = self.boxes.expect(box_of(node));
        let style = b.style.get(self.boxes.default_style());
        let out = (self.measure)(inputs, node, b.context.as_ref(), style, block_ctx);
        if !self.boxes.logs.is_empty()
            && let Some(log) = self.boxes.logs.get_mut(&box_of(node))
        {
            if self.logs_measures && !reads_ctx {
                log.record(inputs, out);
            } else {
                log.give_up();
            }
        }
        out
    }

    /// Box `node` was laid out in a way its log cannot describe.
    #[inline]
    fn spoil_log(&mut self, node: NodeId) {
        if !self.boxes.logs.is_empty()
            && let Some(log) = self.boxes.logs.get_mut(&box_of(node))
        {
            log.give_up();
        }
    }
}

/// A box's layout children, named as the algorithms name boxes.
pub(super) struct ViewChildIter<'a>(std::slice::Iter<'a, LayoutBoxId>);

impl Iterator for ViewChildIter<'_> {
    type Item = NodeId;

    #[inline]
    fn next(&mut self) -> Option<NodeId> {
        self.0.next().map(|c| c.view_node())
    }
}

impl<M, P> TraversePartialTree for LayoutView<'_, M, P> {
    type ChildIter<'a>
        = ViewChildIter<'a>
    where
        Self: 'a;

    #[inline(always)]
    fn child_ids(&self, parent: NodeId) -> Self::ChildIter<'_> {
        ViewChildIter(self.boxes.expect(box_of(parent)).children.iter())
    }

    #[inline(always)]
    fn child_count(&self, parent: NodeId) -> usize {
        self.boxes.expect(box_of(parent)).children.len()
    }

    #[inline(always)]
    fn get_child_id(&self, parent: NodeId, index: usize) -> NodeId {
        self.boxes.expect(box_of(parent)).children[index].view_node()
    }
}

impl<M, P> TraverseTree for LayoutView<'_, M, P> {}

impl<M, P> LayoutPartialTree for LayoutView<'_, M, P>
where
    M: FnMut(
        LayoutInput,
        NodeId,
        Option<&NodeContext>,
        &Style,
        Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput,
    P: LeafFacts,
{
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;

    type CustomIdent = <Style as taffy::CoreStyle>::CustomIdent;

    #[inline(always)]
    fn get_core_container_style(&self, node: NodeId) -> Self::CoreContainerStyle<'_> {
        style_of(self.boxes, node)
    }

    /// `0.0`, as `TaffyView`'s: rinch builds Taffy without its `calc`
    /// feature and resolves `calc()` itself (`calc_layout.rs`), so no style
    /// holds a calc for this to resolve.
    #[inline(always)]
    fn resolve_calc_value(&self, _val: *const (), _basis: f32) -> f32 {
        0.0
    }

    #[inline(always)]
    fn set_unrounded_layout(&mut self, node: NodeId, layout: &Layout) {
        self.state_mut(node).unrounded = *layout;
    }

    #[inline(always)]
    fn compute_child_layout(&mut self, node: NodeId, inputs: LayoutInput) -> LayoutOutput {
        self.compute_child(node, inputs, None)
    }

    /// The cell's row-baseline measure, kept apart from its final layout
    /// (the default caches nothing, so a relayout of a table measures every
    /// cell twice).
    #[inline(always)]
    fn table_baseline_cache_get(
        &mut self,
        node: NodeId,
        input: &LayoutInput,
    ) -> Option<(f32, Option<f32>)> {
        self.state_mut(node).cache.get_table_baseline(input)
    }

    #[inline(always)]
    fn table_baseline_cache_store(
        &mut self,
        node: NodeId,
        input: &LayoutInput,
        value: (f32, Option<f32>),
    ) {
        self.state_mut(node)
            .cache
            .store_table_baseline(input, value)
    }
}

impl<M, P> CacheTree for LayoutView<'_, M, P> {
    #[inline(always)]
    fn cache_get(&mut self, node: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.boxes.state_mut(box_of(node)).cache.get(input)
    }

    #[inline(always)]
    fn cache_store(&mut self, node: NodeId, input: &LayoutInput, output: LayoutOutput) {
        let reads_parent_height = taffy::reads_parent_height(style_of(self.boxes, node), input);
        self.boxes
            .state_mut(box_of(node))
            .cache
            .store(input, output, reads_parent_height)
    }

    #[inline(always)]
    fn cache_clear(&mut self, node: NodeId) {
        self.boxes.state_mut(box_of(node)).cache.clear();
        if !self.boxes.logs.is_empty()
            && let Some(log) = self.boxes.logs.get_mut(&box_of(node))
        {
            log.clear();
        }
    }
}

impl<M, P> LayoutBlockContainer for LayoutView<'_, M, P>
where
    M: FnMut(
        LayoutInput,
        NodeId,
        Option<&NodeContext>,
        &Style,
        Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput,
    P: LeafFacts,
{
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    #[inline(always)]
    fn get_block_container_style(&self, node: NodeId) -> Self::BlockContainerStyle<'_> {
        style_of(self.boxes, node)
    }

    #[inline(always)]
    fn get_block_child_style(&self, child: NodeId) -> Self::BlockItemStyle<'_> {
        style_of(self.boxes, child)
    }

    /// What `places_floats` says of the leaf (the default says no leaf
    /// places floats, so an IFC's floats would be placed where they stand,
    /// not at their lines).
    fn leaf_places_preceding_floats(&self, leaf: NodeId) -> bool {
        let b = self.boxes.expect(box_of(leaf));
        self.leaf_facts.places_floats(leaf, b.context.as_ref())
    }

    /// With the block context handed on to a leaf's measure (the default
    /// drops it, so no paragraph would wrap around a float).
    #[inline(always)]
    fn compute_block_child_layout(
        &mut self,
        node: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.compute_child(node, inputs, block_ctx)
    }
}

impl<M, P> LayoutFlexboxContainer for LayoutView<'_, M, P>
where
    M: FnMut(
        LayoutInput,
        NodeId,
        Option<&NodeContext>,
        &Style,
        Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput,
    P: LeafFacts,
{
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    #[inline(always)]
    fn get_flexbox_container_style(&self, node: NodeId) -> Self::FlexboxContainerStyle<'_> {
        style_of(self.boxes, node)
    }

    #[inline(always)]
    fn get_flexbox_child_style(&self, child: NodeId) -> Self::FlexboxItemStyle<'_> {
        style_of(self.boxes, child)
    }
}

impl<M, P> LayoutGridContainer for LayoutView<'_, M, P>
where
    M: FnMut(
        LayoutInput,
        NodeId,
        Option<&NodeContext>,
        &Style,
        Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput,
    P: LeafFacts,
{
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    #[inline(always)]
    fn get_grid_container_style(&self, node: NodeId) -> Self::GridContainerStyle<'_> {
        style_of(self.boxes, node)
    }

    #[inline(always)]
    fn get_grid_child_style(&self, child: NodeId) -> Self::GridItemStyle<'_> {
        style_of(self.boxes, child)
    }

    /// The atomic inlines on the lines of an IFC root (the default says it
    /// has none, so a dialog of a `height: 100%` inline picture would not
    /// shrink its rows to its `max-height`, #3944).
    fn inline_boxes(&self, node: NodeId) -> Vec<NodeId> {
        let mut boxes = self.leaf_facts.atomic_inlines(box_of(node));
        boxes.retain(|&inline_box| self.boxes.get(box_of(inline_box)).is_some());
        boxes
    }
}

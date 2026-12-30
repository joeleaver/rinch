//! [`Invalidation`], the `NodeTree::invalidation` group of per-document state.

use crate::node::RawNodeId;
use std::collections::HashSet;

/// What style, layout and restyle work the next frame owes: the dirty sets, the
/// walk flags and the epochs that stamp a layout.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.invalidation`.
pub struct Invalidation {
    /// IDs of nodes that have been mutated since last take_dirty_nodes.
    pub dirty_nodes: HashSet<RawNodeId>,
    /// IDs of nodes whose styles were recomputed and need Taffy sync.
    pub style_dirty_nodes: Vec<RawNodeId>,
    /// Roots of subtrees needing style resolution. When non-empty,
    /// `resolve_styles()` resolves only these subtrees instead of the
    /// full tree — turning O(tree) into O(changed_subtree).
    pub style_roots: Vec<RawNodeId>,
    /// Entries `remove_subtree` scanned pruning the lists keyed by node id,
    /// summed over the document's life. A work count, not a perf counter (it
    /// is in no baseline): `discard_churn_tests` pins it linear in the
    /// number of rows discarded one call at a time (#2627).
    pub free_prune_steps: u64,
    /// Children a structural selector's sweep visited to mark them for restyle
    /// (`RinchDocument::mark_children_from`), summed over the document's
    /// life. A work count like `free_prune_steps` (#2627).
    pub sibling_mark_steps: u64,
    /// Where the last child left a node's child list, which the next one is
    /// looked for from (#3045).
    pub(crate) last_removed: crate::node::LastRemoved<RawNodeId>,
    /// The same for an anonymous block box's run (`Node::run_members`,
    /// #3995).
    pub(crate) last_run_member: crate::node::LastRemoved<RawNodeId>,
    /// The next `resolve_styles()` walks the whole document from `<html>`,
    /// whatever `style_roots` holds.
    ///
    /// Set by every whole-document restyle (a stylesheet, theme, device pixel
    /// ratio or media-query change) after it drops every node's cached style.
    /// Nothing else asks for a full walk: an empty `style_roots` with this flag
    /// clear means nothing was invalidated, and the resolve does no walk at
    /// all. It used to walk the whole document whenever `style_roots` was
    /// empty, which a synchronous insertion restyle leaves it — so the frame
    /// after appending one row visited every node in the document to cascade
    /// none of them.
    pub full_style_walk: bool,
    /// The reasons whole-document restyles were asked for since
    /// [`Self::full_style_walk`] was last set from clear, one bit per
    /// [`FullRestyleReason`](crate::perf::FullRestyleReason): a second request
    /// for a reason the owed walk already serves is the same restyle, and is
    /// not counted again (`NodeTree::note_full_restyle`, #3430).
    pub full_restyles_owed: u8,
    /// True if any style-affecting change occurred since last resolve.
    pub styles_dirty: bool,
    /// True if any layout-affecting Taffy style changed since last compute.
    /// When false, `resolve_layout()` can skip Taffy compute + IFC rebuild.
    pub layout_dirty: bool,
    /// When true, `append_child` skips inline `recompute_node_styles_recursive`.
    /// Used during bulk DOM operations (block re-render) to batch style resolution
    /// into a single pass instead of one per child.
    pub suppress_inline_restyle: bool,
    /// Moved by every layout pass (and a text-only IFC rebuild), by
    /// `out_of_flow::replace_all` and by a subtree's removal: everything that
    /// can move a box's rect, and nothing that only restyles or scrolls. What
    /// the unrounded reaches of [`OutOfFlowState::kept_extents`](crate::OutOfFlowState::kept_extents) are keyed on — `HitCache::shape_generation` also
    /// moves on every paint-only restyle (a hover), and the unrounded walk
    /// it would then repeat is the cost #2116's memo is there to save.
    pub(crate) layout_epoch: u64,
    /// IFC roots whose kept lines owe their relative inline offsets a new
    /// resolve (#2412): an inset of a relative `display: inline` element in
    /// them changed, and nothing else. Lets `resolve_layout` reach
    /// `build_ifc_layouts` (which refreshes every kept root with a relative
    /// span) on a pass with no compute and no text change; emptied there.
    pub relative_offset_roots: rustc_hash::FxHashSet<RawNodeId>,
    /// The nodes whose `Node::styled_unrendered` is set, for `resolve_layout`
    /// to clear after the frame's style pass.
    pub styled_unrendered: Vec<RawNodeId>,
    /// `<textarea>`s whose value may have changed since the last resolve —
    /// a `value` write, or a write to one of its text children — noted by
    /// [`NodeTree::push_dirty`](crate::NodeTree::push_dirty) (review of #2023). A textarea's scroll range is
    /// its text's height, which no layout measures, so a value change runs
    /// no layout: the resolve that skips layout refreshes these ones' extent
    /// and clamps their scroll, as `clamp_scroll_offsets` does for every
    /// scroll container when layout runs.
    pub(crate) textarea_extent_dirty: Vec<RawNodeId>,
    /// The text boxes a text write left to be checked (#3313): each is a
    /// leaf whose new text the next resolve measures again under every input
    /// its log holds, marking it dirty for the compute only if an answer
    /// changed (`RinchDocument::check_text_writes`). A write that adds one
    /// sets no `layout_dirty`.
    pub(crate) text_checks: Vec<taffy::NodeId>,
    /// The lists a check records what changed in: empty between resolves,
    /// and kept only for their room (`ChangedLeaves`, at most `KEPT_ROOM`
    /// entries each).
    pub(crate) text_check_changes: crate::layout_engine::ChangedLeaves,
}

impl Invalidation {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            dirty_nodes: HashSet::new(),
            style_dirty_nodes: Vec::new(),
            style_roots: Vec::new(),
            free_prune_steps: 0,
            sibling_mark_steps: 0,
            last_removed: Default::default(),
            last_run_member: Default::default(),
            full_style_walk: true, // The first resolve styles everything
            full_restyles_owed: 0,
            styles_dirty: true, // Initial render needs styles
            layout_dirty: true, // Initial render needs layout
            suppress_inline_restyle: false,
            layout_epoch: 0,
            relative_offset_roots: Default::default(),
            styled_unrendered: Vec::new(),
            textarea_extent_dirty: Vec::new(),
            text_checks: Vec::new(),
            text_check_changes: Default::default(),
        }
    }
}

impl Default for Invalidation {
    fn default() -> Self {
        Self::new()
    }
}

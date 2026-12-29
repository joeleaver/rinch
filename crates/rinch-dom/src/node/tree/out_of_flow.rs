//! [`OutOfFlowState`], the `NodeTree::out_of_flow` group of per-document state.

use crate::node::RawNodeId;
use std::collections::BTreeSet;

/// Absolutely positioned boxes: which are placed, which overflow, their static
/// positions, and the passes still owed to them.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.out_of_flow`.
pub struct OutOfFlowState {
    /// The `position: absolute` nodes whose containing block is an ancestor
    /// that is **not** the box Taffy lays them out in
    /// (`OutOfFlowKind::AncestorAbsolute`, #386), as of the last
    /// style-application site that synced each
    /// (`out_of_flow::bake_at_style_site`) — plus any the layout read-back
    /// found the sites had not recorded (`out_of_flow::note_kind_at_read`).
    /// A superset, filtered at use: `RinchDocument::resolve_ancestor_absolutes`
    /// iterates it after each compute and drops an entry that is freed, no
    /// longer absolute, or no longer ancestor-resolved. An absolute box Taffy
    /// already resolves correctly — a child of its own positioned parent — is
    /// never in it, so a document of those pays one `is_empty` per compute.
    pub ancestor_absolutes: BTreeSet<RawNodeId>,
    /// Every absolute box the last layout read-back placed against a
    /// containing block Taffy does not know — a non-parent ancestor or the
    /// initial containing block — with the kind it was placed as, in read
    /// order (parents first). What `out_of_flow::replace_all` and
    /// `replace_after_scroll` iterate. Rebuilt by every layout
    /// (`out_of_flow::begin_read`).
    pub(crate) placed_absolutes: Vec<(RawNodeId, crate::out_of_flow::OutOfFlowKind)>,
    /// Every `absolute` box the layout read back, with its
    /// [`crate::out_of_flow::out_of_flow_kind`] (`listed`): the boxes whose
    /// **scrollable overflow** may belong to a scroll container that is not
    /// the box they are laid out in (#770) — the nearest scroll container at or
    /// above the containing block (`out_of_flow::overflow_scroller`).
    /// Rebuilt by every layout read-back (`out_of_flow::begin_read`), and only
    /// listed there: which container each box belongs to, and where it is in
    /// that container's frame, is worked out once per geometry, by the first
    /// scroll range asked for after it changed — `content_extents`' memo,
    /// beside the list. Boxed: a document is moved by value, and this is
    /// one pointer of it.
    pub(crate) overflow_absolutes: Box<crate::paint::scrollbar::OverflowAbsolutes>,
    /// Each scroll container's extents, kept until something they were
    /// measured from may have changed (#3934), and its in-flow reach
    /// measured unrounded, kept for the layout (#2116). Boxed for the reason
    /// above.
    pub(crate) kept_extents: Box<crate::paint::scrollbar::KeptExtents>,
    /// Each scroll container's descendants' overflow below its first boxes
    /// (#2054), kept until something it read under it changes: `content_extents`' memo
    /// of the walk through every box that does not clip. Boxed for the
    /// reason above.
    pub(crate) deep_overflow: Box<crate::paint::scrollbar::DeepOverflow>,
    /// Each inline element's own font's ascent and descent, by font
    /// (`out_of_flow::InlineFontBoxes`, #2257): filled when an IFC is
    /// shaped, for every inline element it flows, so an inline element's
    /// box can be measured from a shared borrow of the tree. Boxed for the
    /// reason above.
    pub(crate) inline_font_boxes: Box<crate::out_of_flow::InlineFontBoxes>,
    /// The placed boxes among those that are **shrunk to fit from their
    /// static position** (#1404): an `auto` (or `fit-content`) width and both
    /// inline insets `auto`. What
    /// `RinchDocument::resolve_static_shrink_to_fit` iterates once the lines
    /// are built; rebuilt by every layout read-back, and empty in a document
    /// with no such box.
    pub(crate) abs_static_fits: Vec<(RawNodeId, Option<crate::out_of_flow::OutOfFlowKind>)>,
    /// The nodes carrying [`Node::on_abs_chain`](crate::Node::on_abs_chain), so the next read-back can
    /// clear them without walking the slab.
    pub(crate) abs_chain_marked: Vec<RawNodeId>,
    /// The layout read-back found an absolute box whose kind is not the one
    /// the style sites recorded (`out_of_flow::note_kind_at_read`);
    /// `resolve_layout` resolves, computes and reads once more before it
    /// returns.
    pub(crate) abs_resolve_owed: bool,
    /// Whether, since the last layout read-back began, a box's position or
    /// a scroll offset was written **after** that read-back placed the
    /// absolute boxes: an anonymous block box read back, an atomic inline
    /// moved by its inline formatting context (on the text-only path of
    /// `resolve_layout` too, where no read-back runs), a table cell's content
    /// moved by its `vertical-align`, a scroll offset clamped. `out_of_flow::replace_all` has nothing to do when none was,
    /// and clears it.
    pub(crate) abs_late_moves: bool,
    /// Whether the last read-back met an absolute box whose containing block
    /// is an inline span (#631, `out_of_flow::has_inline_containing_block`).
    /// Such a block is measured in the lines `build_ifc_layouts` builds
    /// after the read-back, so `resolve_layout` checks those boxes' sizes
    /// and places them again once the lines exist — and does neither when
    /// this is `false`, which is every document without such a box.
    pub(crate) abs_inline_cb_seen: bool,
    /// Whether any element has cascaded with an HTML `align` that aligns
    /// blocks (`ComputedStyle::html_align`). Sticky: set by the cascade,
    /// never cleared. `read_layout_results` asks `html_align_dx` about every
    /// box only when it is set, so a document without the attribute does not
    /// pay a parent lookup per box per layout (PR #2213 cost +1.4–3.6% on the
    /// Perf benches without it).
    pub(crate) html_align_seen: bool,
}

impl OutOfFlowState {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            ancestor_absolutes: BTreeSet::new(),
            placed_absolutes: Vec::new(),
            overflow_absolutes: Default::default(),
            kept_extents: Default::default(),
            deep_overflow: Default::default(),
            inline_font_boxes: Default::default(),
            abs_static_fits: Vec::new(),
            abs_chain_marked: Vec::new(),
            abs_resolve_owed: false,
            abs_late_moves: false,
            abs_inline_cb_seen: false,
            html_align_seen: false,
        }
    }
}

impl Default for OutOfFlowState {
    fn default() -> Self {
        Self::new()
    }
}

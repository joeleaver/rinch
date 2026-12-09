//! [`BlockStructure`], the `NodeTree::blocks` group of per-document state.

use crate::node::RawNodeId;

/// Block-level structure the layout passes track: floats, tables, line clamps,
/// anonymous and split boxes, and outside list markers.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.blocks`.
pub struct BlockStructure {
    /// Tables owed a `RinchDocument::resolve_tables` rebuild: a part restyled,
    /// a child inserted, moved or removed.
    pub tables_owed: Vec<RawNodeId>,
    /// Cells read back (or restyled) this layout and owed their
    /// `vertical-align`.
    pub cells_to_align: Vec<RawNodeId>,
    /// Boxes the cascade computed as floated; dead or unfloated ones are
    /// dropped before each layout (`floats`).
    pub floats: Vec<RawNodeId>,
    /// Boxes the cascade computed with a `-webkit-line-clamp` (#1703); freed
    /// ones are dropped by `remove_subtree`, unclamped ones (and, through its
    /// checked lookup, any freed another way) by `resolve_block_line_clamps`.
    pub(crate) line_clamp_roots: Vec<RawNodeId>,
    /// The nodes `resolve_block_line_clamps` gave a `clamp_lines` or a
    /// `clamp_height`, to take them back. An anonymous block box in it is
    /// freed by the inline pass, not `remove_subtree`, so it is read checked
    /// (#2748).
    pub(crate) line_clamped: Vec<RawNodeId>,
    /// The boxes `floats` gave containment, to take it back.
    pub float_avoiders: Vec<RawNodeId>,
    /// The blank anonymous boxes beside floats that `floats` hid.
    pub float_blank_runs: Vec<RawNodeId>,
    /// The room the floats beside an IFC root leave its lines, for every
    /// root the last layout laid out beside one (`float_wrap`). The paint
    /// layout is broken around the same bands the measure was.
    pub(crate) ifc_float_bands: rustc_hash::FxHashMap<RawNodeId, crate::float_wrap::FloatBands>,
    /// Every table rebuilt so far; dead ids are dropped before each layout.
    pub tables: Vec<RawNodeId>,
    /// IDs of anonymous block box nodes created during layout.
    /// Tracked for cleanup at the start of each layout pass. A box minted
    /// again for the same run reuses the old box's slab id, and keeps its paint
    /// layout and cached measures (#964, `ifc::RetiredAnonBoxes`).
    pub anonymous_block_boxes: Vec<RawNodeId>,
    /// The `display: inline` elements the last IFC pass **split** around
    /// block-level content (#513) — [`Node::is_split_inline`](crate::Node::is_split_inline).
    ///
    /// Recreated from scratch each `ifc_dirty` pass, exactly like
    /// [`Self::anonymous_block_boxes`] and the IFC measure leaves ([`LayoutTree::measure_leaf_roots`](crate::node::LayoutTree::measure_leaf_roots)), and for
    /// exactly their reason: splitting takes the element's boxes out of its own
    /// Taffy child list and puts them in its block container's, and **nothing
    /// else would put them back** when the element stops being split. That is
    /// [`Node::contents_spliced`](crate::Node::contents_spliced)'s shape one pass along (#520) and
    /// `reattach_departed_ifc_children`'s one arm over (#597): a departure the
    /// tree records so a later pass can undo it.
    ///
    /// A list rather than a per-node flag because the undo is unconditional —
    /// `restore_split_inlines` rebuilds each entry's own Taffy child list and its
    /// block container's — so there is no gate to get wrong, and the entries a
    /// pass still wants are simply re-recorded by `split_inline_boxes`.
    pub split_inlines: Vec<RawNodeId>,
    /// The outside list markers generated since the last marker pass
    /// (#1356), which it places whatever moved. A marker is generated again
    /// on every cascade of its item, so this also holds every restyled item's.
    pub(crate) outside_markers: Vec<RawNodeId>,
    /// Whether any outside marker was ever generated: until one is, the
    /// read-back records nothing for [`Self::marker_moves`].
    pub(crate) has_outside_markers: bool,
    /// The boxes whose layout (or, for an IFC root, lines) changed since the
    /// last marker pass, each with whether its size changed: the marker pass
    /// re-places only the markers of the items above them (review of #2271:
    /// placing every marker on every layout cost 2000 `<li><p>` items 0.9ms
    /// an unrelated relayout).
    pub(crate) marker_moves: Vec<(RawNodeId, bool)>,
    /// Stamped on the nodes one marker pass walked up through
    /// (`Node::marker_walk`), so no ancestor chain is walked twice.
    pub(crate) marker_walk_stamp: u64,
}

impl BlockStructure {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            tables_owed: Vec::new(),
            cells_to_align: Vec::new(),
            floats: Vec::new(),
            line_clamp_roots: Vec::new(),
            line_clamped: Vec::new(),
            float_avoiders: Vec::new(),
            float_blank_runs: Vec::new(),
            ifc_float_bands: Default::default(),
            tables: Vec::new(),
            anonymous_block_boxes: Vec::new(),
            split_inlines: Vec::new(),
            outside_markers: Vec::new(),
            has_outside_markers: false,
            marker_moves: Vec::new(),
            marker_walk_stamp: 0,
        }
    }
}

impl Default for BlockStructure {
    fn default() -> Self {
        Self::new()
    }
}

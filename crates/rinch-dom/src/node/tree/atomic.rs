//! [`AtomicInlineCaches`], the `NodeTree::atomic` group of per-document state.

use crate::node::LineBaselines;
use crate::node::RawNodeId;
use peniko::Brush;
use std::collections::HashMap;
use std::collections::HashSet;

/// Sizes and layouts cached for atomic inlines (inline-blocks and the like):
/// containing-block widths and heights, min-content sizes, leaf layouts and
/// line baselines.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.atomic`.
pub struct AtomicInlineCaches {
    /// An atomic inline sized by a `fit-content`/`stretch` width (#691), or
    /// by an `auto` one, which is shrink-to-fit (#658), and the
    /// containing-block inner width it was last sized at by
    /// `resolve_percentage_inline_blocks`. Any other measure of the box (all
    /// of which measure it with no containing-block width, as `auto`) removes
    /// its entry, so an entry still here at the same width means nothing that
    /// sizes the box moved and it need not be measured again.
    pub(crate) keyword_inline_cb_width: HashMap<RawNodeId, f32>,
    /// The same record for an atomic inline with a **percentage** inline
    /// size (`width`, `min-width` or `max-width`, #120): the
    /// containing-block inner width `resolve_percentage_inline_blocks` last
    /// resolved it against. Kept apart from `keyword_inline_cb_width`
    /// because that map also says "lined up at a resolved, not its natural,
    /// size" to the measure ([`crate::ifc::AtomicContributions`]), which a
    /// percentage box has never meant. Dropped by the same events: any
    /// measure of the box as `auto` (a change inside it or to its own
    /// style, a structural pass, phase 1's reset of the boxes inside one
    /// being resolved) and the node being freed. Until #2136 a percentage
    /// box was laid out twice on every pass whatever moved — a `max-width:
    /// 100%` pill on each of 430 grid cards was 860 computes a layout.
    pub(crate) percent_inline_cb_width: HashMap<RawNodeId, f32>,
    /// For an atomic inline whose own block-axis size resolves against its
    /// containing block's height (`height: 50%`, `height: stretch`, #1420,
    /// #1277): the content height `resolve_percentage_inline_blocks` last
    /// resolved it against, `None` where that height was indefinite. Beside
    /// the box's `keyword_inline_cb_width` or `percent_inline_cb_width`
    /// entry, and dropped with it: an entry at the same width *and* height
    /// means the box need not be measured again.
    pub(crate) atomic_cb_height: HashMap<RawNodeId, Option<f32>>,
    /// The `auto`-width atomic inlines whose own Taffy subtree holds a
    /// percentage that resolves against the box's width (#662), as found
    /// the last time the box was measured with no containing-block width.
    /// Measured that way the percentage had no basis, so even a box whose
    /// max-content width fits its containing block — which
    /// `resolve_percentage_inline_blocks` otherwise leaves alone — has to be
    /// laid out again at the width it has.
    pub(crate) auto_inline_percent_content: HashSet<RawNodeId>,
    /// The **min-content** width (unrounded) of
    /// an `auto`-width atomic inline, measured the first time an inline
    /// formatting context was asked for a width the box does not fit in
    /// (#1476) — its min-content contribution, and the floor of its
    /// shrink-to-fit width. Absent until asked for: a box that fits every
    /// width it is lined up in never pays the compute. Dropped when anything
    /// inside the box changes (`RinchDocument::mark_atomic_inline_dirty`,
    /// and the passes that measure a changed box).
    pub(crate) atomic_min_content: HashMap<RawNodeId, f32>,
    /// The boxes whose `atomic_min_content` entry a change inside them
    /// dropped and that have not been measured again yet (review 2 of
    /// #1488). Measured again at the size it had, such a box still
    /// contributes something else to a line narrower than it, so the line
    /// around it has to be measured again whether or not the box moved.
    pub(crate) atomic_min_dropped: HashSet<RawNodeId>,
    /// The boxes a measure function wanted an `atomic_min_content` entry
    /// for and did not find. A measure runs inside a Taffy compute and
    /// cannot start another, so it lines the box up at its max-content size
    /// and asks here; `resolve_percentage_inline_blocks` measures them after
    /// the compute and has it run again.
    pub(crate) atomic_min_requests: std::cell::RefCell<Vec<RawNodeId>>,
    /// Whether the last `resolve_percentage_inline_blocks` found a box in
    /// `atomic_min_requests`: a measure before it lined that box up at a
    /// stand-in size, so the compute after it can size a container
    /// differently, and the pass has to look at the boxes once more after
    /// that compute.
    pub(crate) atomic_contributions_changed: bool,
    /// The Parley layouts the detached atomic-inline compute
    /// (`RinchDocument::measure_inline_blocks`) built for the text leaves it
    /// measured — the text of an `inline-flex` / `inline-grid`, which is a flex
    /// or grid item and no IFC member — keyed like the root compute's own
    /// text-layout cache, `(node, wrap width bits)`. Held only until this
    /// layout pass hands them to `copy_cached_text_layouts` with the root
    /// compute's, which is what makes them each leaf's `cached_text_parley`.
    /// Before #904 they were dropped where they were built, so paint shaped
    /// every such label again on every frame.
    pub(crate) atomic_leaf_layouts: HashMap<(RawNodeId, u32), parley::layout::Layout<Brush>>,
    /// The first and last line baselines (from the content-box top) of each
    /// IFC root and text leaf the detached atomic-inline compute measured, by
    /// the content size it was laid out at: `(width, height, first, last)`, newest
    /// last, a few per node. What an atomic inline's baseline is read from
    /// once its compute is done (`ifc::atomic_inline_baseline`, #663) — Taffy
    /// keeps no baseline in a node's layout, and may answer a later compute
    /// from its cache without measuring again.
    pub(crate) atomic_line_baselines: rustc_hash::FxHashMap<RawNodeId, Vec<LineBaselines>>,
    /// The roots whose `atomic_line_baselines` were measured from content
    /// they no longer have ([`NodeTree::forget_line_baselines`](crate::NodeTree::forget_line_baselines)): the next record
    /// for one moves its entries to `stale_line_baselines`.
    pub(crate) line_baselines_superseded: rustc_hash::FxHashSet<RawNodeId>,
    /// A root's line baselines from before its content last changed, set
    /// aside by its first record since: they answer only for a box of exactly
    /// their size (`ifc::atomic_inline_baseline`).
    pub(crate) stale_line_baselines: rustc_hash::FxHashMap<RawNodeId, Vec<LineBaselines>>,
}

impl AtomicInlineCaches {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            keyword_inline_cb_width: HashMap::new(),
            percent_inline_cb_width: HashMap::new(),
            atomic_cb_height: HashMap::new(),
            auto_inline_percent_content: HashSet::new(),
            atomic_min_content: HashMap::new(),
            atomic_min_dropped: HashSet::new(),
            atomic_min_requests: std::cell::RefCell::new(Vec::new()),
            atomic_contributions_changed: false,
            atomic_leaf_layouts: HashMap::new(),
            atomic_line_baselines: Default::default(),
            line_baselines_superseded: Default::default(),
            stale_line_baselines: Default::default(),
        }
    }
}

impl Default for AtomicInlineCaches {
    fn default() -> Self {
        Self::new()
    }
}

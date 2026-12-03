//! [`IfcState`], the `NodeTree::ifc` group of per-document state.

use crate::node::IfcRootMeasures;
use crate::node::RawNodeId;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;

/// Inline formatting context bookkeeping: which IFC roots exist, which are
/// dirty, their measure leaves and caches, and the text-layout stamps.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.ifc`.
pub struct IfcState {
    /// A **whole-document** IFC structural pass is pending.
    ///
    /// Since the scoped pass (`crate::ifc_scope`) this is the fallback, not the
    /// common route: the mutation verbs record *where* the tree changed in
    /// [`Self::ifc_seeds`] and the next layout re-sets-up only the formatting
    /// containers those seeds reach. Setting this flag instead asks for the old
    /// behaviour — every splice, anonymous box, split, measure leaf and atomic
    /// inline in the document rebuilt — and it is what every writer that does
    /// not say where it changed the tree gets. So a direct `ifc_dirty = true`
    /// (a test forcing a pass, or a site nobody converted) stays **correct**,
    /// merely slow; say why through [`NodeTree::request_full_ifc`](crate::NodeTree::request_full_ifc) so the
    /// `ifc_full_*` counters can attribute it.
    pub ifc_dirty: bool,
    /// Why [`Self::ifc_dirty`] was set, for the `ifc_full_*` counters. `None`
    /// with the flag set means somebody wrote the flag directly
    /// (`ifc_full_unattributed`).
    pub ifc_full_reason: Option<crate::ifc_scope::IfcFullReason>,
    /// Where the tree changed since the last structural pass: the seeds of the
    /// next **scoped** IFC setup pass (`crate::ifc_scope`). Ignored — and
    /// cleared — when [`Self::ifc_dirty`] asks for a whole-document pass.
    pub ifc_seeds: Vec<(RawNodeId, crate::ifc_scope::IfcSeed)>,
    /// Every node the structural passes made an IFC root, as of the last pass
    /// that reached it. A **superset**: readers filter it with the same
    /// predicate `build_ifc_layouts` always used (a block container one of
    /// whose IFC children names it), which is what makes it safe for a root to
    /// stop being one between passes (a subtree moved out from under it clears
    /// the marks). It exists so paint-layout building iterates roots instead of
    /// scanning the slab for them (layout audit F12).
    pub ifc_root_registry: BTreeSet<RawNodeId>,
    /// Every atomic inline the structural passes placed in an IFC, as of the
    /// last pass that reached it. A superset, filtered at use by
    /// `inline_block_measure_roots`' own predicate, for the same reason as
    /// [`Self::ifc_root_registry`]: the percentage re-measure that runs after
    /// every compute and the whole-document inline-block pass iterate this
    /// rather than the slab.
    pub atomic_inline_registry: BTreeSet<RawNodeId>,
    /// Taffy-only measure leaves for IFC roots whose out-of-flow children stay
    /// attached (#466): IFC root DOM id → the childless Taffy node carrying its
    /// [`NodeContext::InlineRoot`](crate::NodeContext::InlineRoot). These nodes have **no DOM identity** — they
    /// are absent from `taffy_map` and from the slab — so every consumer that
    /// maps a Taffy id back to a DOM node must `get`-and-skip, never index.
    /// Recreated each `ifc_dirty` pass exactly like `anonymous_block_boxes`.
    pub ifc_measure_leaves: HashMap<RawNodeId, taffy::NodeId>,
    /// IFC roots whose text content changed since last layout.
    /// Used to skip expensive Parley rebuilds for unchanged IFC roots.
    pub dirty_ifc_text_roots: rustc_hash::FxHashSet<RawNodeId>,
    /// Bumped every time a text layout (an IFC root's `text_layout`, a text
    /// leaf's `cached_text_parley`) is built; the value is the stamp of that
    /// build ([`Self::text_layout_stamps`]).
    pub text_layout_epoch: u64,
    /// The stamp of the last text layout built for each node that had one
    /// built: a node whose stamp is unchanged has the lines it had. The
    /// editor's margin pass (#1677) measures an anchor's block again only when
    /// its stamp or a box it reads changed. An entry of a freed (and reused)
    /// id is harmless: it is read only while the node has a layout, and every
    /// build writes it.
    pub text_layout_stamps: rustc_hash::FxHashMap<RawNodeId, u64>,
    /// Text nodes whose Taffy measure context (`NodeContext::Text`) no longer
    /// matches the typography their parent now computes (issue #678).
    ///
    /// `sync_dirty_text_contexts` refreshes the contexts of text nodes in
    /// `dirty_nodes`, which records DOM *mutations* — a recascade is not one, so
    /// a text node whose parent's `font-size` changed kept a context built from
    /// the old one. That is invisible wherever the measure goes through
    /// `NodeContext::InlineRoot`, because `build_inline_layout` reads the
    /// computed styles directly; it is the whole answer wherever it does not,
    /// which is every text node that is a **flex or grid item** — including the
    /// interior of an `inline-flex` or `inline-grid`, the two atomic inlines
    /// #661 leaves frozen after its own repair.
    ///
    /// Read (and emptied) by `sync_dirty_text_contexts`; emptied unread by the
    /// full `sync_text_contexts`, which refreshes every text node anyway.
    pub dirty_text_contexts: HashSet<RawNodeId>,
    /// Atomic inlines (`inline-block`, `inline-flex`, `inline-grid`) whose own
    /// box may have changed size since the last layout pass (issue #661).
    ///
    /// An atomic inline is **detached from its parent's Taffy child list** so
    /// the enclosing IFC measures it as an `InlineBox`, which means the root
    /// Taffy compute never reaches it. Three passes give one a size, all through
    /// `measure_inline_blocks`, and when #661 was found there was only one:
    /// `compute_inline_block_layouts`, which runs on an `ifc_dirty` pass. A
    /// style change or a text change sets no such flag, so the box was measured
    /// once and frozen while paint re-laid its text at the new style. The other
    /// two are this set's consumer, below, and
    /// `resolve_percentage_inline_blocks`.
    ///
    /// This is the scoped repair: a **set**, not a flag, so a text change in one
    /// row of a 500-row document re-measures that row's atomic inlines and not
    /// the document's. Consumed (and emptied) by
    /// `RinchDocument::remeasure_dirty_atomic_inlines` on a pass that runs Taffy
    /// without rebuilding the IFC structure. On an `ifc_dirty` pass it is
    /// instead drained by `compute_inline_block_layouts`, which marks each
    /// entry's Taffy node: that pass measures every atomic inline, but measures
    /// it out of Taffy's cache, so an entry recorded before the flag was set
    /// would otherwise be dropped unmeasured (#784).
    ///
    /// Entries are node ids and are **not** validated on insert — a node may be
    /// removed before the set is read, so the consumer `get`s and skips.
    ///
    /// **A `BTreeSet`, and it is the *fixture* that needs it rather than the
    /// code.** The consumer sorts these deepest-first, which is a real ordering
    /// requirement — an outer atomic inline is sized from an inner one's
    /// `Node::layout` — and that sort is correct whatever order it is handed.
    /// What a `HashSet` broke was the ability to *pin* it: the unsorted order
    /// was per-process random, so the fixture that pins the sort caught a
    /// sort-deleted mutant 8 times in 25 runs and missed it the other 17
    /// (measured by the review of #694). Ascending node id is creation order,
    /// which for a tree built parent-first is shallowest-first — exactly the
    /// order the sort has to undo — so the mutant now fails every run.
    ///
    /// Same-depth entries tie, and `sort_by_key` is stable, so their relative
    /// order is this set's order. That cannot matter: two atomic inlines at
    /// equal depth are siblings, and neither is measured from the other.
    ///
    /// Do not swap it back for a `HashSet`. The set holds a handful of entries
    /// and its `O(log n)` insert is not on any path the cost harness measures.
    pub dirty_atomic_inlines: BTreeSet<RawNodeId>,
    /// What the Taffy measure function measured for each IFC root, kept across
    /// frames, **keyed by root** so invalidating one is O(1).
    ///
    /// Two rules drop an entry's sizes, and between them they have to cover
    /// every input a root's measure is built from (see
    /// [`IfcRootMeasures`]):
    ///
    /// - a **restyle or content change** drops the roots it reaches, through
    ///   [`NodeTree::forget_ifc_measures`](crate::NodeTree::forget_ifc_measures) — the cascade's per-node
    ///   `same_text_layout_inputs` comparison, `set_text_content`, and the
    ///   atomic-inline re-measures;
    /// - a **structural pass** recomputes the content signature of every root
    ///   it reached — every root on a whole-document pass (`ifc_dirty`), its
    ///   own containers' roots on a scoped one — and drops the roots whose
    ///   signature moved (`RinchDocument::refresh_ifc_signatures`). It used to clear the whole
    ///   map instead, which re-shaped every paragraph in the document to
    ///   measure one appended row.
    ///
    /// An entry is removed outright when its node is freed
    /// ([`NodeTree::remove_subtree`](crate::NodeTree::remove_subtree)), so a recycled slab id never inherits a
    /// previous node's sizes.
    pub ifc_measure_cache: rustc_hash::FxHashMap<RawNodeId, IfcRootMeasures>,
}

impl IfcState {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            ifc_dirty: true, // Initial render needs IFC setup
            ifc_full_reason: Some(crate::ifc_scope::IfcFullReason::Initial),
            ifc_seeds: Vec::new(),
            ifc_root_registry: BTreeSet::new(),
            atomic_inline_registry: BTreeSet::new(),
            ifc_measure_leaves: HashMap::new(),
            dirty_ifc_text_roots: Default::default(),
            text_layout_epoch: 0,
            text_layout_stamps: Default::default(),
            dirty_text_contexts: HashSet::new(),
            dirty_atomic_inlines: BTreeSet::new(),
            ifc_measure_cache: Default::default(),
        }
    }
}

impl Default for IfcState {
    fn default() -> Self {
        Self::new()
    }
}

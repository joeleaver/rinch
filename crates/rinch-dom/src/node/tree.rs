//! [`NodeTree`], the document's node storage, and every piece of per-document
//! state it carries.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use peniko::Brush;
use rinch_core::image::ImageLoader;
use servo_arc::Arc as ServoArc;
use style::properties::PropertyDeclarationBlock;
use style::shared_lock::{Locked, SharedRwLock};

use crate::animation::types::ActiveAnimation;
use crate::image_cache::ImageCache;
use crate::transition::{ActiveTransition, TransitionProperty};

use super::{IfcRootMeasures, LineBaselines, NodeContext, RawNodeId, SmoothScrollRequest};

/// The node tree, stored in a slab for stable IDs.
pub struct NodeTree {
    /// All nodes, indexed by RawNodeId.
    pub nodes: crate::node_slab::NodeSlab,
    /// The root document node ID.
    pub root_id: RawNodeId,
    /// The html element node ID.
    pub html_id: RawNodeId,
    /// The body element node ID.
    pub body_id: RawNodeId,
    /// IDs of nodes that have been mutated since last take_dirty_nodes.
    pub dirty_nodes: HashSet<RawNodeId>,
    /// IDs of nodes that need repainting. Persists across layout resolve
    /// until consumed by the paint phase for dirty region computation.
    pub paint_dirty_nodes: Vec<RawNodeId>,
    /// Absolute rects of removed nodes whose areas need repainting.
    /// Stored at removal time because the nodes are deleted from the tree
    /// before `compute_dirty_region` runs.
    pub paint_dirty_removed_rects: Vec<(f64, f64, f64, f64)>,
    /// The parents the removed and moved subtrees left (#770's follow-up):
    /// a scroll container above one may have lost range, and its bars move
    /// with no node of its own dirty. Read by
    /// [`crate::paint::bar_watch_scrollers`], cleared by
    /// [`NodeTree::consume_paint_dirty`].
    pub(crate) bar_check_parents: Vec<RawNodeId>,
    /// Each scroll container's bars as the last paint consumed them, at
    /// scale 1 ([`crate::paint::scrollbar::scrollbars`]), for the containers
    /// [`crate::paint::bar_watch_scrollers`] has named. A bar is drawn from
    /// the container's **range**, which a change below it moves without
    /// making it dirty (a box moved past its edge, a row grown or removed),
    /// so the damage compares the bars now against these and names the
    /// container's bar strips when they differ — or when it has none here.
    pub(crate) painted_bars: HashMap<RawNodeId, crate::paint::scrollbar::Scrollbars>,
    /// Set when the whole document was restyled (a stylesheet, the theme, the
    /// viewport, the device pixel ratio or the root font-size changed —
    /// [`NodeTree::note_full_restyle`]). Such a restyle can change the paint of
    /// any node while pushing none of them to `paint_dirty_nodes`, so the paint
    /// that consumes it repaints in full. Cleared by
    /// [`NodeTree::consume_paint_dirty`].
    pub whole_document_damaged: bool,
    /// Whether an inline element (or a `display: contents` wrapper) has ever
    /// computed a `text-shadow` other than its parent's (#1048), or a
    /// `-webkit-text-stroke` reaching further than its parent's (#2719). Until one
    /// has, every text run casts its IFC root's list, and paint, damage and
    /// the painted state skip the per-run walk that finds the others. Set by
    /// the cascade; sticky — clearing it would need a count nobody keeps.
    pub inline_text_shadows: bool,
    /// Whether a non-atomic inline element has ever computed an outline
    /// (#2973). Until one has, paint, damage and the clip proof do not look
    /// through an IFC's elements for the outlines drawn round their
    /// fragments (`paint::text::inline_outline_spans`). Set by the cascade;
    /// sticky, as [`Self::inline_text_shadows`] is.
    pub inline_outlines: bool,
    /// Whether any element has ever computed a `filter` that moves pixels
    /// (`blur()`, `drop-shadow()`, #2719). Until one has, damage does not
    /// walk a dirty node's ancestors for the blur reach that spreads its
    /// change (`paint::filter::ancestor_reach`). Set by the cascade; sticky.
    pub raster_filters: bool,
    /// Whether any element has ever computed a `backdrop-filter` that changes
    /// something (`ComputedStyle::has_backdrop_effect`, #2719).
    /// Until one has, paint keeps no stack of backdrop roots and damage
    /// grows nothing for one. Set by the cascade; sticky.
    pub backdrop_filters: bool,
    /// The elements that have computed such a `backdrop-filter`, each once
    /// (#2719): damage grows a rect that meets one (`paint::backdrop`). A
    /// removed one, or one whose filter went away, stays in the list;
    /// readers skip it.
    pub backdrop_nodes: Vec<RawNodeId>,
    /// The nodes holding a [`Node::raster_cache`](super::Node::raster_cache) entry, each once: what
    /// `paint::raster_cache` looks at, so a tree with no cached raster
    /// pays nothing for it.
    pub(crate) raster_cached: std::cell::RefCell<Vec<RawNodeId>>,
    /// The bytes all kept rasters hold (`paint::raster_cache::BUDGET_BYTES`).
    pub(crate) raster_cache_bytes: Cell<usize>,
    /// Counts `paint_document` calls: when a kept raster was last drawn.
    pub(crate) raster_serial: Cell<u64>,
    /// Whether any element has ever computed `font-synthesis-weight: none`
    /// (#2296). Until one has, paint draws every faux-bold run emboldened
    /// without looking per element. Set by the cascade; sticky.
    pub font_synthesis_weight_off: bool,
    /// Whether any element has ever computed a `-webkit-text-fill-color`,
    /// a `-webkit-text-stroke` or a `background-clip: text` (#2719). Until
    /// one has, paint draws every run in its brush without looking per
    /// element. Set by the cascade; sticky.
    pub text_paint_effects: bool,
    /// IDs of nodes whose styles were recomputed and need Taffy sync.
    pub style_dirty_nodes: Vec<RawNodeId>,
    /// Tables owed a `RinchDocument::resolve_tables` rebuild: a part restyled,
    /// a child inserted, moved or removed.
    pub tables_owed: Vec<RawNodeId>,
    /// Parsed hint blocks many elements share, by their CSS text: what
    /// `legacy_hints::cell_hints_css` maps onto cells, and the `direction` a
    /// `dir=auto` element resolves to (#2272).
    pub cell_hints: std::sync::Mutex<HashMap<String, ServoArc<Locked<PropertyDeclarationBlock>>>>,
    /// Whether the cascade has met an element in the `dir=auto` state (#2272).
    /// Sticky. Until it has, a text or child-list change looks for no
    /// `dir=auto` ancestor to restyle (`RinchDocument::note_dir_auto_content`).
    pub dir_auto_seen: std::sync::atomic::AtomicBool,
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
    /// True if any style-affecting change occurred since last resolve.
    pub styles_dirty: bool,
    /// True if any layout-affecting Taffy style changed since last compute.
    /// When false, `resolve_layout()` can skip Taffy compute + IFC rebuild.
    pub layout_dirty: bool,
    /// When true, `append_child` skips inline `recompute_node_styles_recursive`.
    /// Used during bulk DOM operations (block re-render) to batch style resolution
    /// into a single pass instead of one per child.
    pub suppress_inline_restyle: bool,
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
    /// merely slow; say why through [`Self::request_full_ifc`] so the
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
    /// Each scroll container's in-flow reach measured unrounded, for the
    /// current geometry (#2116): `content_extents`' memo of the one walk that
    /// reads Taffy's unrounded rects. Boxed for the reason above.
    pub(crate) exact_flow: Box<crate::paint::scrollbar::ExactFlow>,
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
    /// Moved by every layout pass (and a text-only IFC rebuild), by
    /// `out_of_flow::replace_all` and by a subtree's removal: everything that
    /// can move a box's rect, and nothing that only restyles or scrolls. What
    /// [`Self::exact_flow`] is keyed on — `HitCache::shape_generation` also
    /// moves on every paint-only restyle (a hover), and the unrounded walk
    /// it would then repeat is the cost #2116's memo is there to save.
    pub(crate) layout_epoch: u64,
    /// Moved by every [`Self::mark_scrolled`]: a scroll offset written,
    /// which moves the scroller's content without a layout. With
    /// [`Self::layout_epoch`] it makes [`Self::geometry_epoch`].
    pub(super) scroll_epoch: u64,
    /// The programmatic scrolls a `scroll-behavior: smooth` box asked for
    /// (#2291), one per (box, axis), newest wins: a `scroll_top` /
    /// `scroll_left` write to such a box lands here instead of on its offset,
    /// and the app animates it (`rinch::app::smooth_wheel`). A host with no
    /// animator ([`Self::take_smooth_scroll_requests`] never called) can call
    /// [`Self::flush_smooth_scroll_requests`] to land them at once.
    pub smooth_scroll_requests: Vec<SmoothScrollRequest>,
    /// The placed boxes among those that are **shrunk to fit from their
    /// static position** (#1404): an `auto` (or `fit-content`) width and both
    /// inline insets `auto`. What
    /// `RinchDocument::resolve_static_shrink_to_fit` iterates once the lines
    /// are built; rebuilt by every layout read-back, and empty in a document
    /// with no such box.
    pub(crate) abs_static_fits: Vec<(RawNodeId, Option<crate::out_of_flow::OutOfFlowKind>)>,
    /// The nodes carrying [`Node::on_abs_chain`](super::Node::on_abs_chain), so the next read-back can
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
    /// `resolve_layout` too, where no read-back runs), a scroll offset
    /// clamped. `out_of_flow::replace_all` has nothing to do when none was,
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
    /// Taffy layout tree.
    pub taffy: taffy::TaffyTree<NodeContext>,
    /// Reverse map from Taffy node ID to slab node ID.
    pub taffy_map: HashMap<taffy::NodeId, RawNodeId>,
    /// Viewport dimensions for resolving vh/vw CSS units.
    pub viewport: crate::layout::Viewport,
    /// Currently hovered node ID (for CSS :hover).
    pub hovered_node: Option<RawNodeId>,
    /// Currently focused node ID (for CSS :focus).
    pub focused_node: Option<RawNodeId>,
    /// The container of the rich-text editor holding the keyboard, when one
    /// does (issue #1126). Kept by the runtime's focus arbiter; an editor takes
    /// no CSS `:focus`, so it is not [`Self::focused_node`]. What
    /// `DomFocus::active_element` answers for it, so an overlay opened from
    /// an editor remembers the editor as its opener.
    pub keyboard_editor: Option<RawNodeId>,
    /// Currently active (mouse-pressed) node ID (for CSS :active).
    pub active_node: Option<RawNodeId>,
    /// The roots of every overlay currently holding a **scroll lock** (#474) —
    /// `Modal`/`Drawer`'s `lock_scroll`, arriving through
    /// [`DomScroll::set_scroll_locked`](rinch_core::dom::DomScroll::set_scroll_locked).
    ///
    /// A `Vec` rather than a flag or a count because it has to answer two
    /// questions at once: *is* the page locked (non-empty), and *which* subtrees
    /// are exempt — the dialog's own `overflow: auto` body still scrolls. It is
    /// counted by construction: each open overlay pushes its own root and
    /// removes one occurrence when it closes, so an inner modal closing leaves
    /// the outer one's entry behind and the page stays locked.
    ///
    /// Read through [`NodeTree::scroll_locked_out`]. Not a `HashSet`: the same
    /// root can legitimately appear twice only through a double-lock bug, and a
    /// `Vec` of at most a handful of entries is cheaper to scan than to hash.
    pub scroll_lock_roots: Vec<RawNodeId>,
    /// Subtrees a scroll lock must **not** reach, whatever
    /// [`Self::scroll_lock_roots`] says (#474).
    ///
    /// A lock exempts its own overlay by naming its root, which works because an
    /// overlay's scrollable parts are its descendants. A **body portal** breaks
    /// that: the runtime's native `<select>` popup appends its option list to
    /// `<body>` on purpose (`select_widget.rs` — so it reuses layout, paint,
    /// theming, scrolling and hit testing), so a popup opened *inside* a locking
    /// `Modal` is not a descendant of the modal's root and the lock refuses its
    /// wheel and its thumb. `lock_scroll` defaults to `true`, so that reached
    /// every app with a long `<select>` in a dialog.
    ///
    /// It is a **second list rather than another entry in the first** because
    /// the first one is also the count: pushing the popup there would exempt it
    /// and *take a lock*, freezing the page whenever any `<select>` was open.
    ///
    /// This list is the runtime's own, for a node it builds with the concrete
    /// document in hand. A scroll container built through `RenderScope` /
    /// `NodeHandle` — a component's, or an app's — says the same thing with
    /// the `data-scroll-lock-exempt` attribute (#701), which
    /// [`NodeTree::scroll_locked_out`] reads on the same walk and which needs
    /// no release: it goes with its node. `ContextMenu` (`rinch-components`'
    /// `context_menu.rs`) is the other body portal today and carries neither:
    /// its dropdown declares no `overflow` and no `max-height`, so it is not a
    /// scroll container. Give it either and it needs the attribute.
    pub scroll_lock_exempt: Vec<RawNodeId>,
    /// `<select>` elements whose own `value` attribute is currently the
    /// *freshest* selection write — the one `resolve_selected_index`'s step 1
    /// should answer from (issue #757).
    ///
    /// A `<select>`'s `value` attribute is rinch's own invention (HTML has no
    /// such content attribute); the desktop popup's pick writes it
    /// (`app/select_widget.rs`'s `commit_select`), and so does the `value:`
    /// rsx prop. A live `<option selected>` write is the other way to move
    /// the selection. Chrome and rinch-web have only the second mechanism, so
    /// whichever happens most recently is "the" selection there; desktop used
    /// to let the `value` attribute win unconditionally once present, which
    /// meant a user's pick could never be overtaken by a later script write —
    /// the opposite of every other browser-matched behaviour in this file.
    ///
    /// A select's id is inserted here by every live `value` attribute write
    /// (`RinchDocument::set_attribute`) and removed by
    /// `crate::select::set_option_selectedness` whenever one of ITS options'
    /// selectedness is set to `true` through a **live** write — so the most
    /// recent of the two kinds of write wins, matching a browser's single
    /// "last write wins" model despite rinch tracking the two as separate
    /// mechanisms. `crate::select::options_inserted` — which re-applies an
    /// already-decided selectedness when a detached option (built with its
    /// `selected` attribute already present, the common `rsx!` construction
    /// order) is attached to its select — deliberately does **not** clear an
    /// entry here: that call is materializing state decided earlier while
    /// detached, not a new write, and must not let attachment order override
    /// a `value:` prop set at the same time
    /// (`select_value_attribute_wins_over_selected_attribute` in
    /// `select_tests.rs` pins this half). Removed outright when the `value`
    /// attribute is removed, and when the select node itself is freed.
    pub select_value_fresh: HashSet<RawNodeId>,
    /// The selection each text control had when it last lost the keyboard,
    /// or the one stashed for its next focus — `(start, end, direction)` in
    /// UTF-16 code units, written by the desktop runtime — so
    /// `DomFocus::text_selection_range` answers for an unfocused control as
    /// a browser does (issue #1678). Dropped with the node.
    pub text_selections: HashMap<RawNodeId, (usize, usize, rinch_core::dom::SelectionDirection)>,
    /// How many live nodes have [`Node::style_isolated`](super::Node::style_isolated) set (#2357). While
    /// it is `0`, `TElement::matches_user_and_content_rules` answers `true`
    /// without reading the element, so a document with no isolated subtree
    /// (an app with no `HtmlView`) pays only the walk's one parent read per
    /// visited element, which keeps [`Node::under_isolated`](super::Node::under_isolated) current. Raised by `isolate_styles`, lowered by
    /// [`Self::remove_subtree`] when it frees such a node.
    pub isolated_nodes: usize,
    /// Shared lock for Stylo CSS engine.
    pub guard: SharedRwLock,
    /// IDs of anonymous block box nodes created during layout.
    /// Tracked for cleanup at the start of each layout pass. A box minted
    /// again for the same run reuses the old box's slab id, and keeps its paint
    /// layout and cached measures (#964, `ifc::RetiredAnonBoxes`).
    pub anonymous_block_boxes: Vec<RawNodeId>,
    /// The `display: inline` elements the last IFC pass **split** around
    /// block-level content (#513) — [`Node::is_split_inline`](super::Node::is_split_inline).
    ///
    /// Recreated from scratch each `ifc_dirty` pass, exactly like
    /// [`Self::anonymous_block_boxes`] and [`Self::ifc_measure_leaves`], and for
    /// exactly their reason: splitting takes the element's boxes out of its own
    /// Taffy child list and puts them in its block container's, and **nothing
    /// else would put them back** when the element stops being split. That is
    /// [`Node::contents_spliced`](super::Node::contents_spliced)'s shape one pass along (#520) and
    /// `reattach_departed_ifc_children`'s one arm over (#597): a departure the
    /// tree records so a later pass can undo it.
    ///
    /// A list rather than a per-node flag because the undo is unconditional —
    /// `restore_split_inlines` rebuilds each entry's own Taffy child list and its
    /// block container's — so there is no gate to get wrong, and the entries a
    /// pass still wants are simply re-recorded by `split_inline_boxes`.
    pub split_inlines: Vec<RawNodeId>,
    /// Taffy-only measure leaves for IFC roots whose out-of-flow children stay
    /// attached (#466): IFC root DOM id → the childless Taffy node carrying its
    /// [`NodeContext::InlineRoot`]. These nodes have **no DOM identity** — they
    /// are absent from `taffy_map` and from the slab — so every consumer that
    /// maps a Taffy id back to a DOM node must `get`-and-skip, never index.
    /// Recreated each `ifc_dirty` pass exactly like `anonymous_block_boxes`.
    pub ifc_measure_leaves: HashMap<RawNodeId, taffy::NodeId>,
    /// Active CSS transitions per node, keyed by property.
    pub active_transitions: HashMap<RawNodeId, HashMap<TransitionProperty, ActiveTransition>>,
    /// Active CSS animations per node — **paused and filling ones included**,
    /// because their constant samples are still written into `computed_style`
    /// on every cascade. So "is this map non-empty" is not "does anything need
    /// another frame"; that is [`NodeTree::has_running_animations`] (#763,
    /// #782). A finished animation **without** a fill is not here: it is in
    /// [`NodeTree::finished_animations`].
    pub active_animations: HashMap<RawNodeId, Vec<ActiveAnimation>>,
    /// Finished `@keyframes` animations that do not fill forwards
    /// (`animation-fill-mode: none` / `backwards`, #783), kept per node as
    /// markers with no effect.
    ///
    /// The cascade looks an animation up by name in both maps
    /// ([`crate::animation::start_animations`]), so finding one here keeps a
    /// still-declared animation from starting again from t=0 — a browser does
    /// not replay it on an unrelated restyle, a pause or a theme change. A
    /// restyle that gives it more iterations moves it back to
    /// [`NodeTree::active_animations`]; one that drops its name drops it.
    ///
    /// **Its own map, so that a tick never walks it** (review of #2000): a
    /// list of rows with a one-shot entrance animation leaves one marker per
    /// row for the rows' lives, and when they sat in `active_animations` every
    /// frame of an unrelated spinner cloned all of them (2000 rows: 0.003 ms →
    /// ~5 ms per tick, debug). Nothing here writes a sample, so nothing reads
    /// it but the cascade.
    pub finished_animations: HashMap<RawNodeId, Vec<ActiveAnimation>>,
    /// Nodes on which a tick has just **finished** an animation that does not
    /// fill forwards (`animation-fill-mode: none` / `backwards`, #783).
    ///
    /// `animation::tick_animations` pushes the node and moves the entry to
    /// [`NodeTree::finished_animations`] as a finished marker
    /// ([`ActiveAnimation::settled`]); `computed_style` still
    /// holds the last sample, and only a cascade knows the values underneath
    /// it. `RinchDocument::tick_animations` restyles each node pushed here (its
    /// originator, for a generated box), and that cascade reads the list for
    /// one more thing: the change from the last sample back to the cascaded
    /// value is not a style change a `transition` starts from —
    /// css-transitions-1's before-change style is the one *updated to the
    /// current time*, at which the animation has no effect. The cascade
    /// clears the list when it is done.
    pub ended_animations: Vec<RawNodeId>,
    /// Whether transitions are armed (false until the first layout completes).
    ///
    /// **Transitions only** (issue #762). `@keyframes` animations do not read
    /// it: an animation has no before-change style to be wrong about, so it
    /// runs on the very first frame the element exists, as in a browser.
    /// Style resolution does **not** read it (#1247): it used to, as a "has
    /// the first layout happened" proxy that chose the whole-document walk
    /// for every resolve and insertion before the first layout.
    pub transitions_enabled: bool,
    /// Cache of loaded and decoded images.
    pub image_cache: ImageCache,
    /// Image loader for fetching image data (file, network, etc.).
    pub image_loader: Option<Arc<dyn ImageLoader>>,
    /// `background-image` and `mask-image` URLs a cascade produced that were not in
    /// `image_cache` at the time, for `request_background_image_loads` to
    /// start. The cascade is the only producer of a
    /// `BackgroundValue::Image` (`from_stylo`, in `resolve_styles` and the
    /// pseudo-element path), so collecting there replaces a walk of every
    /// node in the slab on every layout — which was O(document) on a
    /// one-row hover. Kept (not drained) while `image_loader` is `None`,
    /// so a loader installed later still starts them.
    pub pending_background_urls: Vec<String>,
    /// IFC roots whose text content changed since last layout.
    /// Used to skip expensive Parley rebuilds for unchanged IFC roots.
    pub dirty_ifc_text_roots: rustc_hash::FxHashSet<RawNodeId>,
    /// IFC roots whose kept lines owe their relative inline offsets a new
    /// resolve (#2412): an inset of a relative `display: inline` element in
    /// them changed, and nothing else. Lets `resolve_layout` reach
    /// `build_ifc_layouts` (which refreshes every kept root with a relative
    /// span) on a pass with no compute and no text change; emptied there.
    pub relative_offset_roots: rustc_hash::FxHashSet<RawNodeId>,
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
    /// How many times `run_taffy_compute` has run over this tree.
    ///
    /// Instrumentation, not state: `resolve_layout`'s `!layout_dirty` early
    /// return is a **behaviour** — a paint-only restyle must not pay for a
    /// compute — and nothing observable distinguishes "took the cheap path" from
    /// "recomputed and got the same answer". This counter is what lets a fixture
    /// pin the cheap path (issue #678, whose repair widens what sets
    /// `layout_dirty` and so could have swallowed it). One `u64` increment per
    /// compute.
    ///
    /// Kept beside [`perf`](Self::perf)'s `taffy_root_computes`, which counts
    /// the same thing per frame; this one is never reset.
    pub taffy_computes: u64,
    /// How many times `resolve_layout` has taken its `ifc_dirty` branch — the
    /// structural pass (`sync_display_contents`, IFC setup, anonymous boxes,
    /// atomic-inline sizing) over the whole document.
    ///
    /// Instrumentation, like [`Self::taffy_computes`]: a restyle that changes
    /// no structure must not pay for this pass, and nothing else observable
    /// says whether it ran.
    ///
    /// Twin of [`perf`](Self::perf)'s `ifc_setup_passes`, which counts the
    /// same pass per frame; this one is never reset.
    pub ifc_setup_passes: u64,
    /// Per-frame performance counters (see [`crate::perf`]). Instrumentation,
    /// not state: nothing reads them to decide anything.
    pub perf: crate::perf::PerfCounters,
    /// Moved by `RinchDocument::note_fonts_registered` whenever faces are
    /// registered on the document's `font_cx` after it was laid out. A text
    /// control's cached font metrics are keyed on it (#1177).
    pub font_generation: u64,
    /// Which IFC roots keep their shaped lines (`crate::text_residency`).
    pub text_residency: crate::text_residency::TextResidency,
    /// The hit tester's memo (subtree extents, stacking sequences), valid
    /// until something bumps its generation. See [`crate::hit_cache`].
    pub hit_cache: crate::hit_cache::HitCache,
    /// Moved by a transition or animation tick that writes a `transform`, or
    /// moves a background or border colour across alpha 0 (#2741): what a
    /// window's input region depends on that the hit cache's generation does
    /// not see (it keys only whether a transform is `none`, and no colour).
    /// Kept apart so a pointer move keeps its memo through such a tick; read
    /// only by a window whose `InputRegion` is `Painted` or `Marked`.
    pub region_generation: u64,
    /// The rasterised background tiles the pattern path draws from (#468),
    /// bounded and aged per painted frame (#1156, #1157). The document's own,
    /// so it is freed with the document.
    #[cfg(feature = "software-renderer")]
    pub(crate) background_tiles: std::cell::RefCell<crate::paint::background::TileCache>,
    /// Nodes whose picture the last paint drew from its full pixels because
    /// that frame's minify budget was spent (#2456): the next layout marks
    /// them paint-dirty, so the next frame draws their filtered copy. Filled
    /// during paint, which holds the tree shared.
    pub(crate) minify_deferred: std::cell::RefCell<Vec<RawNodeId>>,
    /// How many `data-onmousemove` attributes `set_attribute` has written and
    /// `remove_attribute` has not taken back. Never under-counts (a node freed
    /// with the attribute on keeps its share), so `0` proves no node in the
    /// document carries one and the shell can skip the dispatch walk on a
    /// pointer move.
    pub mousemove_handlers: usize,
    /// How many `title` attributes `set_attribute` has written and
    /// `remove_attribute` has not taken back, plus every `<title>` element
    /// ever created (an SVG element's title is its `<title>` child) —
    /// `mousemove_handlers`' twin, and never under-counting for the same
    /// reason. `0` proves no node has a title, and the desktop runtime's title
    /// tooltip (#1646) then skips its ancestor walk on a pointer move.
    pub title_sources: usize,
    /// How many `<option>` elements this document has ever created. Never
    /// decremented, so `0` proves no node is an option, and
    /// `note_select_content_changed` (which walks a mutated node's ancestors
    /// looking for one) returns at once (#1128).
    pub option_elements: usize,
    /// How many `<textarea>` elements this document has ever created. Never
    /// decremented, so `0` proves no node is a textarea, and the textarea
    /// extent refresh (`clamp_scroll_offsets`' scan of every node, #827) and
    /// [`Self::push_dirty`]'s textarea check are skipped — the scan cost
    /// every layout of a document without one ~3% (`inset_move.list_500`,
    /// review of batch #2031).
    pub textarea_elements: usize,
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
    /// The nodes whose `Node::styled_unrendered` is set, for `resolve_layout`
    /// to clear after the frame's style pass.
    pub styled_unrendered: Vec<RawNodeId>,
    /// Nodes whose last cascade did not see the `color` / `font-size`
    /// samples they have now — a transition or animation the same pass started
    /// or ended (#777, #787) — and the nodes a tick moved such a sample on.
    /// `resolve_layout` cascades them once more before the frame is laid out,
    /// so the frame that starts a transition already hands its start value
    /// down, and every tick's value reaches what inherits it.
    pub animated_recascade: Vec<RawNodeId>,
    /// What the Taffy measure function measured for each IFC root, kept across
    /// frames, **keyed by root** so invalidating one is O(1).
    ///
    /// Two rules drop an entry's sizes, and between them they have to cover
    /// every input a root's measure is built from (see
    /// [`IfcRootMeasures`]):
    ///
    /// - a **restyle or content change** drops the roots it reaches, through
    ///   [`NodeTree::forget_ifc_measures`] — the cascade's per-node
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
    /// ([`NodeTree::remove_subtree`]), so a recycled slab id never inherits a
    /// previous node's sizes.
    pub ifc_measure_cache: rustc_hash::FxHashMap<RawNodeId, IfcRootMeasures>,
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
    /// they no longer have ([`Self::forget_line_baselines`]): the next record
    /// for one moves its entries to `stale_line_baselines`.
    pub(crate) line_baselines_superseded: rustc_hash::FxHashSet<RawNodeId>,
    /// A root's line baselines from before its content last changed, set
    /// aside by its first record since: they answer only for a box of exactly
    /// their size (`ifc::atomic_inline_baseline`).
    pub(crate) stale_line_baselines: rustc_hash::FxHashMap<RawNodeId, Vec<LineBaselines>>,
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
    /// Nodes that have requested scroll-into-view (deferred until after layout).
    pub scroll_into_view_requests: Vec<RawNodeId>,
    /// Nodes that have requested a scroll to a fraction of their scroll
    /// container's height, as `(node, fraction, margin)` (deferred until after
    /// layout, applied after `scroll_into_view_requests`).
    pub scroll_to_fraction_requests: Vec<(RawNodeId, f32, f32)>,
    /// Scroll offsets clamped by the layout engine, pending event dispatch.
    /// Layout must not mutate observable scroll state silently (#144), but it
    /// also can't fire handlers mid-resolve (the facade holds the document
    /// borrow), so `clamp_scroll_offsets` queues (node, clamped offset) pairs
    /// here — coalesced per node, last value wins, since layout may resolve
    /// more than once per frame — for the facade to drain after layout.
    pub pending_scroll_clamps: Vec<(RawNodeId, f64)>,
    /// `<img>` elements whose picture failed to load since the facade last
    /// drained them (#2202/#2203), for their `onerror` (`data-onerror`): the
    /// browser's `error` event. One entry per element per drain, however many
    /// times layout resolved; queued by the newly-failed drain and by a `src`
    /// written to a picture already known to have failed (a malformed `data:`
    /// URL fails in place). The facade fires the handlers after layout, with
    /// no document borrow held, as it does [`Self::pending_scroll_clamps`].
    pub pending_img_errors: Vec<RawNodeId>,
    /// `<textarea>`s whose value may have changed since the last resolve —
    /// a `value` write, or a write to one of its text children — noted by
    /// [`Self::push_dirty`] (review of #2023). A textarea's scroll range is
    /// its text's height, which no layout measures, so a value change runs
    /// no layout: the resolve that skips layout refreshes these ones' extent
    /// and clamps their scroll, as `clamp_scroll_offsets` does for every
    /// scroll container when layout runs.
    pub(crate) textarea_extent_dirty: Vec<RawNodeId>,
    /// The device pixels per CSS px this document is painted at — the
    /// display scale, set with the Stylo device pixel ratio
    /// (`RinchDocument::set_device_pixel_ratio`). A scroll offset is kept on
    /// this grid ([`Self::snap_scroll_offset`], #1543), so scrolled content
    /// moves by whole device pixels.
    pub device_scale: f64,
    /// Scale factor for text rendering (1.0 on desktop, >1.0 on HiDPI/mobile).
    /// Applied to Parley font sizes so glyphs rasterize at physical pixel resolution.
    pub text_scale: f32,
    /// How many times a Taffy attachment has had to be repaired since this
    /// tree was created (#477): an insertion index clamped into range, or an
    /// insert Taffy refused. Monotonic, never reset.
    ///
    /// A non-zero value means the DOM and the Taffy tree disagreed about a
    /// shape one of them had already accepted, which is never benign — the
    /// affected node is attached in the wrong place. Every increment is also
    /// `tracing::warn!`-logged with both node ids; this counter exists so a
    /// test or a devtools surface can assert on the *absence* of divergence
    /// without scraping logs.
    ///
    /// **In shipped code this is provably zero**, not hopefully zero:
    /// `compute_taffy_child_index` returns an in-range index by construction,
    /// and the clamp makes `insert_child_at_index` total (`taffy 0.14.0`, like
    /// 0.12.2, can only fail it with `ChildIndexOutOfBounds`). So a non-zero value is not a
    /// tolerable condition to be handled — it is evidence that a regression of
    /// the #477 class has been reintroduced.
    ///
    /// **Monotonic, never reset.** It answers *"has this tree ever diverged"*,
    /// not *"did it diverge this frame"* — a per-frame question would need a
    /// snapshot-and-compare at the call site, which nothing needs yet.
    ///
    /// See `crate::RinchDocument::attach_taffy_child_at`.
    //
    // Note for a future field: `NodeTree` is `pub` with all-`pub` fields and is
    // not `#[non_exhaustive]`, so adding one is strictly breaking for any
    // downstream struct literal. Nothing in-tree constructs it that way
    // (`NodeTree::new` is the constructor), which is why this was acceptable.
    pub taffy_attach_faults: usize,
}

impl Default for NodeTree {
    fn default() -> Self {
        Self::new()
    }
}

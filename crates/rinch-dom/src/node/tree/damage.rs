//! [`PaintDamage`], the `NodeTree::damage` group of per-document state.

use crate::node::RawNodeId;
use std::cell::Cell;
use std::collections::HashMap;

/// What the next paint must redraw, and the paint-side caches whose entries
/// it ages: paint-dirty nodes, removed rects, scrollbars, raster and tile caches.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.damage`.
pub struct PaintDamage {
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
    /// [`NodeTree::consume_paint_dirty`](crate::NodeTree::consume_paint_dirty).
    pub(crate) bar_check_parents: Vec<RawNodeId>,
    /// Each scroll container's bars as the last paint consumed them, at
    /// scale 1 ([`crate::paint::scrollbar::scrollbars`]), for the containers
    /// [`crate::paint::bar_watch_scrollers`] has named. A bar is drawn from
    /// the container's **range**, which a change below it moves without
    /// making it dirty (a box moved past its edge, a row grown or removed),
    /// so the damage compares the bars now against these and names the
    /// container's bar strips when they differ — or when it has none here.
    pub(crate) painted_bars: HashMap<RawNodeId, crate::paint::scrollbar::Scrollbars>,
    /// For each painted node that is SVG content (a shape or a group, which
    /// have no box of their own), the ink of what it drew, in its `<svg>`'s
    /// border-box space in CSS px (`paint::svg::content_ink`, renewed per `<svg>`
    /// by `paint::svg::record_content_inks`, #3308):
    /// its old pixels, which a change damages along with the new. `None`
    /// when it drew nothing. Kept here rather than in `PaintedState`, which
    /// every `Node` holds inline (`node_stays_small`).
    pub(crate) painted_svg_ink: HashMap<RawNodeId, Option<peniko::kurbo::Rect>>,
    /// The read-only selection's tint on each `<img>` the last paint drew one
    /// on (`paint::selected_image_tint`: up and down from the image's top, CSS
    /// px). The tint is as tall as the image's line box, so it can change with
    /// nothing of the image's own changed: a new line height, a taller
    /// neighbour, lines that are gone. Every layout compares it
    /// (`RinchDocument::mark_changed_image_tints`), and one that differs
    /// makes the image paint-dirty. Empty while no image is selected.
    pub(crate) painted_image_tints: HashMap<RawNodeId, (f32, f32)>,
    /// The content origin of its IFC root that each painted atomic inline was
    /// placed from, `(padding + border)` left and top, where it is not zero
    /// (`paint::painted_content_box_offset`). Written with `prev_layout`,
    /// which is relative to it.
    pub(crate) painted_content_origins: HashMap<RawNodeId, (f32, f32)>,
    /// What composited the subtree of each painted box that has an
    /// `opacity`, a `filter` or a mask, as last painted (#1395).
    pub(crate) painted_effects: HashMap<RawNodeId, crate::node::PaintedEffects>,
    /// The painted out-of-flow boxes whose host (`Node::hoisted_out_of_flow_to`)
    /// has changed since the last paint, with the host they were painted
    /// under: their painted offset is relative to that box
    /// (`paint::Frame::box_parent`).
    pub(crate) painted_hosts: HashMap<RawNodeId, Option<RawNodeId>>,
    /// Set when the whole document was restyled (a stylesheet, the theme, the
    /// viewport, the device pixel ratio or the root font-size changed —
    /// [`NodeTree::note_full_restyle`](crate::NodeTree::note_full_restyle)). Such a restyle can change the paint of
    /// any node while pushing none of them to `paint_dirty_nodes`, so the paint
    /// that consumes it repaints in full. Cleared by
    /// [`NodeTree::consume_paint_dirty`](crate::NodeTree::consume_paint_dirty).
    pub whole_document_damaged: bool,
    /// The elements that have computed such a `backdrop-filter`, each once
    /// (#2719): damage grows a rect that meets one (`paint::backdrop`). A
    /// removed one, or one whose filter went away, stays in the list;
    /// readers skip it.
    pub backdrop_nodes: Vec<RawNodeId>,
    /// The nodes holding a [`Node::raster_cache`](crate::Node::raster_cache) entry, each once: what
    /// `paint::raster_cache` looks at, so a tree with no cached raster
    /// pays nothing for it.
    pub(crate) raster_cached: std::cell::RefCell<Vec<RawNodeId>>,
    /// The bytes all kept rasters hold (`paint::raster_cache::BUDGET_BYTES`).
    pub(crate) raster_cache_bytes: Cell<usize>,
    /// Counts `paint_document` calls: when a kept raster was last drawn.
    pub(crate) raster_serial: Cell<u64>,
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
}

impl PaintDamage {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            paint_dirty_nodes: Vec::new(),
            paint_dirty_removed_rects: Vec::new(),
            bar_check_parents: Vec::new(),
            painted_bars: HashMap::new(),
            painted_svg_ink: HashMap::new(),
            painted_image_tints: HashMap::new(),
            painted_content_origins: HashMap::new(),
            painted_effects: HashMap::new(),
            painted_hosts: HashMap::new(),
            whole_document_damaged: false,
            backdrop_nodes: Vec::new(),
            raster_cached: std::cell::RefCell::new(Vec::new()),
            raster_cache_bytes: Cell::new(0),
            raster_serial: Cell::new(0),
            #[cfg(feature = "software-renderer")]
            background_tiles: Default::default(),
            minify_deferred: Default::default(),
        }
    }
}

impl Default for PaintDamage {
    fn default() -> Self {
        Self::new()
    }
}

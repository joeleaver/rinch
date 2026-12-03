//! Building a [`NodeTree`] and looking its nodes up, plus the bookkeeping for
//! deferred image minification and the background-tile and raster caches.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};

use style::shared_lock::SharedRwLock;

use crate::image_cache::ImageCache;

use super::{Node, NodeTree, RawNodeId};

impl NodeTree {
    /// Whether the last paint left a picture unfiltered for want of that
    /// frame's minify budget (#2456): the next frame owes it a repaint, which
    /// a host whose loop runs only when something is dirty must ask about
    /// (`App::has_dirty_nodes` does).
    pub fn has_deferred_minify(&self) -> bool {
        !self.minify_deferred.borrow().is_empty()
    }

    /// Mark the nodes [`Self::has_deferred_minify`] names paint-dirty
    /// (`resolve_layout` does too, for a host that calls only that).
    pub fn drain_deferred_minify(&mut self) {
        for id in std::mem::take(self.minify_deferred.get_mut()) {
            self.mark_paint_dirty(id);
        }
    }

    /// The bytes of rasterised background tiles this document holds (#1157).
    #[cfg(feature = "software-renderer")]
    pub fn background_tile_cache_bytes(&self) -> usize {
        self.background_tiles.borrow().bytes()
    }

    /// Record `style`'s `background-image` URLs (every layer's, #1142) and
    /// its `mask-image` ones (#2099) for
    /// `RinchDocument::request_background_image_loads` if it is not cached
    /// yet. Called by the cascade for every style it produces.
    #[inline]
    pub(crate) fn note_background_image(&mut self, style: &crate::computed_style::ComputedStyle) {
        for url in style.paint_image_urls() {
            if !self.image_cache.contains(url)
                && !self.pending_background_urls.iter().any(|u| u == url)
            {
                self.pending_background_urls.push(url.to_string());
            }
        }
    }

    /// Create a new node tree with root and body nodes.
    pub fn new() -> Self {
        let mut nodes = crate::node_slab::NodeSlab::new();
        let mut taffy = taffy::TaffyTree::new();
        let mut taffy_map = HashMap::new();

        // Create shared lock for Stylo CSS engine
        let guard = SharedRwLock::new();

        // Create root (document) node
        let root_id = nodes.vacant_key();
        let mut root = Node::document(root_id, guard.clone());
        let root_taffy = taffy
            .new_leaf(taffy::Style {
                display: taffy::Display::Flex,
                flex_direction: taffy::FlexDirection::Column,
                size: taffy::Size {
                    width: taffy::Dimension::percent(1.0),
                    height: taffy::Dimension::percent(1.0),
                },
                ..Default::default()
            })
            .unwrap();
        root.taffy_id = Some(root_taffy);
        taffy_map.insert(root_taffy, root_id);
        nodes.insert(root);

        // Create html element
        let html_id = nodes.vacant_key();
        let mut html = Node::element(html_id, "html", guard.clone());
        html.parent = Some(root_id);
        let html_taffy = taffy
            .new_leaf(taffy::Style {
                display: taffy::Display::Flex,
                flex_direction: taffy::FlexDirection::Column,
                size: taffy::Size {
                    width: taffy::Dimension::percent(1.0),
                    height: taffy::Dimension::percent(1.0),
                },
                ..Default::default()
            })
            .unwrap();
        html.taffy_id = Some(html_taffy);
        taffy_map.insert(html_taffy, html_id);
        taffy.add_child(root_taffy, html_taffy).unwrap();
        nodes.insert(html);
        nodes[root_id].children.push(html_id);

        // Create body element
        let body_id = nodes.vacant_key();
        let mut body = Node::element(body_id, "body", guard.clone());
        body.parent = Some(html_id);
        let body_taffy = taffy
            .new_leaf(taffy::Style {
                display: taffy::Display::Flex,
                flex_direction: taffy::FlexDirection::Column,
                size: taffy::Size {
                    width: taffy::Dimension::percent(1.0),
                    height: taffy::Dimension::auto(),
                },
                flex_grow: 1.0,
                ..Default::default()
            })
            .unwrap();
        body.taffy_id = Some(body_taffy);
        taffy_map.insert(body_taffy, body_id);
        taffy.add_child(html_taffy, body_taffy).unwrap();
        nodes.insert(body);
        nodes[html_id].children.push(body_id);

        Self {
            nodes,
            root_id,
            html_id,
            body_id,
            dirty_nodes: HashSet::new(),
            paint_dirty_nodes: Vec::new(),
            paint_dirty_removed_rects: Vec::new(),
            bar_check_parents: Vec::new(),
            painted_bars: HashMap::new(),
            whole_document_damaged: false,
            inline_text_shadows: false,
            inline_outlines: false,
            raster_filters: false,
            backdrop_filters: false,
            backdrop_nodes: Vec::new(),
            raster_cached: std::cell::RefCell::new(Vec::new()),
            raster_cache_bytes: Cell::new(0),
            raster_serial: Cell::new(0),
            font_synthesis_weight_off: false,
            text_paint_effects: false,
            style_dirty_nodes: Vec::new(),
            tables_owed: Vec::new(),
            tables: Vec::new(),
            floats: Vec::new(),
            line_clamp_roots: Vec::new(),
            line_clamped: Vec::new(),
            float_avoiders: Vec::new(),
            float_blank_runs: Vec::new(),
            ifc_float_bands: Default::default(),
            cells_to_align: Vec::new(),
            cell_hints: Default::default(),
            dir_auto_seen: Default::default(),
            style_roots: Vec::new(),
            free_prune_steps: 0,
            sibling_mark_steps: 0,
            full_style_walk: true, // The first resolve styles everything
            styles_dirty: true,    // Initial render needs styles
            layout_dirty: true,    // Initial render needs layout
            suppress_inline_restyle: false,
            ifc_dirty: true, // Initial render needs IFC setup
            ifc_full_reason: Some(crate::ifc_scope::IfcFullReason::Initial),
            ifc_seeds: Vec::new(),
            ifc_root_registry: BTreeSet::new(),
            atomic_inline_registry: BTreeSet::new(),
            ancestor_absolutes: BTreeSet::new(),
            placed_absolutes: Vec::new(),
            overflow_absolutes: Default::default(),
            exact_flow: Default::default(),
            deep_overflow: Default::default(),
            inline_font_boxes: Default::default(),
            layout_epoch: 0,
            scroll_epoch: 0,
            smooth_scroll_requests: Vec::new(),
            abs_static_fits: Vec::new(),
            abs_chain_marked: Vec::new(),
            abs_resolve_owed: false,
            abs_late_moves: false,
            abs_inline_cb_seen: false,
            html_align_seen: false,
            taffy,
            taffy_map,
            viewport: crate::layout::Viewport::default(),
            hovered_node: None,
            focused_node: None,
            keyboard_editor: None,
            active_node: None,
            scroll_lock_roots: Vec::new(),
            scroll_lock_exempt: Vec::new(),
            select_value_fresh: HashSet::new(),
            text_selections: HashMap::new(),
            isolated_nodes: 0,
            guard,
            anonymous_block_boxes: Vec::new(),
            split_inlines: Vec::new(),
            ifc_measure_leaves: HashMap::new(),
            active_transitions: HashMap::new(),
            active_animations: HashMap::new(),
            finished_animations: HashMap::new(),
            ended_animations: Vec::new(),
            transitions_enabled: false,
            image_cache: ImageCache::new(),
            image_loader: None,
            pending_background_urls: Vec::new(),
            dirty_ifc_text_roots: Default::default(),
            text_layout_epoch: 0,
            text_layout_stamps: Default::default(),
            relative_offset_roots: Default::default(),
            taffy_computes: 0,
            ifc_setup_passes: 0,
            perf: crate::perf::PerfCounters::default(),
            font_generation: 0,
            text_residency: Default::default(),
            hit_cache: Default::default(),
            region_generation: 0,
            #[cfg(feature = "software-renderer")]
            background_tiles: Default::default(),
            minify_deferred: Default::default(),
            mousemove_handlers: 0,
            title_sources: 0,
            option_elements: 0,
            textarea_elements: 0,
            dirty_text_contexts: HashSet::new(),
            dirty_atomic_inlines: BTreeSet::new(),
            keyword_inline_cb_width: HashMap::new(),
            percent_inline_cb_width: HashMap::new(),
            atomic_cb_height: HashMap::new(),
            auto_inline_percent_content: HashSet::new(),
            atomic_min_content: HashMap::new(),
            atomic_min_dropped: HashSet::new(),
            atomic_min_requests: std::cell::RefCell::new(Vec::new()),
            atomic_contributions_changed: false,
            styled_unrendered: Vec::new(),
            animated_recascade: Vec::new(),
            ifc_measure_cache: Default::default(),
            atomic_leaf_layouts: HashMap::new(),
            atomic_line_baselines: Default::default(),
            line_baselines_superseded: Default::default(),
            stale_line_baselines: Default::default(),
            outside_markers: Vec::new(),
            has_outside_markers: false,
            marker_moves: Vec::new(),
            marker_walk_stamp: 0,
            scroll_into_view_requests: Vec::new(),
            scroll_to_fraction_requests: Vec::new(),
            pending_scroll_clamps: Vec::new(),
            pending_img_errors: Vec::new(),
            textarea_extent_dirty: Vec::new(),
            device_scale: 1.0,
            text_scale: 1.0,
            taffy_attach_faults: 0,
        }
    }

    /// Check if a node ID is valid.
    pub fn contains(&self, id: RawNodeId) -> bool {
        self.nodes.contains(id)
    }

    /// The node an id names, checking its generation: for any id from outside
    /// the tree (see [`crate::node_slab`]).
    pub fn get(&self, id: RawNodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    /// The bytes the rasters kept for `filter` and `backdrop-filter` hold
    /// (#2719), at most [`crate::paint::RASTER_CACHE_BUDGET_BYTES`].
    pub fn raster_cache_bytes(&self) -> usize {
        self.raster_cache_bytes.get()
    }

    /// The node a **tree-internal** id names — see
    /// [`crate::node_slab::NodeSlab::get_live`]: for ids the tree handed itself
    /// during a walk; the generation is asserted in debug builds only.
    #[inline]
    #[track_caller]
    pub fn get_live(&self, id: RawNodeId) -> Option<&Node> {
        self.nodes.get_live(id)
    }

    /// Get a mutable reference to a node.
    pub fn get_mut(&mut self, id: RawNodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id)
    }
}

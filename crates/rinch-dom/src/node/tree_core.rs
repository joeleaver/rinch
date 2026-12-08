//! Building a [`NodeTree`] and looking its nodes up, plus the bookkeeping for
//! deferred image minification and the background-tile and raster caches.

use style::shared_lock::SharedRwLock;

use crate::image_cache::ImageCache;

use super::tree::{
    Animations, AtomicInlineCaches, BlockStructure, ElementCounts, IfcState, Interaction,
    Invalidation, OutOfFlowState, PaintDamage, PaintFeatures, PendingImages, ScrollState,
};
use super::{Node, NodeContext, NodeTree, RawNodeId};

impl NodeTree {
    /// The DOM node Taffy node `taffy_id` stands for, read from its context
    /// ([`super::dom_node_of`]): `None` for an IFC measure leaf, which stands
    /// for none, and for a Taffy node whose DOM node was freed.
    #[inline]
    pub fn dom_node_of(&self, taffy_id: taffy::NodeId) -> Option<RawNodeId> {
        super::dom_node_of(&self.taffy, &self.nodes, taffy_id)
    }

    /// Whether the last paint left a picture unfiltered for want of that
    /// frame's minify budget (#2456): the next frame owes it a repaint, which
    /// a host whose loop runs only when something is dirty must ask about
    /// (`App::has_dirty_nodes` does).
    pub fn has_deferred_minify(&self) -> bool {
        !self.damage.minify_deferred.borrow().is_empty()
    }

    /// Mark the nodes [`Self::has_deferred_minify`] names paint-dirty
    /// (`resolve_layout` does too, for a host that calls only that).
    pub fn drain_deferred_minify(&mut self) {
        for id in std::mem::take(self.damage.minify_deferred.get_mut()) {
            self.mark_paint_dirty(id);
        }
    }

    /// The bytes of rasterised background tiles this document holds (#1157).
    #[cfg(feature = "software-renderer")]
    pub fn background_tile_cache_bytes(&self) -> usize {
        self.damage.background_tiles.borrow().bytes()
    }

    /// Record `style`'s `background-image` URLs (every layer's, #1142) and
    /// its `mask-image` ones (#2099) for
    /// `RinchDocument::request_background_image_loads` if it is not cached
    /// yet. Called by the cascade for every style it produces.
    #[inline]
    pub(crate) fn note_background_image(&mut self, style: &crate::computed_style::ComputedStyle) {
        for url in style.paint_image_urls() {
            if !self.image_cache.contains(url)
                && !self.images.pending_background_urls.iter().any(|u| u == url)
            {
                self.images.pending_background_urls.push(url.to_string());
            }
        }
    }

    /// Create a new node tree with root and body nodes.
    pub fn new() -> Self {
        let mut nodes = crate::node_slab::NodeSlab::new();
        let mut taffy = super::LayoutTree::new();

        // Create shared lock for Stylo CSS engine
        let guard = SharedRwLock::new();

        // Create root (document) node
        let root_id = nodes.vacant_key();
        let mut root = Node::document(root_id, guard.clone());
        let root_taffy = taffy
            .new_box(
                super::LayoutBoxId::node(root_id),
                taffy::Style {
                    display: taffy::Display::Flex,
                    flex_direction: taffy::FlexDirection::Column,
                    size: taffy::Size {
                        width: taffy::Dimension::percent(1.0),
                        height: taffy::Dimension::percent(1.0),
                    },
                    ..Default::default()
                },
                Some(NodeContext::Element(root_id)),
            )
            .unwrap();
        root.taffy_id = Some(root_taffy);
        nodes.insert(root);

        // Create html element
        let html_id = nodes.vacant_key();
        let mut html = Node::element(html_id, "html", guard.clone());
        html.parent = Some(root_id);
        let html_taffy = taffy
            .new_box(
                super::LayoutBoxId::node(html_id),
                taffy::Style {
                    display: taffy::Display::Flex,
                    flex_direction: taffy::FlexDirection::Column,
                    size: taffy::Size {
                        width: taffy::Dimension::percent(1.0),
                        height: taffy::Dimension::percent(1.0),
                    },
                    ..Default::default()
                },
                Some(NodeContext::Element(html_id)),
            )
            .unwrap();
        html.taffy_id = Some(html_taffy);
        taffy.add_child(root_taffy, html_taffy).unwrap();
        nodes.insert(html);
        nodes[root_id].children.push(html_id);

        // Create body element
        let body_id = nodes.vacant_key();
        let mut body = Node::element(body_id, "body", guard.clone());
        body.parent = Some(html_id);
        let body_taffy = taffy
            .new_box(
                super::LayoutBoxId::node(body_id),
                taffy::Style {
                    display: taffy::Display::Flex,
                    flex_direction: taffy::FlexDirection::Column,
                    size: taffy::Size {
                        width: taffy::Dimension::percent(1.0),
                        height: taffy::Dimension::auto(),
                    },
                    flex_grow: 1.0,
                    ..Default::default()
                },
                Some(NodeContext::Element(body_id)),
            )
            .unwrap();
        body.taffy_id = Some(body_taffy);
        taffy.add_child(html_taffy, body_taffy).unwrap();
        nodes.insert(body);
        nodes[html_id].children.push(body_id);

        Self {
            nodes,
            root_id,
            html_id,
            body_id,
            cell_hints: Default::default(),
            declaration_blocks: Default::default(),
            cascade_sharing: Default::default(),
            dir_auto_seen: Default::default(),
            taffy,
            viewport: crate::layout::Viewport::default(),
            guard,
            image_cache: ImageCache::new(),
            image_loader: None,
            taffy_computes: 0,
            ifc_setup_passes: 0,
            perf: crate::perf::PerfCounters::default(),
            font_generation: 0,
            text_residency: Default::default(),
            hit_cache: Default::default(),
            region_generation: 0,
            device_scale: 1.0,
            text_scale: 1.0,
            invalidation: Invalidation::new(),
            damage: PaintDamage::new(),
            paint_features: PaintFeatures::new(),
            ifc: IfcState::new(),
            atomic: AtomicInlineCaches::new(),
            blocks: BlockStructure::new(),
            out_of_flow: OutOfFlowState::new(),
            scroll: ScrollState::new(),
            interaction: Interaction::new(),
            animations: Animations::new(),
            images: PendingImages::new(),
            counts: ElementCounts::new(),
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
        self.damage.raster_cache_bytes.get()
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

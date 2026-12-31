//! Creating a [`RinchDocument`].

use super::DeviceParams;
use super::RinchDocument;
use super::build_device;
use super::set_stylo_prefs;
use crate::node::NodeTree;
use style::context::QuirksMode;
use style::stylist::Stylist;

impl RinchDocument {
    /// Process-unique document identity (see
    /// [`DomTree::doc_key`](rinch_core::dom::DomTree::doc_key)) —
    /// inherent accessor so callers holding a concrete `RinchDocument` don't
    /// need the trait in scope.
    pub fn doc_key(&self) -> u64 {
        self.doc_key
    }

    /// Create a new document with root and body nodes.
    pub fn new() -> Self {
        set_stylo_prefs();

        // Create the Stylo Device with default viewport and settings
        let device_params = DeviceParams::default();
        let device = build_device(800.0, 600.0, &device_params);

        let stylist = Stylist::new(device, QuirksMode::NoQuirks);

        let mut doc = Self {
            doc_key: rinch_core::dom::next_doc_key(),
            animation_clock_ms: None,
            tree: NodeTree::new(),
            font_cx: crate::fonts::new_font_context(),
            layout_cx: parley::LayoutContext::new(),
            stylist,
            device_params,
            theme_stylesheet: None,
            component_sheets: None,
            author_stylesheets: Vec::new(),
            reduced_motion: crate::reduced_motion::prefers_reduced_motion(),
            motion_sheets: Vec::new(),
            style_elements: Vec::new(),
            style_element_sheets: Vec::new(),
            style_elements_stale: false,
            sheet_invalidations_pending: false,
            author_layer_order: Vec::new(),
            layered_sheets: std::collections::HashSet::new(),
            has_bare_focus_rules: false,
            viewport_units_used: false,
            root_line_height_used: false,
            media_font_used: false,
            has_before_rules: true,
            has_after_rules: true,
            snapshots: style::selector_parser::SnapshotMap::new(),
            snapshot_ids: Vec::new(),
            relative_pending: Default::default(),
            mid_frame: Default::default(),
            style_root_order: Vec::new(),
            style_bloom: Box::default(),
            style_bloom_filled: Vec::new(),
            style_sharing: Default::default(),
        };

        // `reload_image` reaches every live document that holds the source,
        // by its key: the cache records its sources under it (#1493).
        crate::image_cache::register_document(doc.doc_key);
        doc.tree.image_cache.set_doc_key(doc.doc_key);

        // Set up default file-based image loader
        // One instance for the process, so documents share their decodes (#2757).
        doc.tree.image_loader = Some(crate::image_cache::default_file_loader());

        // Load User-Agent stylesheet with default display values for HTML elements
        doc.load_ua_stylesheet();

        doc
    }
}

//! Building a [`Node`]: the document, element, text and comment constructors,
//! the attribute writes that keep its interned `id` and its text-selection
//! mark in step with its attributes, and the accessors that read them back
//! (`id_atom`, `highlight_owner`, `carries_text_selection`).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use atomic_refcell::AtomicRefCell;
use selectors::matching::ElementSelectorFlags;
use style::Atom;
use style::shared_lock::SharedRwLock;

use crate::computed_style::SharedComputedStyle;

use super::display::default_display_for_tag;
use super::{
    DirtyFlags, DisplayMode, ElementData, LayoutResult, Node, NodeKind, RawNodeId, StyloData,
    TextData,
};

impl Node {
    /// Write one attribute, keeping the interned `id` in step (#675).
    ///
    /// The write path that keeps the interned `id` correct, and therefore the
    /// only one an `id` write may take. It is **not** the only writer of
    /// [`Node::attributes`] — that field is `pub` and other code writes
    /// non-`id` keys directly — so nothing but [`Node::id_atom`]'s debug assert
    /// enforces this. `id` is the one attribute Stylo needs as a stored `Atom`
    /// rather than a `String` (see the field's own docs), because
    /// `TElement::id()` hands back a reference.
    pub fn write_attribute(&mut self, name: &str, value: &str) {
        if name == "id" {
            self.id_atom = Some(Atom::from(value));
        } else if name == "data-text-sel" {
            self.text_sel = value == "true";
        }
        self.attributes.insert(name.to_string(), value.to_string());
    }

    /// Remove one attribute, keeping the interned `id` in step (#675).
    ///
    /// Clearing the atom is the half that makes `#a { … }` stop applying when
    /// the `id` is removed at runtime; leaving it set would keep the element in
    /// the id bucket forever.
    pub fn erase_attribute(&mut self, name: &str) {
        if name == "id" {
            self.id_atom = None;
        } else if name == "data-text-sel" {
            self.text_sel = false;
        }
        self.attributes.remove(name);
    }

    /// The interned `id` attribute, or `None` when the node carries none.
    ///
    /// This is what `TElement::id()` hands to Stylo's bucket lookup (#675).
    pub fn id_atom(&self) -> Option<&Atom> {
        debug_assert_eq!(
            self.id_atom.as_deref(),
            self.attributes.get("id").map(|s| s.as_str()),
            "Node::id_atom drifted from the `id` attribute — something wrote \
             `attributes` directly instead of through `write_attribute` / \
             `erase_attribute`, which silently un-fixes #675",
        );
        self.id_atom.as_ref()
    }

    /// The node whose content this box is painted as a highlight of, if any
    /// (#2666, [`rinch_core::dom::DomContent::set_highlight_owner`]).
    #[inline]
    pub fn highlight_owner(&self) -> Option<RawNodeId> {
        self.highlight_owner
    }

    /// Whether the node carries `data-text-sel="true"` (a read-only text
    /// selection), without hashing the attribute name.
    #[inline]
    pub fn carries_text_selection(&self) -> bool {
        debug_assert_eq!(
            self.text_sel,
            self.attributes.get("data-text-sel").map(String::as_str) == Some("true"),
            "Node::text_sel drifted from `data-text-sel` — something wrote \
             `attributes` directly instead of through `write_attribute` / \
             `erase_attribute`",
        );
        self.text_sel
    }

    /// Create a new document root node.
    pub fn document(id: RawNodeId, guard: SharedRwLock) -> Self {
        Self {
            id,
            kind: NodeKind::Document,
            parent: None,
            children: Vec::new(),
            attributes: HashMap::new(),
            id_atom: None,
            text_sel: false,
            highlight_owner: None,
            spelling: None,
            value_dirty: false,
            img_size_ignored: false,
            input_scroll_x: Cell::new(f32::NAN),
            dirty: DirtyFlags::empty(),
            scroll_offset: (0.0, 0.0),
            scroll_remainder: (0.0, 0.0),
            taffy_id: None,
            layout: LayoutResult::default(),
            natural_inline_size: (0.0, 0.0),
            natural_max_width: 0.0,
            atomic_baseline: None,
            atomic_baseline_known: false,
            prev_layout: LayoutResult::default(),
            painted: None,
            display_mode: DisplayMode::Block,
            ifc_root: None,
            text_layout: None,
            cached_text_parley: None,
            computed_style_str: String::new(),
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hoisted_out_of_flow_to: None,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            abs_static_anchor: crate::out_of_flow::StaticAnchor::EDGE,
            is_pseudo_element: false,
            is_generated_after: false,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            transition_specs: Vec::new(),
            animation_specs: Vec::new(),
            has_been_styled: false,
            styled_unrendered: false,
            // Stylo fields
            stylo_element_data: StyloData::default(),
            selector_flags: AtomicRefCell::new(ElementSelectorFlags::empty()),
            has_snapshot: false,
            snapshot_handled: AtomicBool::new(false),
            guard,
            style_attribute_cache: None,
            base_style: None,
            presentational_hints: None,
            table_cell: None,
            table_box: None,
            anon_cell: None,
            selectedness: None,
            hover_sensitive: Cell::new(false),
            active_sensitive: Cell::new(false),
            focus_sensitive: Cell::new(false),
            uses_viewport_units: Cell::new(false),
            is_flex_or_grid_item: Cell::new(false),
            phase_extent: Cell::new((0, [0.0; 4])),
            phase_split: Cell::new(0),
            containing_block_height_definite: Cell::new(false),
            filter_creates_stacking_context: Cell::new(false),
            raster_cache: std::cell::RefCell::new(None),
            style_dirty_descendants: Cell::new(false),
            later_siblings_marked: Cell::new(0),
            content_reads_attrs: Cell::new(false),
            inline_style_unmatched: Cell::new(false),
            style_isolated: false,
            under_isolated: Cell::new(false),
            form_caches: Default::default(),
            estimated_height: None,
            rare_layout: None,
            paint_watch: std::cell::Cell::new(false),
            contents_spliced: false,
            ifc_detached: false,
        }
    }

    /// Create a new element node.
    pub fn element(id: RawNodeId, tag: &str, guard: SharedRwLock) -> Self {
        let display_mode = default_display_for_tag(tag);
        Self {
            id,
            kind: NodeKind::Element(ElementData {
                tag: tag.to_string(),
            }),
            parent: None,
            children: Vec::new(),
            attributes: HashMap::new(),
            id_atom: None,
            text_sel: false,
            highlight_owner: None,
            spelling: None,
            value_dirty: false,
            img_size_ignored: false,
            input_scroll_x: Cell::new(f32::NAN),
            dirty: DirtyFlags::STYLE | DirtyFlags::LAYOUT,
            scroll_offset: (0.0, 0.0),
            scroll_remainder: (0.0, 0.0),
            taffy_id: None,
            layout: LayoutResult::default(),
            natural_inline_size: (0.0, 0.0),
            natural_max_width: 0.0,
            atomic_baseline: None,
            atomic_baseline_known: false,
            prev_layout: LayoutResult::default(),
            painted: None,
            display_mode,
            ifc_root: None,
            text_layout: None,
            cached_text_parley: None,
            computed_style_str: String::new(),
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hoisted_out_of_flow_to: None,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            abs_static_anchor: crate::out_of_flow::StaticAnchor::EDGE,
            is_pseudo_element: false,
            is_generated_after: false,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            transition_specs: Vec::new(),
            animation_specs: Vec::new(),
            has_been_styled: false,
            styled_unrendered: false,
            // Stylo fields
            stylo_element_data: StyloData::default(),
            selector_flags: AtomicRefCell::new(ElementSelectorFlags::empty()),
            has_snapshot: false,
            snapshot_handled: AtomicBool::new(false),
            guard,
            style_attribute_cache: None,
            base_style: None,
            presentational_hints: None,
            table_cell: None,
            table_box: None,
            anon_cell: None,
            selectedness: None,
            hover_sensitive: Cell::new(false),
            active_sensitive: Cell::new(false),
            focus_sensitive: Cell::new(false),
            uses_viewport_units: Cell::new(false),
            is_flex_or_grid_item: Cell::new(false),
            phase_extent: Cell::new((0, [0.0; 4])),
            phase_split: Cell::new(0),
            containing_block_height_definite: Cell::new(false),
            filter_creates_stacking_context: Cell::new(false),
            raster_cache: std::cell::RefCell::new(None),
            style_dirty_descendants: Cell::new(false),
            later_siblings_marked: Cell::new(0),
            content_reads_attrs: Cell::new(false),
            inline_style_unmatched: Cell::new(false),
            style_isolated: false,
            under_isolated: Cell::new(false),
            form_caches: Default::default(),
            estimated_height: None,
            rare_layout: None,
            paint_watch: std::cell::Cell::new(false),
            contents_spliced: false,
            ifc_detached: false,
        }
    }

    /// Create a new text node.
    pub fn text(id: RawNodeId, content: &str, guard: SharedRwLock) -> Self {
        Self {
            id,
            kind: NodeKind::Text(TextData {
                content: content.to_string(),
            }),
            parent: None,
            children: Vec::new(),
            attributes: HashMap::new(),
            id_atom: None,
            text_sel: false,
            highlight_owner: None,
            spelling: None,
            value_dirty: false,
            img_size_ignored: false,
            input_scroll_x: Cell::new(f32::NAN),
            dirty: DirtyFlags::LAYOUT,
            scroll_offset: (0.0, 0.0),
            scroll_remainder: (0.0, 0.0),
            taffy_id: None,
            layout: LayoutResult::default(),
            natural_inline_size: (0.0, 0.0),
            natural_max_width: 0.0,
            atomic_baseline: None,
            atomic_baseline_known: false,
            prev_layout: LayoutResult::default(),
            painted: None,
            display_mode: DisplayMode::Inline,
            ifc_root: None,
            text_layout: None,
            cached_text_parley: None,
            computed_style_str: String::new(),
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hoisted_out_of_flow_to: None,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            abs_static_anchor: crate::out_of_flow::StaticAnchor::EDGE,
            is_pseudo_element: false,
            is_generated_after: false,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            transition_specs: Vec::new(),
            animation_specs: Vec::new(),
            has_been_styled: false,
            styled_unrendered: false,
            // Stylo fields
            stylo_element_data: StyloData::default(),
            selector_flags: AtomicRefCell::new(ElementSelectorFlags::empty()),
            has_snapshot: false,
            snapshot_handled: AtomicBool::new(false),
            guard,
            style_attribute_cache: None,
            base_style: None,
            presentational_hints: None,
            table_cell: None,
            table_box: None,
            anon_cell: None,
            selectedness: None,
            hover_sensitive: Cell::new(false),
            active_sensitive: Cell::new(false),
            focus_sensitive: Cell::new(false),
            uses_viewport_units: Cell::new(false),
            is_flex_or_grid_item: Cell::new(false),
            phase_extent: Cell::new((0, [0.0; 4])),
            phase_split: Cell::new(0),
            containing_block_height_definite: Cell::new(false),
            filter_creates_stacking_context: Cell::new(false),
            raster_cache: std::cell::RefCell::new(None),
            style_dirty_descendants: Cell::new(false),
            later_siblings_marked: Cell::new(0),
            content_reads_attrs: Cell::new(false),
            inline_style_unmatched: Cell::new(false),
            style_isolated: false,
            under_isolated: Cell::new(false),
            form_caches: Default::default(),
            estimated_height: None,
            rare_layout: None,
            paint_watch: std::cell::Cell::new(false),
            contents_spliced: false,
            ifc_detached: false,
        }
    }

    /// Create a new comment node.
    pub fn comment(id: RawNodeId, text: &str, guard: SharedRwLock) -> Self {
        Self {
            id,
            kind: NodeKind::Comment(text.to_string()),
            parent: None,
            children: Vec::new(),
            attributes: HashMap::new(),
            id_atom: None,
            text_sel: false,
            highlight_owner: None,
            spelling: None,
            value_dirty: false,
            img_size_ignored: false,
            input_scroll_x: Cell::new(f32::NAN),
            dirty: DirtyFlags::empty(),
            scroll_offset: (0.0, 0.0),
            scroll_remainder: (0.0, 0.0),
            taffy_id: None,
            layout: LayoutResult::default(),
            natural_inline_size: (0.0, 0.0),
            natural_max_width: 0.0,
            atomic_baseline: None,
            atomic_baseline_known: false,
            prev_layout: LayoutResult::default(),
            painted: None,
            display_mode: DisplayMode::Inline,
            ifc_root: None,
            text_layout: None,
            cached_text_parley: None,
            computed_style_str: String::new(),
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hoisted_out_of_flow_to: None,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            abs_static_anchor: crate::out_of_flow::StaticAnchor::EDGE,
            is_pseudo_element: false,
            is_generated_after: false,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            transition_specs: Vec::new(),
            animation_specs: Vec::new(),
            has_been_styled: false,
            styled_unrendered: false,
            // Stylo fields
            stylo_element_data: StyloData::default(),
            selector_flags: AtomicRefCell::new(ElementSelectorFlags::empty()),
            has_snapshot: false,
            snapshot_handled: AtomicBool::new(false),
            guard,
            style_attribute_cache: None,
            base_style: None,
            presentational_hints: None,
            table_cell: None,
            table_box: None,
            anon_cell: None,
            selectedness: None,
            hover_sensitive: Cell::new(false),
            active_sensitive: Cell::new(false),
            focus_sensitive: Cell::new(false),
            uses_viewport_units: Cell::new(false),
            is_flex_or_grid_item: Cell::new(false),
            phase_extent: Cell::new((0, [0.0; 4])),
            phase_split: Cell::new(0),
            containing_block_height_definite: Cell::new(false),
            filter_creates_stacking_context: Cell::new(false),
            raster_cache: std::cell::RefCell::new(None),
            style_dirty_descendants: Cell::new(false),
            later_siblings_marked: Cell::new(0),
            content_reads_attrs: Cell::new(false),
            inline_style_unmatched: Cell::new(false),
            style_isolated: false,
            under_isolated: Cell::new(false),
            form_caches: Default::default(),
            estimated_height: None,
            rare_layout: None,
            paint_watch: std::cell::Cell::new(false),
            contents_spliced: false,
            ifc_detached: false,
        }
    }
}

//! Building a [`Node`]: the document, element, text and comment constructors,
//! the attribute writes that keep its interned `id` and its text-selection
//! mark in step with its attributes, and the accessors that read them back
//! (`id_atom`, `highlight_owner`, `carries_text_selection`).

use std::cell::Cell;
use std::sync::atomic::AtomicBool;

use atomic_refcell::AtomicRefCell;
use selectors::matching::ElementSelectorFlags;
use style::Atom;
use style::shared_lock::SharedRwLock;

use crate::computed_style::SharedComputedStyle;

use super::display::default_display_for_tag;
use super::{
    Attributes, DirtyFlags, DisplayMode, ElementData, GeneratedBox, LayoutResult, Node, NodeKind,
    RawNodeId, StyloData, TextData,
};

impl Node {
    /// This element's attributes. Read-only: every write goes through
    /// [`Node::write_attribute`] / [`Node::erase_attribute`].
    #[inline]
    pub fn attributes(&self) -> &Attributes {
        &self.attributes
    }

    /// Write one attribute, keeping the interned `id` (#675) and the
    /// text-selection mark in step.
    ///
    /// With [`Node::erase_attribute`], the only writer of
    /// [`Node::attributes`]. `id` is the one attribute Stylo needs as a
    /// stored `Atom` of its own (see the `id_atom` field's docs), because
    /// `TElement::id()` hands back a reference.
    pub fn write_attribute(&mut self, name: &str, value: &str) {
        if name == "id" {
            self.id_atom = Some(Atom::from(value));
        } else if name == "data-text-sel" {
            self.text_sel = value == "true";
        }
        self.attributes.set(name, value);
    }

    /// Write the live value of a form control the user (or rinch on their
    /// behalf) changed: the `value` attribute, with an `<input>`'s value as
    /// the app wrote it kept as its default value ([`Self::default_value`]),
    /// as a browser's typing changes `.value` and not the attribute. An app's
    /// own `value` write (`set_attribute`) makes the attribute the default
    /// again.
    pub fn write_live_value(&mut self, value: &str) {
        if self.tag() == Some("input") && self.authored_value().is_none() {
            let authored = self.attributes.get("value").unwrap_or("").into();
            self.set_authored_value(Some(authored));
        }
        self.write_attribute("value", value);
    }

    /// An `<input>`'s default value: its `value` attribute as the app wrote
    /// it, which a live value written since ([`Self::write_live_value`]) does
    /// not replace. `None` for no attribute (or an empty one).
    pub fn default_value(&self) -> Option<&str> {
        match self.authored_value() {
            Some(v) => Some(v).filter(|v| !v.is_empty()),
            None => self.attributes.get("value"),
        }
    }

    /// Remove one attribute, keeping the interned `id` in step (#675);
    /// whether the element carried it.
    ///
    /// Clearing the atom is the half that makes `#a { … }` stop applying when
    /// the `id` is removed at runtime; leaving it set would keep the element in
    /// the id bucket forever.
    pub fn erase_attribute(&mut self, name: &str) -> bool {
        if name == "id" {
            self.id_atom = None;
        } else if name == "data-text-sel" {
            self.text_sel = false;
        }
        self.attributes.remove(name)
    }

    /// The interned `id` attribute, or `None` when the node carries none.
    ///
    /// This is what `TElement::id()` hands to Stylo's bucket lookup (#675).
    #[inline]
    pub fn id_atom(&self) -> Option<&Atom> {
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
        self.text_sel
    }

    /// Create a new document root node.
    pub fn document(id: RawNodeId, guard: SharedRwLock) -> Self {
        Self {
            id,
            kind: NodeKind::Document,
            parent: None,
            children: Vec::new(),
            attributes: Attributes::default(),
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
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            focus_visible_forced: None,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            is_pseudo_element: false,
            generated: GeneratedBox::None,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            motion: None,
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
            attributes: Attributes::default(),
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
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            focus_visible_forced: None,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            is_pseudo_element: false,
            generated: GeneratedBox::None,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            motion: None,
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
            attributes: Attributes::default(),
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
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            focus_visible_forced: None,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            is_pseudo_element: false,
            generated: GeneratedBox::None,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            motion: None,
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
            attributes: Attributes::default(),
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
            is_hovered: false,
            is_focused: false,
            is_focus_visible: false,
            focus_visible_forced: None,
            is_active: false,
            is_anonymous_block_box: false,
            run_members: Vec::new(),
            run_box: None,
            run_boxes: Vec::new(),
            contributes_in_flow_block: false,
            hosts_hoisted_out_of_flow: false,
            on_abs_chain: false,
            fixed_contained: false,
            abs_ancestor_recorded: false,
            abs_ancestor_baked: false,
            is_pseudo_element: false,
            generated: GeneratedBox::None,
            outside_marker: None,
            marker_walk: 0,
            computed_style: SharedComputedStyle::default(),
            motion: None,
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

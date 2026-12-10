//! Building a node's Taffy style from its computed style, and the re-syncs
//! that rewrite one outside a cascade: out-of-flow descendants, estimated
//! heights, list-marker floors and table cells.

use crate::RinchDocument;
use crate::node::DisplayMode;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Re-answer [`crate::node::Node::fixed_contained`] for every `position:
    /// fixed` element under `node_id` (not the node) whose containing block
    /// `node_id` can be — none below a nearer containing block of fixed boxes
    /// — and push every one of them to `out`, for a Taffy re-sync (#1372).
    /// All of them, not only those whose flag flipped: a box that stays
    /// contained has still changed containing block when `node_id` starts or
    /// stops being one between it and an outer one (`a > b > c > fixed`, `c`
    /// losing `contain: paint`: the box moves from `c` to `b`), and its size
    /// is baked from that block.
    pub(crate) fn resync_fixed_descendants(
        &mut self,
        node_id: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        let mut stack: Vec<RawNodeId> = self.tree.nodes[node_id].children.clone();
        while let Some(c) = stack.pop() {
            let Some(child) = self.tree.nodes.get(c) else {
                continue;
            };
            let below = !child.establishes_fixed_containing_block();
            if child.computed_style.position == crate::computed_style::PositionValue::Fixed {
                crate::out_of_flow::sync_fixed_containment(&mut self.tree, c);
                out.push(c);
            }
            if below {
                stack.extend(self.tree.nodes[c].children.iter().copied());
            }
        }
    }

    /// Every `position: absolute` element under `node_id` (not the node).
    pub(crate) fn collect_absolute_descendants(
        &self,
        node_id: RawNodeId,
        out: &mut Vec<RawNodeId>,
    ) {
        for &c in &self.tree.nodes[node_id].children {
            let child = &self.tree.nodes[c];
            if matches!(
                child.computed_style.position,
                crate::computed_style::PositionValue::Absolute
            ) {
                out.push(c);
            }
            // A box below a nearer containing
            // block resolves against that one whatever `node_id` does.
            if child.establishes_abs_containing_block() {
                continue;
            }
            self.collect_absolute_descendants(c, out);
        }
    }

    /// Collapse `node_id` to a fixed `height` with no text layout, or
    /// (`None`) give it its own layout back: the verb block virtualization
    /// toggles a block with (`Node::estimated_height`). Answers whether
    /// anything changed.
    ///
    /// A collapse is not a style change, so it is applied to the node's Taffy
    /// style directly (`Self::rewrite_taffy_style`) rather than through a
    /// cascade of the node: a long document collapses thousands of blocks when
    /// it opens, and each used to be cascaded again for it. A block given its
    /// layout back is still cascaded (a handful a frame): its text laid out
    /// without one had no caret geometry (the #845 tests in `rinch`). Its IFC changes
    /// (the root measures to the estimate and paints nothing while collapsed;
    /// `estimated_height` is part of its content signature) and nothing
    /// structural anywhere else, so it seeds a **scoped** structural pass
    /// over itself (`crate::ifc_scope`), not the whole-document one.
    pub fn set_estimated_height(&mut self, node_id: RawNodeId, height: Option<f32>) -> bool {
        let Some(node) = self.tree.nodes.get_mut(node_id) else {
            return false;
        };
        if node.estimated_height == height {
            return false;
        }
        node.estimated_height = height;
        self.tree
            .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Children);
        if height.is_none() {
            self.tree.ifc.dirty_ifc_text_roots.insert(node_id);
            self.tree.invalidation.style_dirty_nodes.push(node_id);
            self.tree.invalidation.styles_dirty = true;
        }
        self.rewrite_taffy_style(node_id);
        // Its text appears or goes where it stands, whether or not its box
        // moved.
        self.tree.damage.paint_dirty_nodes.push(node_id);
        self.tree.invalidation.layout_dirty = true;
        true
    }

    /// Write `node_id`'s Taffy style again from its computed values, as the
    /// cascade writes it (`apply_stylo_styles_to_taffy`, through
    /// [`Self::compose_taffy_style`]): the body's overrides, an out-of-flow
    /// box's containing-block size (`bake_at_style_site`), a collapsed block's
    /// estimated height. Every override the box held is dropped, as the
    /// cascade's write drops them. A
    /// `display: contents` wrapper's style is `sync_display_contents`'s, and is
    /// left alone. For a site that changes what an already-cascaded box's
    /// style is built from (a table's placement, a cell's height).
    pub(crate) fn rewrite_taffy_style(&mut self, node_id: RawNodeId) {
        let Some(node) = self.tree.nodes.get_live(node_id) else {
            return;
        };
        let Some(t) = self.tree.taffy.taffy_of_node(node.id) else {
            return;
        };
        if !node.is_element()
            || node.computed_style.display == crate::computed_style::DisplayValue::Contents
        {
            return;
        }
        let composed = self.compose_taffy_style(node_id);
        self.store_composed_taffy_style(t, composed);
        self.tree.invalidation.layout_dirty = true;
    }

    /// The Taffy style `node_id`'s computed values produce — the one
    /// rebuild every site that re-syncs a node's Taffy style from
    /// `computed_style` starts from (the cascade's sync and both tick
    /// re-syncs). It carries what the computed values alone cannot: a table's
    /// part's place, from its table's last rebuild (`table_layout`).
    pub(crate) fn taffy_style_from_computed(&self, node_id: RawNodeId) -> taffy::Style {
        let dd = self.default_display_for_node(node_id);
        let mut style = self.tree.nodes[node_id].computed_style.to_taffy_style(dd);
        // `justify-self: left | right` and a baseline value are resolved
        // against the alignment container — the parent box — not the box
        // itself: its `direction` (#1995) and whether it is a block container
        // (#1985). A `display: contents` parent generates no box; the one
        // above it is the container.
        let own = &self.tree.nodes[node_id].computed_style;
        // An absolutely positioned box that was inline-level before
        // `position` blockified it keeps its place in the line: in a block
        // container neither its `justify-self` nor the container's
        // `justify-items` moves it (Chrome 157, `abs_end_span` and
        // `abs_items_end_span` in `justify_direction_1995_tests.rs`), where
        // a block-level one is aligned in the container's content box (#2541).
        let inline_level_abs = own.inline_level_before_blockify
            && matches!(
                own.position,
                crate::computed_style::PositionValue::Absolute
                    | crate::computed_style::PositionValue::Fixed
            );
        if own.justify_self.is_some() || inline_level_abs {
            let mut parent = self.tree.nodes[node_id].parent;
            while let Some(p) = parent {
                let n = &self.tree.nodes[p];
                if n.is_element()
                    && n.computed_style.display == crate::computed_style::DisplayValue::Contents
                {
                    parent = n.parent;
                } else {
                    break;
                }
            }
            if let Some(p) = parent {
                let cs = &self.tree.nodes[p].computed_style;
                let rtl = !crate::ifc::css_direction_is_ltr(&self.tree.nodes, p);
                let in_block = cs.display.to_taffy() == taffy::Display::Block;
                if inline_level_abs && in_block {
                    style.justify_self = Some(taffy::JustifySelf::START);
                } else if let Some(value) = self.tree.nodes[node_id].computed_style.justify_self {
                    style.justify_self = Some(value.to_taffy(rtl, in_block));
                }
            }
        }
        // A relative `display: inline` element is moved by its span in the
        // IFC's lines (`InlineRelativeSpan`, #2346), never by Taffy, which
        // lays out no box for it (an inline member is detached from Taffy).
        // Without its insets, a change of one sets no Taffy style and so no
        // compute (#2412).
        if self.tree.nodes[node_id].display_mode == DisplayMode::Inline {
            style.inset = taffy::Rect::auto();
        }
        // A `<rect>`'s `width` and `height` are its SVG geometry, which its
        // `<svg>` paints (#3308): nothing lays the element out, so they size
        // no Taffy box, and a change or a transition of them runs no layout
        // (`TransitionProperty::affects_layout_of`).
        if self.tree.nodes[node_id]
            .tag()
            .is_some_and(crate::svg_hints::sizes_by_geometry)
        {
            style.size = taffy::Size::auto();
        }
        // A block container does not stretch a replaced element to its width
        // (CSS 2.1 §10.3.4); Taffy's block layout reads this flag (#1173, and
        // #788 for an `<img>`).
        style.item_is_replaced =
            crate::replaced::is_unstretched_replaced(&self.tree.nodes[node_id]);
        // A grid keeps a replaced element at its natural size in its area:
        // its `normal` self-alignment is `start`, not `stretch` (css-align-3
        // §6.1; #1280, #2700). Not a text control's, which stretches, nor a
        // failed image's (`replaced::normal_aligns_as_start`). Re-derived by
        // `sync_img_placeholder` when a load lands.
        style.normal_aligns_as_start =
            crate::replaced::normal_aligns_as_start(&self.tree, &self.tree.nodes[node_id]);
        // A replaced element's `aspect-ratio` is weighed against its natural
        // ratio by its measure (`AspectRatioValue::used`, #1286): Taffy, which
        // knows no natural ratio, would apply `auto <ratio>`'s even where the
        // element has its own.
        if crate::replaced::measures_aspect_ratio(&self.tree.nodes[node_id]) {
            style.aspect_ratio = None;
        }
        // An image too small to draw its placeholder box in shows its alt text
        // inline at the text's size, its own size ignored, as Chrome does
        // (#2309, review of #2313). Re-derived by `sync_img_placeholder`.
        if crate::img_placeholder::ignores_size(&self.tree, &self.tree.nodes[node_id]) {
            style.size = taffy::Size::auto();
        }
        // Nor does an internal table box take one (css-sizing-4 §5.1): a
        // cell, a row, a row group (Chrome 155: a `table-cell` 100px wide
        // with `aspect-ratio: 2` is 100x0). A caption and the table do.
        if self.tree.nodes[node_id]
            .computed_style
            .table_part
            .is_internal()
        {
            style.aspect_ratio = None;
        }
        // A box between a `-webkit-line-clamp` and its last line ends with
        // that line (#2581).
        if let Some((border_box, content_box)) = self.tree.nodes[node_id].rare_layout().clamp_height
        {
            style.size.height = taffy::Dimension::length(
                if self.tree.nodes[node_id]
                    .computed_style
                    .box_sizing_border_box
                {
                    border_box
                } else {
                    content_box
                },
            );
        }
        self.apply_table_style(node_id, &mut style);
        self.unresolve_heights_in_auto_cell(node_id, &mut style);
        self.apply_marker_line_floor(node_id, &mut style);
        // An outside list marker is `position: static` for paint, clipping and
        // stacking (it paints in its item's flow, as a `::marker` does), and
        // out of flow for layout: Taffy lays it out as an absolute child of its
        // item, and `crate::list_marker` places it (#1356).
        if self.tree.nodes[node_id].outside_marker.is_some() {
            style.position = taffy::Position::Absolute;
            style.inset = taffy::Rect {
                left: taffy::LengthPercentageAuto::auto(),
                right: taffy::LengthPercentageAuto::auto(),
                top: taffy::LengthPercentageAuto::auto(),
                bottom: taffy::LengthPercentageAuto::auto(),
            };
        }
        style
    }

    /// An `<li>` whose outside marker found no line box is at least the
    /// marker's line high (`RareLayout::marker_line_floor`, #1356): a minimum
    /// content height, raised by the box's padding and border when it sizes
    /// its border box. An `auto` height only — Chrome keeps a declared one
    /// (`<li style="height: 5px">` is 5px with its marker overflowing) — and
    /// over a `min-height` that is a length or `auto`; a percentage one is
    /// left as it is.
    fn apply_marker_line_floor(&self, node_id: RawNodeId, style: &mut taffy::Style) {
        use crate::computed_style::DimensionValue;
        let node = &self.tree.nodes[node_id];
        let Some(floor) = node.rare_layout().marker_line_floor else {
            return;
        };
        // Only while the item still has its outside marker (generated as its
        // first child): an item restyled off `list-item` or to `inside` keeps
        // the field until a marker pass sees it again, and must not keep the
        // height.
        let has_marker = node
            .children
            .first()
            .and_then(|&c| self.tree.nodes.get_live(c))
            .is_some_and(|c| c.outside_marker.is_some());
        if !has_marker {
            return;
        }
        let cs = &node.computed_style;
        if !matches!(cs.height, DimensionValue::Auto) {
            return;
        }
        let declared = match cs.min_height {
            DimensionValue::Auto => 0.0,
            DimensionValue::Length(l) => l,
            _ => return,
        };
        let mut floor = floor;
        if cs.box_sizing_border_box {
            let px = |v: crate::computed_style::LengthPercentageValue| v.resolve(0.0);
            floor += px(cs.padding_top)
                + px(cs.padding_bottom)
                + px(cs.border_top_width)
                + px(cs.border_bottom_width);
        }
        style.min_size.height = taffy::LengthPercentageAuto::length(floor.max(declared));
    }

    /// A cell whose `height` became or stopped being a fixed length, or a box
    /// that became or stopped being a cell, changes how its children's
    /// percentage heights resolve
    /// ([`Self::unresolve_heights_in_auto_cell`]), and their Taffy styles were
    /// written from the cell it was: write them again. (A child cascaded on
    /// this same pass writes its own after this.)
    pub(super) fn note_cell_height(
        &mut self,
        node_id: RawNodeId,
        old_part: crate::computed_style::TablePart,
        old_height: crate::computed_style::DimensionValue,
    ) {
        use crate::computed_style::{DimensionValue, TablePart};
        let cs = &self.tree.nodes[node_id].computed_style;
        let was_cell = old_part == TablePart::Cell;
        let is_cell = cs.table_part == TablePart::Cell;
        let fixed = |h: DimensionValue| matches!(h, DimensionValue::Length(_));
        if !(was_cell || is_cell) || (was_cell == is_cell && fixed(cs.height) == fixed(old_height))
        {
            return;
        }
        let children = self.tree.nodes[node_id].children.clone();
        for c in children {
            self.rewrite_taffy_style(c);
        }
    }

    /// A percentage `height`, `min-height` or `max-height` on a child of a
    /// table cell with no fixed `height` behaves as `auto` (a cell's own
    /// percentage height is not one rinch sizes it by; CSS 2.1
    /// §10.5: its containing block's height depends on its content), as in
    /// Chrome. Resolved against the cell's laid-out height instead, an
    /// email's `min-height: 100%` blocks were each as tall as their whole
    /// cell, and the cell did not grow to hold them: everything after the
    /// first was laid out below the table and never drawn (a phone layout
    /// whose cell content carries `min-height: 100%`).
    fn unresolve_heights_in_auto_cell(&self, node_id: RawNodeId, style: &mut taffy::Style) {
        use crate::computed_style::{DimensionValue, TablePart};
        let Some(parent) = self.tree.nodes[node_id]
            .parent
            .and_then(|p| self.tree.nodes.get(p))
        else {
            return;
        };
        if parent.computed_style.table_part != TablePart::Cell
            || matches!(parent.computed_style.height, DimensionValue::Length(_))
        {
            return;
        }
        let percent = |raw: taffy::CompactLength| raw.tag() == taffy::CompactLength::PERCENT_TAG;
        if percent(style.size.height.into_raw()) {
            style.size.height = taffy::Dimension::auto();
        }
        if percent(style.min_size.height.into_raw()) {
            style.min_size.height = taffy::LengthPercentageAuto::auto();
        }
        if percent(style.max_size.height.into_raw()) {
            style.max_size.height = taffy::LengthPercentageAuto::auto();
        }
    }

    /// Set [`PaintFeatures::inline_text_shadows`](crate::PaintFeatures::inline_text_shadows) if `node_id` — just cascaded — is
    /// an element whose text an IFC root draws (a non-atomic inline, or a
    /// `display: contents` wrapper) and it casts a `text-shadow` other than
    /// its parent's (#1048). A block, and every atomic inline, is an IFC root
    /// itself, or lends its list to the anonymous box that is one; its runs
    /// cast that root's list.
    pub(crate) fn note_inline_text_shadow(&mut self, node_id: RawNodeId) {
        let tree = &mut self.tree;
        let Some(node) = tree.nodes.get(node_id) else {
            return;
        };
        let style = &node.computed_style;
        if !matches!(
            style.display,
            crate::computed_style::DisplayValue::Inline
                | crate::computed_style::DisplayValue::Contents
        ) {
            return;
        }
        let parent = node
            .parent
            .and_then(|p| tree.nodes.get_live(p))
            .map_or(&[][..], |p| p.computed_style.text_shadow.as_slice());
        if style.text_shadow.as_slice() != parent {
            tree.paint_features.inline_text_shadows = true;
        }
        // …or a text stroke reaching further than its parent's (#2719): its
        // root's ink is then walked for its members' too.
        let parent_stroke = node
            .parent
            .and_then(|p| tree.nodes.get_live(p))
            .map_or(0.0, |p| {
                crate::paint::text_stroke_reach(&p.computed_style.text_paint)
            });
        if crate::paint::text_stroke_reach(&style.text_paint) > parent_stroke {
            tree.paint_features.inline_text_shadows = true;
        }
    }
}

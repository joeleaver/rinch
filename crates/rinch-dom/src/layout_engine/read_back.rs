//! Reading Taffy's layout back into each node's `layout`: HTML `align`,
//! split-inline relative offsets, anonymous block boxes and zeroed subtrees.

use crate::RinchDocument;
use crate::node::LayoutResult;
use crate::node::RawNodeId;

impl RinchDocument {
    /// How far HTML's `align` on `node_id`'s parent moves it from where
    /// Taffy put it ([`ComputedStyle::html_align`]): a block box in flow, with
    /// a width of its own (a `width`, a `max-width`, or a table's), and no
    /// `auto` margin. As Chrome places it (`-webkit-center`, `-webkit-right`),
    /// its margin box: centred, `left = ml + max(0, free / 2)`; at the end,
    /// `left = max(ml, avail - width - mr)`; `free` is what the parent's
    /// content box leaves beside the margin box. Taffy laid it out with its
    /// own margins, so its relative offset, transform and size stand.
    ///
    /// [`ComputedStyle::html_align`]: crate::computed_style::ComputedStyle::html_align
    fn html_align_dx(&self, node_id: RawNodeId) -> f32 {
        use crate::computed_style::{
            DimensionValue, DisplayValue, LengthPercentageAutoValue as M, PositionValue, TablePart,
            TextAlignValue,
        };
        let node = &self.tree.nodes[node_id];
        let Some(parent) = node.parent.and_then(|p| self.tree.nodes.get(p)) else {
            return 0.0;
        };
        let Some(align) = parent.computed_style.html_align else {
            return 0.0;
        };
        if align == TextAlignValue::Start {
            return 0.0;
        }
        let cs = &node.computed_style;
        let in_flow_block = matches!(
            parent.computed_style.display,
            DisplayValue::Block | DisplayValue::ListItem
        ) && matches!(
            cs.display,
            DisplayValue::Block | DisplayValue::ListItem | DisplayValue::Flex | DisplayValue::Grid
        ) && !matches!(
            cs.position,
            PositionValue::Absolute | PositionValue::Fixed
        ) && cs.float == taffy::Float::None
            && !cs.table_part.is_internal()
            && node.run_box.is_none();
        let own_width = cs.table_part == TablePart::Table
            || !matches!(cs.width, DimensionValue::Auto)
            || !matches!(cs.max_width, DimensionValue::Auto);
        if !in_flow_block
            || !own_width
            || matches!(cs.margin_left, M::Auto)
            || matches!(cs.margin_right, M::Auto)
        {
            return 0.0;
        }
        let (Some(own), Some(outer)) = (
            self.tree.taffy.node_layout(node),
            self.tree.taffy.node_layout(parent),
        ) else {
            return 0.0;
        };
        let avail = outer.size.width
            - outer.padding.left
            - outer.padding.right
            - outer.border.left
            - outer.border.right;
        let (ml, mr, w) = (own.margin.left, own.margin.right, own.size.width);
        let left = match align {
            TextAlignValue::Center => ml + ((avail - w - ml - mr) / 2.0).max(0.0),
            TextAlignValue::End => ml.max(avail - w - mr),
            _ => ml,
        };
        left - ml
    }

    /// The offset the relatively positioned split inlines (#513) around
    /// in-flow box `node_id` move it by (#2408), summed, or `None` when its
    /// parent is no split inline (nearly every box: one parent check). Each
    /// is resolved against the block container the split flattens into,
    /// whose height is definite as the anonymous boxes of its runs were
    /// given it (`ifc::note_containing_block_height`) — the offset their
    /// text is drawn at (`resolve_relative_spans`).
    fn split_inline_relative_offset(&self, node_id: RawNodeId) -> Option<(f32, f32)> {
        use crate::computed_style::{DisplayValue, PositionValue};
        let nodes = &self.tree.nodes;
        let node = nodes.get_live(node_id)?;
        if matches!(
            node.computed_style.position,
            PositionValue::Absolute | PositionValue::Fixed
        ) {
            return None;
        }
        let parent = nodes.get_live(node.parent?)?;
        if !parent.is_split_inline() {
            return None;
        }
        let mut relative = Vec::new();
        let mut cur = Some(parent);
        let container = loop {
            let n = cur?;
            if n.is_split_inline() {
                if n.computed_style.position == PositionValue::Relative {
                    relative.push(n);
                }
            } else if n.computed_style.display != DisplayValue::Contents {
                break n;
            }
            cur = n.parent.and_then(|p| nodes.get_live(p));
        };
        if relative.is_empty() {
            return None;
        }
        let cs = &container.computed_style;
        let width = container.layout.width
            - cs.padding_left.to_px()
            - cs.padding_right.to_px()
            - cs.border_left_width.to_px()
            - cs.border_right_width.to_px();
        let definite = container.run_boxes.iter().any(|&b| {
            nodes
                .get_live(b)
                .is_some_and(|b| b.containing_block_height_definite.get())
        });
        let height = definite.then(|| {
            container.layout.height
                - cs.padding_top.to_px()
                - cs.padding_bottom.to_px()
                - cs.border_top_width.to_px()
                - cs.border_bottom_width.to_px()
        });
        let ltr = crate::ifc::element_is_ltr(container);
        Some(relative.iter().fold((0.0, 0.0), |(x, y), n| {
            let (dx, dy) = crate::ifc::relative_inset_offset(&n.computed_style, width, height, ltr);
            (x + dx, y + dy)
        }))
    }

    /// [`Self::read_layout_results`] for each of `node_id`'s children, in
    /// order. Reads the list by index rather than cloning it, since this runs
    /// for every node of every layout (#3316: the clone was an allocation per
    /// parent per layout); reading a layout back never changes the tree's
    /// structure, so the list is the same at every step.
    fn read_children_layout_results(&mut self, node_id: RawNodeId) {
        let mut index = 0;
        while let Some(&child_id) = self.tree.nodes[node_id].children.get(index) {
            self.read_layout_results(child_id);
            index += 1;
        }
    }

    /// Read one anonymous block box's Taffy layout back into its `layout`.
    ///
    /// The box is outside the element tree (#566), so
    /// [`Self::read_layout_results`]'s recursion never reaches it — but it has
    /// a `taffy_id` and a real box, and paint draws its line at that rect.
    /// Its run's members are reached by the ordinary walk, through their real
    /// parent, so this deliberately does **not** recurse.
    pub(super) fn read_layout_results_for_box(&mut self, anon_id: RawNodeId) {
        let Some(taffy_layout) = self
            .tree
            .nodes
            .get_live(anon_id)
            .and_then(|n| self.tree.taffy.node_layout(n))
        else {
            return;
        };
        let new_layout = LayoutResult {
            x: taffy_layout.location.x,
            y: taffy_layout.location.y,
            width: taffy_layout.size.width,
            height: taffy_layout.size.height,
        };
        let node = &mut self.tree.nodes[anon_id];
        if node.layout != new_layout {
            let resized =
                node.layout.width != new_layout.width || node.layout.height != new_layout.height;
            node.layout = new_layout;
            self.tree.damage.paint_dirty_nodes.push(anon_id);
            self.tree.note_marker_move(anon_id, resized);
            // Read back after the element walk placed the absolute boxes
            // (`out_of_flow::replace_all`).
            self.tree.out_of_flow.abs_late_moves = true;
            // The out-of-flow boxes whose static position is in this box's
            // lines (#632) were read with it where it was. One of them is in
            // no list `replace_all` walks: an absolute box whose layout
            // parent is its containing block.
            let held: Vec<RawNodeId> = match &self.tree.nodes[anon_id].text_layout {
                Some(inline) => inline.out_of_flow.iter().map(|m| m.id).collect(),
                None => Vec::new(),
            };
            for id in held {
                crate::out_of_flow::place_static_after_lines(&mut self.tree, id);
            }
        }
    }

    /// Clear the laid-out box of `node_id` and every node beneath it.
    ///
    /// For a subtree that generates no boxes at all — a `display: none` element
    /// and its descendants (#543). Keeps [`Self::read_layout_results`]'s
    /// bookkeeping: a node whose box actually changed is pushed to
    /// `paint_dirty_nodes` (its `prev_layout` still names the painted box), so
    /// the frame that hides something repaints where it used to be.
    ///
    /// Iterative: a hidden subtree is arbitrary author markup and may be deep.
    fn zero_subtree_layout(&mut self, node_id: RawNodeId) {
        let zero = LayoutResult::default();
        let mut stack = vec![node_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.nodes.get_live_mut(id) else {
                continue;
            };
            if node.layout != zero {
                node.layout = zero;
                self.tree.damage.paint_dirty_nodes.push(id);
            }
            // A hidden cell's children carry no `vertical-align` offset now.
            if let Some(cell) = node.table_cell.as_mut() {
                cell.kids_shift = 0.0;
            }
            if let Some(cell) = node.anon_cell.as_mut() {
                cell.kids_shift = 0.0;
            }
            let children = &self.tree.nodes[id].children;
            stack.extend_from_slice(children);
        }
    }

    /// Recursively read Taffy layout results into node LayoutResult fields.
    pub(crate) fn read_layout_results(&mut self, node_id: RawNodeId) {
        let node = &self.tree.nodes[node_id];
        // Read here, where the node is in hand: most nodes are not table
        // cells, and this runs for every node.
        let is_table_cell = node.table_cell.is_some()
            || node.anon_cell.is_some()
            || node.computed_style.anonymous_inline_table.is_some();

        // A `display: contents` element generates no box. Force its layout to the
        // origin so every parent-chain accumulation (paint tree-walk, hit-testing,
        // compute_absolute_position) treats it as fully transparent — its
        // children's positions are already relative to the nearest real ancestor.
        // `sync_display_contents` detaches the wrapper's Taffy node and marks it
        // display:none; that detached node can retain a stale non-zero `location`
        // (or make `taffy.layout()` return `Err`, skipping the read below), either
        // of which would otherwise be double-counted onto every descendant.
        if self.tree.nodes[node_id].computed_style.display
            == crate::computed_style::DisplayValue::Contents
        {
            let node = &mut self.tree.nodes[node_id];
            let zero = LayoutResult::default();
            if node.layout != zero {
                node.layout = zero;
                self.tree.damage.paint_dirty_nodes.push(node_id);
            }
            self.read_children_layout_results(node_id);
            return;
        }

        // A **split inline** generates no box of its own either (#513). CSS 2.1
        // §9.2.1.1 breaks it into one fragment per side of the block-level
        // content; rinch models the fragments' *geometry*, through the anonymous
        // block boxes that lay each run out, and does not model fragment
        // identity — so there is no single rect this element could honestly
        // carry, and it carries none.
        //
        // This has to be said here, and the reason is the reason `Contents`
        // above needs the same line: the element's Taffy node is detached, and
        // Taffy keeps serving a detached node the layout it last computed. On a
        // `block → inline` restyle that stale box is real, and every upward
        // coordinate sum goes through this node (`box_tree_parent` deliberately
        // still steps through it, so a click or a `data-nofocus` region on the
        // element is still found), so the stale rect would be added to every
        // descendant's painted position. Zeroed, the sum is exact.
        //
        // `E ghost box` in `taffy_tree_violations` enforces it rather than
        // trusting it — which is the point: "the element happens to be 0x0" is
        // the fixed point mutants in this region hide on, and an assertion is
        // not a fixed point.
        //
        // Recurses rather than returning, like `Contents` and unlike
        // `display: none`: the boxes *inside* a split inline are real and are
        // laid out by the container, so every descendant still needs its own
        // read.
        if self.tree.nodes[node_id].is_split_inline() {
            let node = &mut self.tree.nodes[node_id];
            let zero = LayoutResult::default();
            if node.layout != zero {
                node.layout = zero;
                self.tree.damage.paint_dirty_nodes.push(node_id);
            }
            self.read_children_layout_results(node_id);
            return;
        }

        // A **flowed inline element** — a `<span>` whose content an IFC lays out
        // — owns no box either (#591, [`crate::node::Node::is_flowed_inline_element`]).
        // Same hazard as the two branches above, same cure: the marking pass
        // detached its Taffy node, Taffy keeps serving a detached node the
        // layout it last computed, and nothing ever writes this element's
        // `layout` on purpose. So `<span style="display: block">` restyled to
        // `inline` read back its block pass's `400x20` every pass (measured),
        // and under a padded container that stale `(17,13)` origin is added to
        // every descendant's painted position — measured on the base with an
        // `inline-block` child: it lands at `(92,23)` where the declared twin's
        // lands at `(75,10)`, a clean `(17,13)` double-count
        // (`ifc_reattach_tests::a_wrapper_restyled_to_inline_drops_the_box_its_block_pass_left`).
        // The same sum is what #591's absolutely positioned child reaches the
        // stacking root through once PR 2 hoists it: with the hoist spiked and
        // this zeroing absent it landed at `(34,46)` against Chrome's `(17,33)`.
        // `E ghost box` enforces the zero.
        //
        // Recurses: an atomic inline inside the span carries a real IFC-assigned
        // box and a direct text child of the root is stretched, and both of those
        // reads happen below for the descendants.
        if self.tree.nodes[node_id].is_flowed_inline_element() {
            let node = &mut self.tree.nodes[node_id];
            let zero = LayoutResult::default();
            if node.layout != zero {
                node.layout = zero;
                self.tree.damage.paint_dirty_nodes.push(node_id);
            }
            self.read_children_layout_results(node_id);
            return;
        }

        // A `display: none` element generates no box, and neither does anything
        // inside it (CSS 2.1 §9.2.4) — so the whole subtree's `layout` is zero,
        // and this is the place that has to say so (#543).
        //
        // Taffy normally says it for us: a hidden node that is still a Taffy
        // child is laid out `0x0` and the read below picks that up. But a hidden
        // child of an IFC root is **detached** from Taffy on purpose
        // (`mark_inline_descendants`' `NoBox` arm, for #466's leaf invariant),
        // and `taffy.layout()` keeps serving a detached node the layout it last
        // computed. This walk is over the **DOM**, so it reaches the node anyway
        // and wrote that stale box straight back onto it, every pass, for as long
        // as the element stayed hidden. A closed `DropdownMenu` therefore stayed
        // on screen indefinitely — and, since `hit_test_node` reads `layout` and
        // tests `visibility` rather than `display`, stayed clickable: a click in
        // the ghost ran a menu item's handler.
        //
        // The subtree, not the node. `check_children` is
        // `!clips_overflow() || point_in_bounds`, so a non-clipping box with a
        // zero rect is still descended into and a descendant that kept its own
        // box still answers. Recursing with the zero applied at every level is
        // what makes the whole thing gone rather than just its root.
        //
        // It returns rather than recursing, unlike the `Contents` branch above,
        // and that is safe for the one reason the other branch could not use:
        // every node below a hidden one gets the *same* answer, zero, so there
        // is nothing further down for the normal path to compute. A
        // `display: contents` node inside the hidden subtree is zeroed by the
        // helper exactly as that branch would zero it. The helper carries this
        // function's bookkeeping (`paint_dirty_nodes`) so the
        // frame that hides something still repaints where it used to be.
        if self.tree.nodes[node_id].computed_style.display
            == crate::computed_style::DisplayValue::None
        {
            self.zero_subtree_layout(node_id);
            return;
        }

        // A text node with no Taffy leaf is IFC content (`text_leaf.rs`): Taffy
        // never laid it out, and it reads as the zero layout a detached,
        // never-computed leaf answered, adjusted below like any other box (a
        // root's direct text spans the root's lines).
        let node = &self.tree.nodes[node_id];
        let taffy_layout = match self.tree.taffy.node_layout(node) {
            Some(layout) => Some(layout),
            None if node.is_text() => Some(taffy::Layout::new()),
            None => None,
        };
        if let Some(taffy_layout) = taffy_layout {
            let mut new_layout = LayoutResult {
                x: taffy_layout.location.x,
                y: taffy_layout.location.y,
                width: taffy_layout.size.width,
                height: taffy_layout.size.height,
            };

            // position: fixed elements use the viewport as their containing block.
            // Taffy treats them as absolute (relative to parent), so we override
            // their position to be viewport-relative (`out_of_flow::place_fixed`).
            // Skip when:
            //   - display is none (element itself is hidden)
            //   - Taffy computed 0x0 size (ancestor has display:none — the node's
            //     own display may be Block but it's inside a hidden subtree)
            //
            // An axis with both insets `auto` keeps the box's **static
            // position** — where it would have been in the flow (issue #633;
            // it used to go to the viewport's origin). `layout` holds a
            // viewport position for a fixed box, so that is the sum of the
            // boxes above it with nothing scrolled
            // (`out_of_flow::place_fixed_static`); such a box is recorded
            // like a placed absolute one, since the late position writes
            // move it the same way.
            {
                let is_fixed = {
                    let node = &self.tree.nodes[node_id];
                    // `box_position`: one whose containing block is a
                    // transformed ancestor is placed as an absolute box below
                    // (#1372).
                    node.box_position() == crate::computed_style::PositionValue::Fixed
                        && !matches!(
                            node.computed_style.display,
                            crate::computed_style::DisplayValue::None
                        )
                        && (new_layout.width > 0.0 || new_layout.height > 0.0)
                };
                let (static_x, static_y) = if is_fixed {
                    crate::out_of_flow::place_fixed_static(
                        &mut self.tree,
                        node_id,
                        (new_layout.x, new_layout.y),
                    )
                } else {
                    (None, None)
                };
                if static_x.is_some() || static_y.is_some() {
                    self.tree
                        .out_of_flow
                        .placed_absolutes
                        .push((node_id, crate::out_of_flow::OutOfFlowKind::Fixed));
                    self.tree.perf.bump(crate::perf::Counter::AbsBoxesVisited);
                    // Shrunk to fit (or stretched) in the room its static
                    // position leaves in the viewport, looked at again once
                    // the lines say where that is (#893, as #1404 does for
                    // absolute; rinch #3824).
                    if crate::out_of_flow::sized_from_static_position(
                        &self.tree.nodes[node_id].computed_style,
                    ) {
                        self.tree
                            .out_of_flow
                            .abs_static_fits
                            .push((node_id, Some(crate::out_of_flow::OutOfFlowKind::Fixed)));
                    }
                }
                if is_fixed {
                    // Against the viewport as an ICB box is placed: margins
                    // added, `auto` margins sharing what two insets leave
                    // (#1980, #2002). The size is Taffy's: the pre-layout
                    // bake (`out_of_flow::size::apply_out_of_flow_size_overrides`)
                    // gave an `auto` or `stretch` size the room between two
                    // insets less the margins, and shrank one with fewer to
                    // fit in the viewport (#893); Taffy applied `min-`/`max-`
                    // sizes to it. (The read-back used to stretch it to the
                    // whole room afterwards, `max-width` and margins lost.)
                    let (x, y) = crate::out_of_flow::place_fixed(
                        &self.tree,
                        &self.tree.nodes[node_id],
                        (new_layout.width, new_layout.height),
                        (static_x, static_y),
                    );
                    new_layout.x = x;
                    new_layout.y = y;
                }
            }

            // An absolutely positioned box resolves against its containing
            // block, which is not always the direct parent Taffy resolves it
            // against: the initial containing block when it has no positioned
            // ancestor (issue #204), or a positioned ancestor further up
            // (issue #386). Its *size* was already baked from that box before
            // the compute (`out_of_flow`); this places it.
            //
            // The correction is written as a **parent-relative** value, not as
            // a viewport-absolute coordinate the way `fixed` above is: with
            //     abs(node) = layout.x + abs(parent) - parent.scroll_offset.x
            // `LayoutResult` stays parent-relative, so every coordinate walk
            // in the codebase — paint, stacking, hit testing, ClickContext,
            // the MCP `absolute` contract — keeps working untouched.
            // `out_of_flow::place_absolute` has the sum.
            //
            // A box in a `display: none` subtree is left alone
            // (`out_of_flow::is_laid_out`): Taffy gives it 0x0, and correcting
            // it would drag a hidden node onto its containing block.
            //
            // This is also where the passes that run later learn which boxes
            // are theirs: the box is recorded as placed (for the re-placement
            // after the late position writes, and for a scroll), the boxes
            // between it and its containing block are flagged, and its kind
            // is checked against what the style sites recorded.
            // A fixed box whose containing block is a transformed ancestor
            // is one of these (`box_position`, #1372).
            if self.tree.nodes[node_id].box_position()
                == crate::computed_style::PositionValue::Absolute
            {
                // (`out_of_flow_kind` answers `None` for a `display: contents`
                // element, which generates no box to place.)
                let kind = crate::out_of_flow::out_of_flow_kind(&self.tree, node_id);
                crate::out_of_flow::note_kind_at_read(&mut self.tree, node_id, kind);
                // Listed for the scroll range it belongs to (#770): which
                // container that is, and where the box is in it, is worked out
                // from the final layout when a range is first asked for
                // (`paint::scrollbar::OverflowAbsolutes`), which also passes
                // over a box with no area, as a box in a `display: none`
                // subtree is — so nothing is asked here.
                self.tree
                    .out_of_flow
                    .overflow_absolutes
                    .listed
                    .push((node_id, kind));
                if crate::out_of_flow::has_inline_containing_block(&self.tree, kind) {
                    self.tree.out_of_flow.abs_inline_cb_seen = true;
                }
                if let Some(kind) = kind
                    && crate::out_of_flow::is_laid_out(
                        &self.tree,
                        node_id,
                        (new_layout.width, new_layout.height),
                    )
                {
                    self.tree.out_of_flow.placed_absolutes.push((node_id, kind));
                    self.tree.perf.bump(crate::perf::Counter::AbsBoxesVisited);
                    // One shrunk to fit (or stretched) from its static
                    // position is looked at again once the lines say where
                    // that is (#1404, rinch #3824).
                    if crate::out_of_flow::sized_from_static_position(
                        &self.tree.nodes[node_id].computed_style,
                    ) {
                        self.tree
                            .out_of_flow
                            .abs_static_fits
                            .push((node_id, Some(kind)));
                    }
                    // Its static position: Taffy's, or its place in a line
                    // (#632).
                    let location = crate::out_of_flow::static_location(
                        &self.tree,
                        node_id,
                        Some(kind),
                        (new_layout.x, new_layout.y),
                    );
                    if let Some((x, y)) = crate::out_of_flow::place_absolute(
                        &mut self.tree,
                        node_id,
                        kind,
                        location,
                        (new_layout.width, new_layout.height),
                        true,
                    ) {
                        new_layout.x = x;
                        new_layout.y = y;
                    }
                } else if kind.is_none()
                    && crate::out_of_flow::fits_in_layout_parent_later(&self.tree, node_id)
                    && crate::out_of_flow::is_laid_out(
                        &self.tree,
                        node_id,
                        (new_layout.width, new_layout.height),
                    )
                {
                    // Shrunk to fit in its parent from its static position,
                    // or in a grid: sized from the parent's last layout,
                    // which is checked once the lines are built (#1404).
                    self.tree.out_of_flow.abs_static_fits.push((node_id, None));
                }
                if kind.is_none()
                    && self.tree.nodes[node_id]
                        .rare_layout()
                        .static_ifc_root
                        .is_some()
                {
                    // Taffy's own answer — the layout parent is the
                    // containing block — except on an axis with no inset,
                    // when the box sits among inline content: its static
                    // position is its place in the lines (#632), which Taffy
                    // does not see.
                    let (x, y) = crate::out_of_flow::static_location(
                        &self.tree,
                        node_id,
                        None,
                        (new_layout.x, new_layout.y),
                    );
                    let (horizontal, vertical) =
                        crate::out_of_flow::static_axes(&self.tree.nodes[node_id].computed_style);
                    if horizontal {
                        new_layout.x = x;
                    }
                    if vertical {
                        new_layout.y = y;
                    }
                }
            }

            // HTML's `align` on the parent places a block box with a width of
            // its own (`html_align_dx`). From Taffy's own answer, so it is the
            // same on every read.
            // Gated on the document having met the attribute at all: the
            // parent lookup per box per layout is otherwise measurable.
            if self.tree.out_of_flow.html_align_seen {
                new_layout.x += self.html_align_dx(node_id);
            }

            // A box inside a relative **split** inline (#513) is moved by the
            // inline's offset, as the inline's text on either side of it is
            // (#2408, CSS 2.1 §9.4.3): Taffy lays it out as a child of the
            // container, which knows nothing of the inline, so the offset is
            // added on every read.
            if let Some((dx, dy)) = self.split_inline_relative_offset(node_id) {
                new_layout.x += dx;
                new_layout.y += dy;
            }

            // An atomic inline child of an IFC has its *position* assigned by the IFC
            // (`write_inline_positions`), not Taffy: it is detached from its parent's
            // Taffy tree and measured standalone (Taffy location 0,0). Keep the IFC's
            // x/y here — only the size comes from the standalone measure. Without
            // this, a non-structural re-layout (which doesn't rebuild the IFC) snaps
            // every inline-block back to the line origin, collapsing e.g. a row of
            // inline-block buttons into a pile.
            {
                let node = &self.tree.nodes[node_id];
                if node.display_mode.is_atomic_inline() && node.ifc_root.is_some() {
                    new_layout.x = node.layout.x;
                    new_layout.y = node.layout.y;
                }
                // An outside list marker keeps the place `crate::list_marker`
                // wrote (#1356): Taffy's is its static position, which it does
                // not use, and writing it would repaint the marker on every
                // layout.
                if node.outside_marker.is_some() {
                    new_layout.x = node.layout.x;
                    new_layout.y = node.layout.y;
                }
                // A text child of its IFC root has the box the root's lines
                // give it (`write_inline_positions`: the root's width, the
                // lines' height), not Taffy's: it is a measure leaf and Taffy
                // answers `0x0`. Read as the lines would write it, so a pass
                // that keeps the lines does not flip it to `0x0` and push
                // every paragraph's text paint-dirty on a restyle anywhere
                // else (#2734).
                if node.is_text()
                    && let Some(root_id) = node.ifc_root
                    && node.parent == Some(root_id)
                    && let Some(root) = self.tree.nodes.get_live(root_id)
                    && let Some(inline) = &root.text_layout
                {
                    new_layout = LayoutResult {
                        x: 0.0,
                        y: 0.0,
                        width: root.layout.width,
                        height: inline.layout.height(),
                    };
                }
            }

            // `prev_layout` is deliberately not written: it is the box this
            // node was last *painted* in, and only the paint that consumes
            // `paint_dirty_nodes` may move it (`NodeTree::consume_paint_dirty`).
            // A second resolve before that paint must not overwrite it, or the
            // old rect is lost and the move ghosts.
            let node = &mut self.tree.nodes[node_id];
            if node.layout != new_layout {
                let resized = node.layout.width != new_layout.width
                    || node.layout.height != new_layout.height;
                node.layout = new_layout;
                self.tree.damage.paint_dirty_nodes.push(node_id);
                self.tree.note_marker_move(node_id, resized);
            }
        }

        let align = is_table_cell && self.take_back_cell_shift(node_id);
        self.read_children_layout_results(node_id);
        // After the cells inside it: a row's baseline is read from them.
        if align {
            self.tree.blocks.cells_to_align.push(node_id);
        }
    }
}

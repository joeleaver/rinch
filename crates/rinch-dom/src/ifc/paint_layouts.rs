//! Building IFC paint layouts after Taffy layout: content and paint widths and shaping a root's
//! paint layout.

use super::*;

impl RinchDocument {
    /// Build inline layouts for all IFC roots after Taffy layout.
    ///
    /// Uses the computed width from Taffy as the available width for Parley line breaking.
    pub(crate) fn build_ifc_layouts(&mut self, paint_layout_cx: &mut parley::LayoutContext<Brush>) {
        // Every kept root with a relative span is refreshed below, so the
        // roots an inset change named (#2412) need no list of their own.
        self.tree.invalidation.relative_offset_roots.clear();
        let moved_origins = self.tree.taffy.take_moved_origins();
        // Discover all IFC roots. From `IfcState::ifc_root_registry` rather
        // than the slab (layout audit F12): every node the structural passes
        // made a root is registered, and the test below — the one this walk
        // always applied to every slab node — decides which still are, in the
        // same ascending order. An entry that fails it is dropped; a node only
        // becomes a root again through a structural pass, which re-registers it.
        let mut ifc_roots: Vec<RawNodeId> = Vec::new();
        let mut stale: Vec<RawNodeId> = Vec::new();
        for &id in &self.tree.ifc.ifc_root_registry {
            let Some(node) = self.tree.nodes.get(id) else {
                stale.push(id);
                continue;
            };
            if !node.is_element() {
                stale.push(id);
                continue;
            }
            // Only block containers can be IFC roots — and **this gate is
            // redundant *here*** (#593), which is why removing `Inline` from it
            // killed no test and moved no pixel while the same mutation at
            // `create_anonymous_block_boxes` fails 9 tests and at
            // `setup_inline_formatting_contexts` fails 7. **Six and four of those
            // pre-date this change**, so neither site owes its witnesses to the
            // fixtures added with this comment. Both re-measured on *this* tree,
            // because #593's own 3 and 9 were taken before #513 — and they had
            // already drifted to 8 and 6 two rebases ago, which is how fast a
            // count quoted across a tree change goes stale without telling
            // anyone. A node this gate skips
            // cannot pass the `is_ifc` test below, so the test already is the
            // gate.
            //
            // The argument is closed and rests on two greppable facts.
            // `mark_inline_descendants` holds the **only** two writes of
            // `Some(_)` to `ifc_root` in the workspace (every other write clears
            // it: `cleanup_anonymous_block_boxes`,
            // `setup_inline_formatting_contexts`' reset, and
            // `clear_ifc_root_recursive`), and it only ever writes a `root_id`
            // that `setup_inline_formatting_contexts`' own root scan admitted —
            // through the **same** `is_block_container()` call. So a child carrying
            // `ifc_root == Some(id)` is itself proof that `id` is a block
            // container. A *stale* mark cannot open a hole either, and the link
            // that carries that is `layout_dirty`, not only `ifc_dirty`. The reset
            // runs every `ifc_dirty` pass — but this function has a **second call
            // site where it has not run**: `layout_engine/mod.rs`'s text-only early
            // return (`!layout_dirty && !dirty_ifc_text_roots.is_empty()`), which
            // runs neither `setup_inline_formatting_contexts` nor
            // `recompute_contributes_in_flow_block`. What closes that path is that
            // the inline-level crossing in `apply_stylo_styles_to_taffy` sets
            // `layout_dirty` **as well as** `ifc_dirty`, so a display change can
            // never be observed by the text-only call: the pass that sees it is
            // always the full one, and the reset has fired.
            //
            // Measured as well as argued, because an argument is not a
            // measurement: instrumented to count every node that fails this gate
            // and *would* pass the test below — **mode-agnostic**, so a
            // `DisplayMode` variant added later is counted too (`InlineGrid`
            // arrived with #607 after the first sweep, which bucketed by mode and
            // would have missed it) — over 67 constructed shapes and all of
            // `-p rinch-dom -p rinch`. **Zero.**
            //
            // Kept rather than deleted: the three sites asking this question are
            // one authority since #614, and a redundant agreement costs a
            // `matches!` while a site that has stopped asking is how #518, #476
            // and #568 happened. (There were four until #296 removed the
            // one-line floor for childless blocks, `apply_empty_block_line_floor`,
            // the one site that subtracted the atomic inlines.)
            //
            // **"Redundant" means something different at each site.** The other
            // two are load-bearing with witnesses: the same mutation fails 9
            // tests at `create_anonymous_block_boxes`' phase-1 scan and 7 at
            // `setup_inline_formatting_contexts`' root scan (counts from when
            // this comment was written, before #296). So this site is the only
            // one whose arm nothing can reach in a way that matters.
            if !node.display_mode.is_block_container() {
                stale.push(id);
                continue;
            }
            // `ifc_children`, not `children`: an anonymous block box holds its
            // run in `run_members` and has no children at all (#566).
            let is_ifc = node.ifc_children().iter().any(|&child_id| {
                self.tree
                    .nodes
                    .get(child_id)
                    .map(|c| c.ifc_root == Some(id))
                    .unwrap_or(false)
            });
            if is_ifc {
                ifc_roots.push(id);
            } else {
                stale.push(id);
            }
        }
        for id in stale {
            self.tree.ifc.ifc_root_registry.remove(&id);
        }

        // Only the roots that need it are re-shaped (the expensive part): a
        // root is rebuilt when it is dirty, has no layout, or has a layout
        // built at a different width — the check after `max_width` below.
        //
        // There used to be a second, earlier skip: whenever *any* root was
        // dirty, every non-dirty root was skipped before its width was
        // looked at. So a width change with no restyle of its own — a flex
        // item narrowed because a sibling's text grew, the sibling being the
        // dirty one — kept its glyphs broken at the old width, overflowing its
        // box. A root with no layout was skipped the same way, and would have
        // had nothing to paint. The width comparison below is the whole rule.
        for root_id in ifc_roots {
            // Skip collapsed blocks (virtualized) — no Parley work needed.
            // Drop any existing text_layout to free memory.
            if self.tree.nodes[root_id].estimated_height.is_some() {
                self.tree.nodes[root_id].text_layout = None;
                continue;
            }
            // A hollow control (#1159): its children are its value, which
            // `paint_input_value` draws; nothing lays them out as content.
            // A canvas, video or iframe renders none of its children (#1173).
            if crate::replaced::ignores_inner_display(&self.tree.nodes[root_id]) {
                self.tree.nodes[root_id].text_layout = None;
                continue;
            }

            let max_width = self.ifc_paint_max_width(root_id);
            let node = &self.tree.nodes[root_id];

            // Skip Parley rebuild if text hasn't changed and the layout already
            // exists with the same max_width and alignment width (#1237: the
            // unrounded width it is broken at and the rounded one a line is
            // aligned within move apart, #3202), or with widths it would break
            // and place the same lines at (`WidthKeep`, #3243). The existing
            // text_layout is still valid.
            if !self.tree.ifc.dirty_ifc_text_roots.contains(&root_id) {
                if let Some(existing) = &node.text_layout {
                    // `==` first: a root laid out unconstrained stores
                    // `INFINITY`, and `INFINITY - INFINITY` is NaN, which no
                    // tolerance admits, so without it every such root was
                    // reshaped on every layout pass that changed no text
                    // (ifc_unconstrained_width_skip_tests). Since #2382 a
                    // root's paint layout always has a width, a zero one
                    // included, so it stores none; the guard stays for free.
                    let same = |old: f32, new: f32| old == new || (old - new).abs() < 0.01;
                    let align_width = self.ifc_content_width(root_id);
                    let built = (existing.max_width, existing.align_width);
                    // Or built at other widths that break and place these
                    // same lines (#3243): a fractional move of the
                    // unrounded width moves no line of most paragraphs.
                    let widths_hold = (same(built.0, max_width) && same(built.1, align_width))
                        || existing
                            .width_keep
                            .is_some_and(|k| k.holds(built, (max_width, align_width)));
                    if widths_hold
                        && existing.float_bands.as_ref()
                            == self.tree.blocks.ifc_float_bands.get(&root_id)
                    {
                        // Kept lines, whose relative offsets may still owe a
                        // resolve (#2457, #2412).
                        if !existing.relative_spans.is_empty()
                            || !existing.relative_spans_resting.is_empty()
                        {
                            self.refresh_relative_spans(root_id);
                        }
                        if !moved_origins.is_empty() && moved_origins.contains(&root_id) {
                            self.mark_boxes_of_a_moved_origin(root_id);
                        }
                        continue; // Skip — text_layout is still valid
                    }
                }
            }

            // A root outside the document is not shaped (#1069): nothing
            // paints it. `set_text_content` and `remove_child` take a subtree's
            // marks with it (#1073), but the whole-document structural pass
            // still walks the slab and marks detached subtrees again, so this
            // is where a disconnected root is turned away. Asked only of a
            // root about to be shaped, so a settled document pays nothing.
            // Its old layout is dropped and so is its registration: attaching
            // it again seeds a structural pass, which registers it, and it has
            // no layout to keep, so it is shaped then
            // (`a_reattached_orphan_ifc_root_lays_out_as_a_fresh_one`).
            if self.depth_if_connected(root_id).is_none() {
                self.tree.nodes[root_id].text_layout = None;
                self.tree.ifc.ifc_root_registry.remove(&root_id);
                continue;
            }

            self.shape_ifc_root_paint_layout(root_id, max_width, paint_layout_cx);
        }
        self.mark_changed_image_tints();
    }

    /// Mark paint-dirty each `<img>` painted with a selection tint that has
    /// another now, or none: its lines were built again or dropped, or it left
    /// them. An image that gains one is marked where its new lines are stored
    /// (`shape_ifc_root_paint_layout`).
    fn mark_changed_image_tints(&mut self) {
        let tree = &mut self.tree;
        if tree.damage.painted_image_tints.is_empty() {
            return;
        }
        let mut changed: Vec<RawNodeId> = tree
            .damage
            .painted_image_tints
            .iter()
            .filter(|&(&id, &painted)| {
                tree.get_live(id)
                    .and_then(|n| crate::paint::selected_image_tint(n, |i| tree.get_live(i)))
                    != Some(painted)
            })
            .map(|(&id, _)| id)
            .collect();
        changed.sort_unstable();
        tree.damage.paint_dirty_nodes.extend(changed);
    }

    /// An IFC root's content-box width, never below 0.
    ///
    /// A zero-width box is a width, not "unconstrained" (#2382): `width: 0`,
    /// `max-width: 0`, a zero-width float or a flex item shrunk to nothing
    /// takes every break opportunity its text has, as in Chrome 156, the
    /// same lines as `width: 1px`. This used to answer `None` for a content
    /// width that was not positive, and the paint layout was then broken with
    /// no limit — one line of max-content text in a box its measure had
    /// sized for five lines.
    fn ifc_content_width(&self, root_id: RawNodeId) -> f32 {
        let node = &self.tree.nodes[root_id];
        let cs = &node.computed_style;
        let padding_h = cs.padding_left.to_px() + cs.padding_right.to_px();
        let border_h = cs.border_left_width.to_px() + cs.border_right_width.to_px();
        let content_width = node.layout.width - padding_h - border_h;
        content_width.max(0.0)
    }

    /// The width an IFC root's paint layout is broken at: the content-box
    /// width its measure broke its lines at, which is the box's **unrounded**
    /// content width. Always a width, 0 included (#2382); whether the text may
    /// wrap at all is `build_inline_layout`'s question, from `white-space`.
    ///
    /// Layout rounds each box to whole pixels after its measure ran, so the
    /// rounded width (`ifc_content_width`) can be up to a pixel narrower or
    /// wider than the width the lines were measured at. Broken at the rounded
    /// width, a shrink-to-fit box (an `inline-block`, a float, `max-content`)
    /// floored from its text's width re-wrapped that text inside a box sized
    /// for one line. That was answered with a pixel of slack for every
    /// `width: auto` box (#626, #691), which a block that stretches to its
    /// container does not need: its lines were broken at the container's
    /// width, and the slack let paint fit a word the measure had wrapped, so
    /// a line ran up to a pixel past the box and its scroll container showed
    /// a horizontal scrollbar (#3202). The unrounded width is both answers at
    /// once: a shrink-to-fit box's is its text's own width, a stretched
    /// box's is its container's, and a declared width's is that width. "Its
    /// text's own width" is to within the rounding of the sums on the way,
    /// which [`fit_noise`] allows for where a line is judged to fit (#3922).
    ///
    /// A box Taffy does not lay out (none here today) falls back to the
    /// rounded width.
    fn ifc_paint_max_width(&self, root_id: RawNodeId) -> f32 {
        let node = &self.tree.nodes[root_id];
        match self.tree.taffy.node_unrounded_layout(node) {
            Some(u) => {
                (u.size.width - u.padding.left - u.padding.right - u.border.left - u.border.right)
                    .max(0.0)
            }
            None => self.ifc_content_width(root_id),
        }
    }

    /// Shape `root_id`'s paint layout at `max_width` and store it — the
    /// rebuild half of [`Self::build_ifc_layouts`], which decides *whether*.
    fn shape_ifc_root_paint_layout(
        &mut self,
        root_id: RawNodeId,
        max_width: f32,
        paint_layout_cx: &mut parley::LayoutContext<Brush>,
    ) {
        self.tree.perf.bump(crate::perf::Counter::ShapeIfcBuild);
        // A paragraph that does not wrap is aligned within the rounded
        // content box, not the unrounded width `max_width` is (#1237, #3202).
        let align_width = Some(AlignWidth {
            width: self.ifc_content_width(root_id),
            up_to: max_width,
        });
        let (mut inline_layout, font_family_resolves) = Self::build_inline_layout(
            &self.tree.nodes,
            root_id,
            Some(max_width),
            align_width,
            1.0,
            &mut self.font_cx,
            paint_layout_cx,
            None,
            self.tree.blocks.ifc_float_bands.get(&root_id),
            // The floats were placed by the measure; their room is in the
            // bands it recorded.
            None,
        );
        self.tree.perf.add(
            crate::perf::Counter::InlineFontFamilyResolves,
            font_family_resolves,
        );
        inline_layout.hang.record(&self.tree.perf);

        // text-overflow: ellipsis — every line whose content overflows the
        // container is cut and ends in "…" (#1091), at paint time over these
        // very lines (#1100). CSS Overflow 3 §3.2 asks
        // the question per line box, after wrapping, and so does Chrome 153:
        // an unbreakable word under `white-space: normal`, a `nowrap` span
        // inside a wrapping root and each long line of `pre` text all
        // overflow a line.
        {
            use crate::computed_style::{OverflowValue, TextOverflowValue};
            let cs = &self.tree.nodes[Self::ellipsis_style_owner(&self.tree.nodes, root_id)]
                .computed_style;
            let container_width = max_width;
            // A grid (or flex) container holding only text is laid out
            // here as an IFC root, but that text is an anonymous item of
            // the container, which does not clip — so no "…", as in
            // Chrome (#904's second review). It is the only ellipsis
            // site since #982 (`ellipsis_route_tests.rs`).
            let may_cut = matches!(cs.text_overflow, TextOverflowValue::Ellipsis)
                && !cs.display.is_flex_or_grid_container()
                // A `-webkit-box` that does not clamp lays its text out as
                // Chrome's anonymous flex item, which does not clip (#1703).
                && !(cs.webkit_box && cs.line_clamp.is_none())
                && matches!(cs.overflow_x, OverflowValue::Hidden | OverflowValue::Clip);
            // A cut is made at `max_width`, and a clamp's "…" placed within
            // it: such lines are built again whenever it moves (#3243).
            if may_cut || inline_layout.line_clamp.is_some() {
                inline_layout.width_keep = None;
            }
            let text_overflow = may_cut
                && container_width.is_finite()
                && container_width > 0.0
                // Cheap: the widest line, which parley already knows. A box
                // sized from that line may be a float step narrower.
                && inline_layout.layout.width() > container_width + cut_noise(container_width);
            // A `-webkit-line-clamp` ends its last kept line in "…" whatever
            // `text-overflow` and `overflow` say (#1703).
            let clamp_line = inline_layout
                .clamped_line()
                .and(inline_layout.line_clamp)
                .map(|n| n - 1);
            if text_overflow || clamp_line.is_some() {
                if let Some(cut) = Self::ellipsis_cut(
                    &self.tree.nodes,
                    root_id,
                    &inline_layout,
                    container_width,
                    text_overflow,
                    clamp_line,
                    &mut self.font_cx,
                    paint_layout_cx,
                ) {
                    self.tree.perf.bump(crate::perf::Counter::EllipsisBuilds);
                    // The "…", shaped once; the cut itself is found in the
                    // lines already shaped.
                    self.tree.perf.add(crate::perf::Counter::EllipsisShapes, 1);
                    inline_layout.ellipsis = Some(Box::new(cut));
                }
            }
        }

        // The relative inline elements' offsets (#1425, #2346), against the
        // containing block, before the boxes they move are written.
        self.resolve_relative_spans(root_id, &mut inline_layout);

        // Write positions from Parley layout back to child nodes
        // Walk the layout lines to find positioned inline boxes and text runs
        self.write_inline_positions(root_id, &inline_layout);

        // The out-of-flow boxes whose static position these lines hold
        // (#632). Each is placed again from them: it was read back before
        // they existed.
        let marked: Vec<RawNodeId> = inline_layout.out_of_flow.iter().map(|m| m.id).collect();

        // The fonts its inline elements are set in, for measuring their boxes
        // from a shared borrow (#2257).
        Self::note_inline_font_boxes(
            &self.tree,
            &mut self.font_cx,
            paint_layout_cx,
            &inline_layout,
        );

        // Shaped now, after the last painted frame: residency counts the
        // frames that do not draw it from here.
        self.tree
            .text_residency
            .note_shaped(inline_layout.layout.seen());
        self.tree.nodes[root_id].text_layout = Some(Box::new(inline_layout));
        self.tree.ifc.text_layout_epoch += 1;
        let stamp = self.tree.ifc.text_layout_epoch;
        self.tree.ifc.text_layout_stamps.insert(root_id, stamp);
        // Each box is told where its note is, last to first: a box noted
        // twice (hoisted out of an inline element in an anonymous box's run)
        // keeps the first, its real place.
        for (index, &id) in marked.iter().enumerate().rev() {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.set_rare_layout(|r| &mut r.static_ifc_root, Some((root_id, index)));
            }
        }
        for id in marked {
            crate::out_of_flow::place_static_after_lines(&mut self.tree, id);
        }
        // New glyphs are a paint change whether or not the root's box
        // moved: a span that left the line (`display: none`) or changed
        // its text reaches the screen only through this root. Paint-only:
        // the layout that asked for this rebuild has already run.
        self.tree.damage.paint_dirty_nodes.push(root_id);
        // A selected image's tint is as tall as its line, wherever the image
        // is drawn.
        if self.tree.nodes[root_id].carries_text_selection() {
            let changed = crate::paint::changed_image_tints(&self.tree, root_id);
            self.tree.damage.paint_dirty_nodes.extend(changed);
        }
        // New lines can move an outside list marker that sits on them.
        self.tree.note_marker_move(root_id, true);
    }

    /// Shape one IFC root's paint layout as `build_ifc_layouts` would, **even
    /// though it is outside the document**, which that function declines to
    /// do (#1069). Test support only.
    ///
    /// `walk_inline_children`'s `_ => break` arm has no known connected route
    /// (#615's argument): in a document, an in-flow block inside an inline
    /// element splits it (#513), so the walk never meets the block. Its only witnesses lay a detached
    /// subtree out, where the fold that splits the inline does not reach
    /// (`ifc_classifier_tests`, #615). Once detached roots stopped being
    /// shaped they needed this to reach the walk. The marking half they also
    /// pin is still reached by the whole-document pass itself.
    #[doc(hidden)]
    pub fn shape_ifc_root_for_tests(&mut self, root: rinch_core::dom::NodeId) {
        debug_assert!(
            self.tree
                .nodes
                .get(root.0)
                .is_some_and(|n| n.ifc_children().iter().any(|&c| self
                    .tree
                    .nodes
                    .get(c)
                    .is_some_and(|c| c.ifc_root == Some(root.0)))),
            "shape_ifc_root_for_tests: node {} is not an IFC root (no child carries its mark)",
            root.0
        );
        let max_width = self.ifc_paint_max_width(root.0);
        let mut cx = std::mem::take(&mut self.layout_cx);
        self.shape_ifc_root_paint_layout(root.0, max_width, &mut cx);
        self.layout_cx = cx;
    }

    /// The node whose style decides an IFC root's `text-overflow: ellipsis`
    /// (#1071): the root itself, unless it is an anonymous block box, when it
    /// is the box's `parent` — its block container.
    ///
    /// An anonymous box carries only the inherited properties
    /// ([`crate::computed_style::ComputedStyle::for_anonymous_box`]), and
    /// `text-overflow` and `overflow` are not inherited — yet its lines are its
    /// block container's lines, clipped by that container's `overflow`, and
    /// Chrome 153 draws the container's "…" on them. The boxes of a `<span>`
    /// split around a block child (#513) are minted with the span's block
    /// container as their `parent` too, which is the box Chrome asks.
    /// `white-space` is read there as well; the box inherits it, so the answer
    /// is the same.
    ///
    /// The anonymous box holds none of what this reads, so a restyle of the
    /// container must re-shape it: `invalidate_text_measure_for_node` drops
    /// every box in the container's `run_boxes`
    /// (`ellipsis_anonymous_box_tests.rs`).
    fn ellipsis_style_owner(nodes: &crate::node_slab::NodeSlab, root_id: RawNodeId) -> RawNodeId {
        let root = &nodes[root_id];
        match root.parent {
            Some(parent) if root.is_anonymous_block_box => parent,
            _ => root_id,
        }
    }
}

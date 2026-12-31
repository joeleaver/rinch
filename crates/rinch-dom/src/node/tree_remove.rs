//! [`NodeTree::remove_subtree`]: freeing a detached subtree and everything
//! the tree held for its nodes.

use super::{NodeTree, RawNodeId};

impl NodeTree {
    /// Remove a node and all its descendants from the slab, freeing their
    /// slots and their Taffy nodes.
    ///
    /// The one route that frees a subtree (#723): `set_inner_html`, the
    /// pseudo-element pruning on restyle, and `RinchDocument::discard_node` all
    /// reach it. Each freed slot's generation moves on (`NodeSlab::remove`), so
    /// an id kept from before names nothing, and every table this tree keeps by
    /// node id forgets the freed ids here, so no entry outlives its node to be
    /// read unchecked (`get_live`, indexing) against the slot's next occupant.
    /// That includes the hit cache (whose cached paint orders `hit_testing`
    /// reads unchecked), each node's `active_transitions`/`active_animations`
    /// entries, and the node's Taffy node (`taffy.remove`, which drops its
    /// context, the only record of which DOM node it stood for).
    ///
    /// The caller detaches the root from its parent's child list (and its
    /// Taffy contribution) and records its painted pixels
    /// (`RinchDocument::mark_subtree_paint_dirty`) first: both read the nodes
    /// this frees. An `id` that names no live node is a no-op.
    pub fn remove_subtree(&mut self, id: RawNodeId) {
        if !self.nodes.contains(id) {
            return;
        }
        self.hit_cache.invalidate();
        self.invalidation.layout_epoch = self.invalidation.layout_epoch.wrapping_add(1);
        // Collect all descendant IDs first
        let mut to_remove = Vec::new();
        self.collect_descendants(id, &mut to_remove);
        // The scroll ranges' kept walks forget the freed boxes, and the
        // walks of the freed scroll containers (#2054).
        self.out_of_flow.deep_overflow.forget_freed(&to_remove);
        for node_id in &to_remove {
            self.animations.active_transitions.remove(node_id);
            self.animations.active_animations.remove(node_id);
            if !self.animations.visibility_animated.is_empty() {
                self.animations.visibility_animated.remove(node_id);
            }
            // Guarded: `remove` hashes the key even on an empty map (#783).
            if !self.animations.finished_animations.is_empty() {
                self.animations.finished_animations.remove(node_id);
            }
            // The slab recycles slots: a node created later may be handed this
            // one, and must not inherit this node's measured sizes.
            self.ifc.ifc_measure_cache.remove(node_id);
            self.atomic.atomic_line_baselines.remove(node_id);
            self.atomic.line_baselines_superseded.remove(node_id);
            self.atomic.stale_line_baselines.remove(node_id);
            self.ifc.text_layout_stamps.remove(node_id);
            // Nor a freshness flag meant for a now-gone `<select>` (#757).
            self.interaction.select_value_fresh.remove(node_id);
            // Nor a selection remembered for a now-gone text control (#1678).
            if !self.interaction.text_selections.is_empty() {
                self.interaction.text_selections.remove(node_id);
            }
            // Nor what was recorded about a now-gone atomic inline (#1476;
            // the first two leaked until then, review of #1477).
            if !self.atomic.keyword_inline_cb_width.is_empty() {
                self.atomic.keyword_inline_cb_width.remove(node_id);
            }
            if !self.atomic.percent_inline_cb_width.is_empty() {
                self.atomic.percent_inline_cb_width.remove(node_id);
            }
            if !self.atomic.atomic_cb_height.is_empty() {
                self.atomic.atomic_cb_height.remove(node_id);
            }
            if !self.atomic.auto_inline_percent_content.is_empty() {
                self.atomic.auto_inline_percent_content.remove(node_id);
            }
            if !self.atomic.atomic_min_content.is_empty() {
                self.atomic.atomic_min_content.remove(node_id);
            }
            if !self.atomic.atomic_min_dropped.is_empty() {
                self.atomic.atomic_min_dropped.remove(node_id);
            }
            // The rest of the tables keyed by node id (#723 PR 2). Each is
            // guarded the way the ones above are: most are empty between
            // frames, and a discard of a long list asks once per node.
            if !self.invalidation.dirty_nodes.is_empty() {
                self.invalidation.dirty_nodes.remove(node_id);
            }
            if !self.damage.painted_bars.is_empty() {
                self.damage.painted_bars.remove(node_id);
            }
            if !self.damage.painted_svg_ink.is_empty() {
                self.damage.painted_svg_ink.remove(node_id);
            }
            if !self.damage.painted_image_tints.is_empty() {
                self.damage.painted_image_tints.remove(node_id);
            }
            if !self.damage.painted_content_origins.is_empty() {
                self.damage.painted_content_origins.remove(node_id);
            }
            if !self.damage.painted_effects.is_empty() {
                self.damage.painted_effects.remove(node_id);
            }
            if !self.blocks.ifc_float_bands.is_empty() {
                self.blocks.ifc_float_bands.remove(node_id);
            }
            if !self.ifc.ifc_root_registry.is_empty() {
                self.ifc.ifc_root_registry.remove(node_id);
            }
            if !self.ifc.atomic_inline_registry.is_empty() {
                self.ifc.atomic_inline_registry.remove(node_id);
            }
            if !self.out_of_flow.ancestor_absolutes.is_empty() {
                self.out_of_flow.ancestor_absolutes.remove(node_id);
            }
            if !self.ifc.dirty_ifc_text_roots.is_empty() {
                self.ifc.dirty_ifc_text_roots.remove(node_id);
            }
            if !self.invalidation.relative_offset_roots.is_empty() {
                self.invalidation.relative_offset_roots.remove(node_id);
            }
            if !self.ifc.dirty_atomic_inlines.is_empty() {
                self.ifc.dirty_atomic_inlines.remove(node_id);
            }
            // A measure leaf is a Taffy node of the root's own, standing for
            // no DOM node (#466).
            if let Some(leaf) = self.taffy.measure_leaf_of(*node_id) {
                let _ = self.taffy.remove(leaf);
            }
            // The interaction state names one node each.
            for slot in [
                &mut self.interaction.hovered_node,
                &mut self.interaction.focused_node,
                &mut self.interaction.keyboard_editor,
                &mut self.interaction.active_node,
                &mut self.interaction.press_target,
                &mut self.interaction.tab_start,
                &mut self.interaction.unfocused_press,
            ] {
                if *slot == Some(*node_id) {
                    *slot = None;
                }
            }
        }
        // The lists keyed by node id, once per call rather than once per node.
        // A short subtree (a list row) is searched linearly.
        //
        // Four frame-scoped lists are not pruned here: `paint_dirty_nodes`,
        // `bar_check_parents`, `ifc_seeds` and `styled_unrendered`. Every
        // insertion and removal pushes to them, so between two frames they grow
        // with the churn, and pruning them on each free made discarding a long
        // list quadratic (1000 rows discarded per round for nine rounds without
        // a frame: minutes in a debug build). Each is drained by the next frame
        // and read only through checked lookups (`compute_damage_impl`,
        // `consume_paint_dirty`, `bar_watch_scrollers`, `compute_ifc_scope`,
        // the `styled_unrendered` drain in `resolve_layout`), so a freed id in
        // one is skipped there and gone after the frame.
        //
        // Nor are the two style lists, `style_roots` and `style_dirty_nodes`,
        // for the same reason (#2627): a structural selector pushes a root per
        // invalidated sibling, so discarding N rows one call at a time under
        // `li:nth-child(odd)` scanned a list of about 2N roots per call. Both
        // are drained by the next resolve, and both drains look ids up through
        // the generation-checked `NodeSlab::get` (`depth_if_connected` in
        // `resolve_styles_inner`, `apply_stylo_styles_to_taffy`), so a freed id
        // is dropped there. That holds when its slot has already been reused:
        // the new node has a later generation, so the stale id still names
        // nothing (`discard_churn_tests::a_stale_style_root_does_not_style_the_node_in_its_slot`).
        let set: rustc_hash::FxHashSet<RawNodeId> = if to_remove.len() > 16 {
            to_remove.iter().copied().collect()
        } else {
            Default::default()
        };
        let gone = |x: &RawNodeId| {
            if set.is_empty() {
                to_remove.contains(x)
            } else {
                set.contains(x)
            }
        };
        fn prune<T>(v: &mut Vec<T>, gone: impl Fn(&T) -> bool, steps: &mut u64) {
            if !v.is_empty() {
                *steps += v.len() as u64;
                v.retain(|x| !gone(x));
            }
        }
        let mut steps = 0u64;
        prune(&mut self.blocks.tables_owed, gone, &mut steps);
        prune(&mut self.blocks.cells_to_align, gone, &mut steps);
        prune(&mut self.blocks.floats, gone, &mut steps);
        prune(&mut self.blocks.line_clamp_roots, gone, &mut steps);
        prune(&mut self.blocks.line_clamped, gone, &mut steps);
        prune(&mut self.blocks.float_avoiders, gone, &mut steps);
        prune(&mut self.blocks.float_blank_runs, gone, &mut steps);
        prune(&mut self.blocks.tables, gone, &mut steps);
        prune(
            &mut self.out_of_flow.placed_absolutes,
            |(x, _)| gone(x),
            &mut steps,
        );
        prune(
            &mut self.out_of_flow.abs_static_fits,
            |(x, _)| gone(x),
            &mut steps,
        );
        prune(&mut self.out_of_flow.abs_chain_marked, gone, &mut steps);
        prune(&mut self.scroll.scroll_lock_roots, gone, &mut steps);
        prune(&mut self.scroll.scroll_lock_exempt, gone, &mut steps);
        prune(&mut self.blocks.anonymous_block_boxes, gone, &mut steps);
        prune(&mut self.blocks.split_inlines, gone, &mut steps);
        prune(&mut self.animations.ended_animations, gone, &mut steps);
        prune(
            &mut self.animations.visibility_moved_alone,
            gone,
            &mut steps,
        );
        prune(self.damage.minify_deferred.get_mut(), gone, &mut steps);
        prune(self.atomic.atomic_min_requests.get_mut(), gone, &mut steps);
        prune(&mut self.animations.animated_recascade, gone, &mut steps);
        prune(&mut self.blocks.outside_markers, gone, &mut steps);
        prune(&mut self.blocks.marker_moves, |(x, _)| gone(x), &mut steps);
        prune(&mut self.scroll.scroll_into_view_requests, gone, &mut steps);
        prune(
            &mut self.scroll.scroll_to_fraction_requests,
            |(x, _, _)| gone(x),
            &mut steps,
        );
        prune(
            &mut self.scroll.pending_scroll_clamps,
            |(x, _)| gone(x),
            &mut steps,
        );
        prune(
            &mut self.scroll.unsettled,
            |write| gone(&write.node),
            &mut steps,
        );
        prune(&mut self.scroll.put_by, |(x, _)| gone(x), &mut steps);
        let stale_extents = self.scroll.stale_extents.get_mut();
        steps += stale_extents.len() as u64;
        stale_extents.retain(|(x, _), _| !gone(x));
        prune(&mut self.images.pending_img_errors, gone, &mut steps);
        prune(
            &mut self.invalidation.textarea_extent_dirty,
            gone,
            &mut steps,
        );
        if !self.atomic.atomic_leaf_layouts.is_empty() {
            steps += self.atomic.atomic_leaf_layouts.len() as u64;
            self.atomic.atomic_leaf_layouts.retain(|(x, _), _| !gone(x));
        }
        self.invalidation.free_prune_steps += steps;
        for node_id in to_remove {
            let node = self.nodes.remove(node_id);
            // The pictures it used may be used by no node now
            // (`image_cache::retention`).
            for src in crate::image_cache::sources_used_by(&node) {
                self.image_cache.note_released(src);
            }
            if node.style_isolated {
                self.counts.isolated_nodes -= 1;
            }
            // Its Taffy node goes with it, context and all (#723:
            // `set_inner_html` leaked one Taffy node per freed node until
            // then). The root's was detached from its parent by the caller.
            if let Some(taffy_id) = self.taffy.taffy_of_node(node.id) {
                let _ = self.taffy.remove(taffy_id);
            }
        }
        // The slab drops vacant slots from its end (#3231): the tables the
        // hit tester indexes by slot follow it down.
        self.hit_cache.fit_to(self.nodes.slot_bound());
    }

    /// The bytes the node storage holds on the heap: the slab (its slots,
    /// free list, generations and every node's box, not what a node points
    /// to) and the tables indexed by slab slot, the hit tester's and the
    /// scrollbar's kept walks'. A diagnostic: what a document keeps after
    /// freeing a big tree (issue #3231, `examples/mem-probe --high-water`).
    /// Taffy's storage and the layout tree's boxes are not in it.
    pub fn node_storage_bytes(&self) -> usize {
        self.nodes.heap_bytes()
            + self.hit_cache.slot_table_bytes()
            + self.out_of_flow.deep_overflow.heap_bytes()
    }

    /// `id` and everything below it, including the anonymous block boxes a
    /// container holds for its inline runs (`run_boxes`): they are slab nodes
    /// of its own that no `children` list names, and outlive it otherwise.
    fn collect_descendants(&self, id: RawNodeId, out: &mut Vec<RawNodeId>) {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            out.push(id);
            stack.extend(node.children.iter().rev().copied());
            for &b in &node.run_boxes {
                if self
                    .nodes
                    .get(b)
                    .is_some_and(|anon| anon.parent == Some(id))
                {
                    stack.push(b);
                }
            }
        }
    }
}

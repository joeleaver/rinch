//! Layout engine: Taffy layout resolution, text measurement, display:contents, and IFC invalidation.
//!
//! The root pass (`resolve_layout`) is here; the rest is split by
//! responsibility into the submodules below:
//!
//! - `taffy_compute`: the root Taffy compute and its measure closures.
//! - `read_back`: reading Taffy's layout back into each node's `layout`.
//! - `scroll_extents`: textarea extents and the scroll-offset clamp.
//! - `display_contents`: `display: contents` splicing and the box-tree walk.
//! - `taffy_children`: Taffy child lists and owners, checked add / remove / detach.
//! - `invalidation`: text and IFC invalidation.
//! - `detach_styles`: style state reset when a subtree leaves the document.

mod detach_styles;
mod display_contents;
mod invalidation;
mod read_back;
mod scroll_extents;
mod taffy_children;
mod taffy_compute;

use crate::RinchDocument;

/// How `RINCH_TREE_CHECK` makes the post-layout sweep behave (#584).
///
/// The sweep is a debug-build invariant check, so `Off` is the whole cost in a
/// release build: the `cfg(debug_assertions)` block around its only reader is
/// compiled out.
#[cfg(debug_assertions)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeCheckMode {
    /// Unset. The sweep does not run.
    Off,
    /// `RINCH_TREE_CHECK=warn` — print violations and carry on, which is what
    /// the flag did for its whole life before #584. Kept for driving a real app
    /// under the flag: a window that keeps running and complains is more use
    /// there than a panic inside a frame.
    Warn,
    /// Any other value, `1` included. A violation **fails the layout pass**,
    /// which fails the test it happened in without anybody having to pass
    /// `--nocapture`.
    Fail,
}

#[cfg(debug_assertions)]
impl TreeCheckMode {
    fn from_env() -> Self {
        match std::env::var("RINCH_TREE_CHECK") {
            Err(_) => Self::Off,
            Ok(v) if v.eq_ignore_ascii_case("warn") => Self::Warn,
            Ok(_) => Self::Fail,
        }
    }
}

impl RinchDocument {
    /// Resolve layout using Taffy.
    ///
    /// Computes layout for the entire tree given a viewport size,
    /// then reads layout results back into each node's `layout` field.
    /// Text nodes are measured using Parley for accurate text layout.
    pub fn resolve_layout(&mut self, width: f32, height: f32) {
        use crate::perf::Counter;
        // Layout time is this call's wall clock minus the style time spent
        // inside it (`resolve_styles` / `apply_stylo_styles_to_taffy` time
        // themselves), so the two phases never double count.
        let t0 = web_time::Instant::now();
        let style_before = self.tree.perf.get(Counter::TimeStyleNs);
        self.tree.perf.bump(Counter::LayoutResolves);
        let epoch = self.tree.invalidation.layout_epoch;
        self.resolve_layout_inner(width, height);
        self.align_table_cells();
        // Outside list markers are placed from the finished lines (#1356). An
        // item that gained or lost the marker's minimum line is laid out
        // again, once: the second pass cannot change what the first found
        // (the floor only grows a box that has no line).
        if self.tree.invalidation.layout_epoch != epoch && self.place_list_markers() {
            self.tree.invalidation.layout_dirty = true;
            self.resolve_layout_inner(width, height);
            self.align_table_cells();
            self.place_list_markers();
        }
        let total = t0.elapsed().as_nanos() as u64;
        let style = self
            .tree
            .perf
            .get(Counter::TimeStyleNs)
            .wrapping_sub(style_before);
        self.tree
            .perf
            .add(Counter::TimeLayoutNs, total.saturating_sub(style));
        // The boxes are final: settle the roots a query shaped again, and
        // drop the lines of text paint stopped drawing, if it painted since
        // the last pass (`crate::text_residency`).
        self.settle_text_residency();
    }

    fn resolve_layout_inner(&mut self, width: f32, height: f32) {
        use crate::perf::Counter;

        let old_viewport = self.tree.viewport;
        self.tree.viewport = crate::layout::Viewport { width, height };

        // The hit tester's memo describes the boxes as they are, so every path
        // below that can move one drops it. The one that cannot — the
        // paint-only skip, which runs no Taffy compute and rebuilds no text
        // layout — keeps it (#911): a scroll notch's frame takes that path, and
        // dropping the memo there made every notch rebuild every row's extent.
        // A restyle on that path invalidates in `resolve_styles`, and a
        // background image landing in `push_dirty`.
        let viewport_changed =
            (old_viewport.width - width).abs() > 0.5 || (old_viewport.height - height).abs() > 0.5;

        // A viewport change restyles only what the new size reaches — a
        // flipped media query restyles everything, a viewport unit its users —
        // and always re-runs layout. See `restyle_for_viewport_change`.
        if viewport_changed {
            self.restyle_for_viewport_change(width, height);
        }

        // Drain completed image loads and update intrinsic dimensions.
        //
        // A newly decoded image changes a Taffy node's *context*, not its Taffy
        // style, so the `mark_dirty` inside `drain_pending_images` is invisible
        // to the `if !layout_dirty { return }` below and the whole compute is
        // skipped — leaving the `<img>` at the 0x0 intrinsic size it was
        // created with, laid out as nothing and painted as nothing, however
        // many frames follow. That is the same class of miss the viewport
        // branch above records, and an image landing is the other thing that
        // needs a recompute without any style having changed. (The drain
        // answers `false` for a `background-image`, which changes no box — it
        // publishes those by marking their users paint-dirty instead.)
        if self.drain_pending_images() {
            self.tree.invalidation.layout_dirty = true;
        }
        // A picture the last paint could not afford to filter is painted
        // again (#2456).
        self.tree.drain_deferred_minify();

        // Resolve Stylo styles and apply to Taffy nodes (only if dirty)
        // The nodes a tick moved a `color` / `font-size` sample on (#777,
        // #787) are restyled by this frame's one cascade.
        for id in std::mem::take(&mut self.tree.animations.animated_recascade) {
            self.mark_recascade(id);
        }
        if self.tree.invalidation.styles_dirty {
            self.resolve_styles();
            self.apply_stylo_styles_to_taffy();
            self.tree.invalidation.styles_dirty = false;
        }
        // A `color` / `font-size` transition or animation that pass started
        // or ended is cascaded once more, with its samples (#777, #787), so
        // this frame's descendants and `em` lengths already see it. Once: the
        // second pass starts nothing the first did not.
        if !self.tree.animations.animated_recascade.is_empty() {
            for id in std::mem::take(&mut self.tree.animations.animated_recascade) {
                self.mark_recascade(id);
            }
            self.resolve_styles();
            self.apply_stylo_styles_to_taffy();
            self.tree.invalidation.styles_dirty = false;
            self.tree.animations.animated_recascade.clear();
        }
        // Stylo frees an unused rule node only through the rule tree's GC,
        // which its own traversal runs and rinch's hand-rolled cascade did
        // not. Every frame of a `color` / `font-size` animation mints rule
        // nodes for its samples (#777, #787), so without this they and their
        // declaration blocks piled up for as long as it ran (review of
        // #2564: +14.8 MB over 30k frames). Single-threaded here, which
        // `maybe_gc` requires; it collects once ~300 nodes are free.
        self.stylist.rule_tree().maybe_gc();
        // A table whose rows came or went with no restyle — a removal, a row
        // moved in from elsewhere — still owes a rebuild.
        self.resolve_tables();
        // Everything styled so far is rendered by this frame; a later
        // cascade has a before-change style to transition from.
        for id in std::mem::take(&mut self.tree.invalidation.styled_unrendered) {
            if let Some(n) = self.tree.nodes.get_mut(id) {
                n.styled_unrendered = false;
            }
        }
        // …and every animation minted so far starts its clock with it
        // (#768).
        if !self.tree.animations.active_animations.is_empty() {
            let now = self.animation_now_ms();
            self.tree.start_pending_animations(now);
        }

        // Trigger loads for any background-image URLs not yet in the cache
        // (on wasm32 only queued: the host runs them outside this borrow,
        // `image_cache::run_queued_loads`).
        self.request_background_image_loads();
        // Then let go of the pictures no node uses any more, when the cache
        // has grown enough to pay for looking (`image_cache::retention`).
        self.tree.release_unused_images();

        // Skip full layout recompute when no layout-affecting properties changed.
        // Paint-only changes (background-color, opacity, cursor on hover) set
        // styles_dirty but NOT layout_dirty, so we resolve styles above but
        // skip the expensive Taffy compute + IFC rebuild below.
        //
        // However, text-affecting style changes (font-size, font-weight, font-style,
        // text-decoration) don't change Taffy styles so layout_dirty won't be set.
        // For these, skip Taffy but still rebuild the affected IFC text layouts.
        //
        // A `<textarea>` whose value changed owes its scroll range and clamp
        // whichever way this goes: here when layout is skipped, and in
        // `clamp_scroll_offsets` (which refreshes every textarea) when it runs.
        // A `field-sizing: content` textarea whose text was written owes a
        // layout when the text measures differently (#3203).
        self.resync_content_sized_textareas();
        if self.tree.invalidation.layout_dirty {
            self.tree.invalidation.textarea_extent_dirty.clear();
        } else {
            self.refresh_value_changed_textareas();
        }
        if !self.tree.invalidation.layout_dirty {
            // A relative inline's inset change (#2412) takes this path too:
            // `build_ifc_layouts` keeps its lines and moves their spans.
            if !self.tree.ifc.dirty_ifc_text_roots.is_empty()
                || !self.tree.invalidation.relative_offset_roots.is_empty()
            {
                self.tree.hit_cache.invalidate();
                self.tree.invalidation.layout_epoch =
                    self.tree.invalidation.layout_epoch.wrapping_add(1);
                self.tree.perf.bump(Counter::LayoutSkippedTextOnly);
                let t = web_time::Instant::now();
                let mut temp_layout_cx = std::mem::take(&mut self.layout_cx);
                self.build_ifc_layouts(&mut temp_layout_cx);
                self.layout_cx = temp_layout_cx;
                self.tree.perf.add_elapsed(Counter::TimeBuildIfcNs, t);
                self.tree.ifc.dirty_ifc_text_roots.clear();
                // The rebuild may have moved an
                // atomic inline along its line (`text-align`), and no
                // read-back runs on this path. It moves an inline span the
                // same way, and a box whose containing block that span is
                // (#631) with it; nothing but a second look says so.
                if self.tree.out_of_flow.abs_inline_cb_seen {
                    self.measure_inline_containing_blocks();
                    self.tree.out_of_flow.abs_late_moves = true;
                }
                crate::out_of_flow::replace_all(&mut self.tree);
                // The rebuild may also have moved the static position of a
                // box that is shrunk to fit from it (`text-align` moves its
                // line, or an atomic inline it sits in): its width is owed a
                // compute after all (#1404).
                if !self.resolve_static_shrink_to_fit() {
                    return;
                }
            } else {
                if viewport_changed {
                    self.tree.hit_cache.invalidate();
                    self.tree.invalidation.layout_epoch =
                        self.tree.invalidation.layout_epoch.wrapping_add(1);
                }
                self.tree.perf.bump(Counter::LayoutSkippedPaintOnly);
                return;
            }
        }
        self.tree.hit_cache.invalidate();
        self.tree.invalidation.layout_epoch = self.tree.invalidation.layout_epoch.wrapping_add(1);
        self.tree.invalidation.layout_dirty = false;

        let root_taffy = match self.tree.taffy.taffy_of_node(self.tree.root_id) {
            Some(id) => id,
            None => return,
        };
        // IFC setup passes only need to run when tree structure or display modes
        // changed. Text-only changes (e.g. slider label "50%" → "19%") preserve the
        // existing IFC structure and Taffy's internal cache — only the dirty text
        // node gets re-measured, avoiding the 80ms full-tree Parley rebuild.
        if self.tree.ifc.ifc_dirty {
            self.tree.ifc_setup_passes += 1;
            self.tree.perf.bump(Counter::IfcFullPasses);
            match self.tree.ifc.ifc_full_reason.take() {
                Some(reason) => self.tree.perf.bump(reason.counter()),
                None => self.tree.perf.bump(Counter::IfcFullUnattributed),
            }
            // A whole-document pass covers every seed recorded since the last.
            self.tree.ifc.ifc_seeds.clear();
            // Structural change — clear dirty_ifc_text_roots so
            // build_ifc_layouts considers ALL IFC roots (and rebuilds every
            // one without a valid `text_layout`). Without this, stale entries
            // from set_text_content calls during rendering (before
            // setup_inline_formatting_contexts assigns correct ifc_root
            // values) cause build_ifc_layouts to skip newly created IFC roots
            // — making their text invisible.
            //
            // The measure cache is **not** cleared any more. Every insert
            // into `dirty_ifc_text_roots` dropped that root's sizes when it
            // was made, so forgetting the set loses nothing; and which roots'
            // *content* this change touched is answered below, by
            // `refresh_ifc_signatures`, once the passes that decide it have
            // run. Clearing the whole cache here re-shaped every IFC root in
            // the document to measure one appended row.
            let t_ifc = web_time::Instant::now();
            self.tree.perf.bump(Counter::IfcSetupPasses);
            self.tree.ifc.dirty_ifc_text_roots.clear();

            // Handle display:contents by rebuilding taffy children for affected nodes
            // Text that may be a Taffy box gets its leaf first (`text_leaf.rs`).
            self.materialize_text_leaves(None);
            self.sync_display_contents(None);

            // Detect and set up inline formatting contexts
            self.setup_inline_formatting_contexts(None);

            // A text leaf an atomic inline's flex or grid interior measures
            // reads its parent's style when it is measured
            // (`TextMeasure::of`), so it is right whatever ran before. It was
            // a copy refreshed by a sync pass here, which had to run before
            // the line below: measured first, the copy's create-time
            // placeholders sized every `inline-flex` and `inline-grid` at
            // 16px (#625).

            // Pre-compute layout for inline-block children that were detached from Taffy.
            // They need their own subtree measured so walk_inline_children can read dimensions.
            self.compute_inline_block_layouts();

            // Which roots did this change actually reach? Last, because the
            // signature folds in each atomic inline's size, which the line
            // above has only just decided.
            self.refresh_ifc_signatures(None);

            self.tree.ifc.ifc_dirty = false;
            self.tree.perf.add_elapsed(Counter::TimeIfcSetupNs, t_ifc);
        } else if !self.tree.ifc.ifc_seeds.is_empty() {
            // The scoped structural pass (`crate::ifc_scope`): the same passes,
            // in the same order, over only the formatting containers the
            // recorded mutations reached. Everything else keeps its splices,
            // boxes, marks and measures, and so its Taffy cache.
            let t_ifc = web_time::Instant::now();
            let scope = self.compute_ifc_scope();
            if !scope.is_empty() {
                self.tree.ifc_setup_passes += 1;
                self.tree.perf.bump(Counter::IfcSetupPasses);
                self.tree.perf.bump(Counter::IfcScopedPasses);
                self.tree
                    .perf
                    .add(Counter::IfcScopeContainers, scope.containers.len() as u64);
                self.tree
                    .perf
                    .add(Counter::IfcScopeNodes, scope.nodes.len() as u64);
                self.materialize_text_leaves(Some(&scope));
                self.sync_display_contents(Some(&scope));
                self.setup_inline_formatting_contexts(Some(&scope));
                self.measure_scoped_atomic_inlines(&scope);
                self.refresh_ifc_signatures(Some(&scope));
            }
            // What the scope queued (the atomic inlines around its
            // containers), what `refresh_ifc_signatures` queued, and what any
            // other change queued since the last pass.
            self.remeasure_dirty_atomic_inlines();
            self.tree.perf.add_elapsed(Counter::TimeIfcSetupNs, t_ifc);
        } else {
            // An atomic inline is detached from its parent's Taffy child list,
            // so the compute below cannot reach it and the branch above — the
            // only thing that ever sized one — has been skipped. Re-measure the
            // ones something actually changed under (issue #661), before the
            // compute, because the enclosing IFC line-breaks against the box
            // this produces.
            self.remeasure_dirty_atomic_inlines();
        }

        let available_space = taffy::Size {
            width: taffy::AvailableSpace::Definite(width),
            height: taffy::AvailableSpace::Definite(height),
        };

        self.tidy_tables();
        self.sync_float_avoidance();
        let mut text_layout_cache = self.run_taffy_compute(root_taffy, available_space);

        // #120: an inline-block with a percentage main size is pre-measured detached
        // from Taffy under `MaxContent` (see `compute_inline_block_layouts`), where it
        // has no containing block to resolve the percentage against — so it collapses
        // to min-content. Its containing block only has a width once the compute above
        // has run. Re-measure those inline-blocks against that width now, and if any
        // changed size, re-run the compute so the enclosing IFCs line-break against the
        // corrected boxes. Costs nothing when no percentage inline-block exists.
        //
        // More than once only for #1476: a compute that met an `auto` box
        // too wide for a line, in a container sized from its content, lined
        // it up at its max-content width for want of its min-content one;
        // the pass measures that, the next compute sizes the container from
        // it, and the pass after caps the box in it.
        // A pass that measured no such size is followed by one compute and
        // no further pass, as before.
        let mut inline_rounds_left = crate::ifc::MAX_INLINE_ROUNDS;
        while inline_rounds_left > 0 && self.resolve_percentage_inline_blocks() {
            text_layout_cache = self.run_taffy_compute(root_taffy, available_space);
            inline_rounds_left -= 1;
            if !self.tree.atomic.atomic_contributions_changed {
                break;
            }
        }

        // #386: an absolute box whose containing block is an ancestor that is
        // not its layout parent is sized against that ancestor's padding box,
        // which only the compute above has produced (`crate::out_of_flow`).
        // Each such box whose Taffy style was baked for another size is
        // rewritten and the compute re-run: once, plus once per level of a
        // containing block that is itself such a box. Costs one `is_empty`
        // when the document holds no such box — an absolute child of its own
        // positioned parent is not one — and no compute when every one of
        // them is already baked for the size its ancestor came out at.
        //
        // #278: a mixed `calc(%, px)` value has no Taffy representation (see
        // `calc_layout.rs`), so its style carries a seed until the containing
        // block has a size. Resolve every such value against the sizes the
        // compute above produced and re-run until nothing moves — a calc
        // container whose child is calc-sized converges one level per pass.
        // On the converged path no layout result is read (and nothing
        // painted) from a seed value. Percentage cycles are not what the cap
        // is for — those are broken the way browsers and Taffy break them,
        // by resolving a percentage against an *indefinite* basis as
        // zero/auto (`calc_axis_definite`). The cap bounds the residual
        // content-feedback corner (e.g. `min-size: auto` growing a nominally
        // definite axis): a capped run lays out from the last iterate — a
        // wrong but bounded answer after 8 extra computes — and says so on
        // stderr once per process rather than hiding it.
        //
        // The two share one loop because each can move the other's basis (a
        // calc-sized containing block; a calc inside a re-sized absolute), and
        // the absolutes go first so a `Calc` on one resolves against the
        // containing block this pass baked it for. An absolute nested more
        // than 8 containing blocks deep in *non-parent* ones stops at the cap
        // the same way.
        //
        // The outer loop runs once. It runs a second time only when the
        // read-back finds an absolute box whose containing block is not the
        // one the style sites recorded for it (`out_of_flow::note_kind_at_read`
        // — a box between the two started or stopped generating a box, with
        // no restyle of the absolute one): the box is then resolved, computed
        // and read again before anything is painted from it.
        //
        // #631: the outermost loop runs once, too. A containing block that is
        // an inline span has no size until the lines are built, which is
        // after the read-back; a box sized from one is checked against it
        // then, and a rewrite sends the layout round again — compute, read,
        // lines. Only a document holding such a box asks
        // (`abs_inline_cb_seen`), and only a box whose **size** depends on a
        // span whose fragment changed size this layout goes round: once,
        // plus once per level of such a box inside another.
        let mut inline_rounds = 0;
        // Styles the check after the lines rewrote: a compute is owed.
        let mut rebaked = false;
        // Boxes a block line clamp changed after the lines (#2581): a
        // compute is owed.
        let mut reclamped = false;
        loop {
            let mut reread = false;
            loop {
                let mut fixpoint_passes = 0;
                loop {
                    let absolutes = self.resolve_ancestor_absolutes(false) || rebaked;
                    rebaked = false;
                    let clamps = std::mem::take(&mut reclamped);
                    let (calcs, calcs_in_atomic) = self.resolve_layout_calcs();
                    if !absolutes && !calcs && !clamps {
                        break;
                    }
                    // A rewritten calc inside an atomic inline is in that box's
                    // own detached compute too (#2136): the same re-measure.
                    if absolutes || calcs_in_atomic || clamps {
                        if absolutes {
                            self.tree.perf.bump(Counter::AbsContainingBlockPasses);
                        }
                        // A re-baked box inside an atomic inline is in that box's own
                        // detached compute, which the root compute does not reach.
                        self.remeasure_dirty_atomic_inlines();
                    }
                    if calcs {
                        self.tree.perf.bump(Counter::CalcFixpointPasses);
                    }
                    text_layout_cache = self.run_taffy_compute(root_taffy, available_space);
                    // The re-measure above sized a percentage atomic inline with no
                    // containing block, as the pass before the first compute does.
                    if absolutes || calcs_in_atomic || clamps {
                        let mut inline_rounds_left = crate::ifc::MAX_INLINE_ROUNDS;
                        while inline_rounds_left > 0 && self.resolve_percentage_inline_blocks() {
                            text_layout_cache = self.run_taffy_compute(root_taffy, available_space);
                            inline_rounds_left -= 1;
                            if !self.tree.atomic.atomic_contributions_changed {
                                break;
                            }
                        }
                    }
                    fixpoint_passes += 1;
                    if fixpoint_passes >= 8 {
                        static CAP_WARNING: std::sync::Once = std::sync::Once::new();
                        CAP_WARNING.call_once(|| {
                        eprintln!(
                            "[rinch] layout fixpoint hit its iteration cap; a mixed calc() in                          this document is feeding back into its own basis (or absolute                          boxes are nested more than 8 non-parent containing blocks deep)                          and its layout is approximate (reported once per process)"
                        );
                    });
                        break;
                    }
                }

                // Read layout results back into nodes
                crate::out_of_flow::begin_read(&mut self.tree);
                self.read_layout_results(self.tree.root_id);
                // The walk above is over the **element** tree, and an anonymous block
                // box is not in it (#566) — so nothing above visits one, and its
                // `layout` would stay at the origin while its line is measured and
                // painted from it. Read them back here rather than teaching the
                // recursion a second child list: the recursion must keep visiting the
                // run's *members* (their IFC-assigned position is preserved inside it),
                // so a box tree walk that replaced them would lose that, and a walk
                // that unioned them would cost every node a merge for the sake of a
                // handful of boxes. This is O(boxes) and off the per-node path.
                for anon_id in self.tree.blocks.anonymous_block_boxes.clone() {
                    self.read_layout_results_for_box(anon_id);
                }
                if reread || !std::mem::take(&mut self.tree.out_of_flow.abs_resolve_owed) {
                    self.tree.out_of_flow.abs_resolve_owed = false;
                    break;
                }
                reread = true;
            }

            // Build inline layouts for IFC roots (rebuild with final widths and store)
            // Temporarily take layout_cx out to avoid borrow conflict
            let t = web_time::Instant::now();
            let mut temp_layout_cx = std::mem::take(&mut self.layout_cx);
            self.build_ifc_layouts(&mut temp_layout_cx);
            self.layout_cx = temp_layout_cx;
            self.tree.perf.add_elapsed(Counter::TimeBuildIfcNs, t);
            self.tree.ifc.dirty_ifc_text_roots.clear();

            if self.tree.out_of_flow.abs_inline_cb_seen {
                self.measure_inline_containing_blocks();
            }
            let spans_changed = self.tree.out_of_flow.abs_inline_cb_seen
                && inline_rounds < 8
                && self.resolve_ancestor_absolutes(true);
            // #1404: a box shrunk to fit from its static position has the
            // room its containing block leaves after that position, which
            // the lines (a place in one, an atomic inline on the way up)
            // have only now settled. One `is_empty` without such a box.
            let statics_changed = inline_rounds < 8 && self.resolve_static_shrink_to_fit();
            // A `-webkit-line-clamp` counted through block children ends
            // where its Nth line, only now built, ends (#2581). One `is_empty`
            // without a clamp.
            let clamps_changed = inline_rounds < 8 && self.resolve_block_line_clamps();
            if spans_changed || statics_changed || clamps_changed {
                inline_rounds += 1;
                rebaked = spans_changed || statics_changed;
                reclamped = clamps_changed;
                continue;
            }
            break;
        }

        // Copy cached text layouts to nodes (use the exact layouts from
        // measurement) — the root compute's text leaves and, since #904, the
        // ones the detached atomic-inline computes measured this pass (an
        // `inline-flex` label), which the root compute never reaches.
        let mut text_layout_cache = text_layout_cache;
        text_layout_cache.extend(std::mem::take(&mut self.tree.atomic.atomic_leaf_layouts));
        self.copy_cached_text_layouts(text_layout_cache);

        // Clamp scroll offsets to the valid range after layout. When a scroll
        // container shrinks (e.g., window resize makes max-height smaller) or
        // grows (content now fits), the old scroll offset may exceed the new
        // max; clamping here ensures paint and hit-testing use valid values.
        // **After** the two text passes above: the range is `content_extents`,
        // which reads an IFC root's and an anonymous box's `text_layout`, and
        // before them that is last pass's lines or none (review of #1045 — a
        // bottom-pinned text scroller snapped to 0 when text was appended).
        self.clamp_scroll_offsets();
        // An absolute box was placed from its ancestors' layouts as it was
        // read back (#386), and two things on the way to its containing block
        // have only now been written: where `build_ifc_layouts` put an atomic
        // inline on its line, and the scroll offsets as clamped. Place again
        // the ones that moves. (No box placed here is in any scroll range —
        // `contributes_to_scrollable_overflow` — so the clamp above did not
        // need this first.) A third: the lines themselves, which are what an
        // inline span's fragments — a containing block with no box of its
        // own, #631 — are measured in; a box resolved against one was read
        // back before this layout's lines existed.
        if self.tree.out_of_flow.abs_inline_cb_seen {
            self.tree.out_of_flow.abs_late_moves = true;
        }
        crate::out_of_flow::replace_all(&mut self.tree);

        // Arm transitions now that the first layout has completed, so nothing
        // transitions into existence on page load.
        //
        // `Node::has_been_styled` is not enough on its own: a tree is cascaded
        // more than once before its first layout — appending a `<style>`
        // element restyles every element its rules reach on the spot
        // (`flush_stylist`, #884) — so a component that appends its own
        // stylesheet after building its markup leaves every node already
        // styled, and the next rule it loads is a *change* on an already-styled
        // node.
        //
        // **This arms transitions and nothing else** (issue #762). A
        // `@keyframes` animation has no before-change style to be wrong about
        // and runs on the very first frame, exactly as in a browser; the
        // animation half of `apply_stylo_styles_to_taffy` deliberately reads no
        // flag. It used to read this one, and an animation present in the first
        // frame therefore never started at all.
        if !self.tree.animations.transitions_enabled {
            self.tree.animations.transitions_enabled = true;
        }

        // `RINCH_TREE_CHECK=1` sweeps every Taffy-tree inconsistency, every
        // orphaned box (#476), every unreachable subtree (#589) and every
        // DOM-tree inconsistency (#578) after each layout, so the invariant can
        // be checked across a whole suite rather than only where a fixture
        // thought to ask. Debug builds only, and the env read is cached —
        // release compiles the whole thing out.
        //
        // **A violation FAILS (#584).** It used to be an `eprintln!` beside an
        // assertion that never ran, and `cargo test` captures stderr for every
        // test that *passes* — which was all of them. So the sweep ran, found
        // whatever was there, and printed none of it unless someone remembered
        // `-- --nocapture`: for the whole life of the flag, including the
        // #476/#477 work it was built for, and including the 16 lines #597's
        // defect was hiding inside. Measured while wiring #578 — a deliberately
        // injected violation printed 149 times with `--nocapture` and **0**
        // times without it.
        //
        // Failing is what removes the thing you have to remember: libtest prints
        // a *failing* test's captured output in its summary, so the reason
        // arrives with the failure and `--nocapture` becomes unnecessary rather
        // than merely advisable. Two things could still absorb it, and neither
        // does today (checked, not assumed): a `catch_unwind` that swallows
        // rather than re-propagates — the four in `crates/rinch/tests` all
        // re-propagate, by design and by their own docs — and a `#[should_panic]`
        // around a layout pass, of which the two crates have exactly one
        // (`ifc_leaf_invariant_tests`), pinned to a different message, so this
        // panic fails it rather than satisfying it.
        //
        // `tree_check_verdict` is what fails; its docs keep the history of the
        // waived arm it had while #513 and then #591 were open. `RINCH_TREE_CHECK=warn` keeps
        // the old print-only behaviour, for driving a real app under the flag
        // where a panic mid-frame is less use than a running window.
        //
        // `dom_tree_violations` is in the sweep because the paragraph above was,
        // until #578, false of the one invariant that most needed it. The Taffy
        // check compares the Taffy tree against itself, so it is structurally
        // blind to DOM corruption — both of #566's reconciler failures had a
        // *consistent* Taffy tree over a broken DOM and this hook reported
        // all-clear through every one of them. The check added because no
        // fixture thought to ask was the check no sweep was asking.
        //
        // **`run_bookkeeping_violations` (R) is deliberately not here.** It is
        // the one of the three that is not any-time-true: it describes the run
        // bookkeeping, which `create_anonymous_block_boxes` rebuilds, so it only
        // means anything after a pass that actually ran that rebuild. This hook
        // sits at the end of `resolve_layout`, which looks like such a point and
        // is not always one — the IFC passes above are skipped whenever
        // `ifc_dirty` is false, so a text-only pass reaches here having re-minted
        // nothing. Sweeping R would put a check that can report correct state as
        // a violation into the one place whose value depends on a clean run
        // meaning something. That is what invariant E was deleted for; do not
        // "finish the job" by adding the third.
        #[cfg(debug_assertions)]
        {
            static MODE: std::sync::OnceLock<TreeCheckMode> = std::sync::OnceLock::new();
            match *MODE.get_or_init(TreeCheckMode::from_env) {
                TreeCheckMode::Off => {}
                TreeCheckMode::Warn => {
                    for line in self.taffy_tree_violations() {
                        eprintln!("TREECHECK {line}");
                    }
                    for line in self.dom_tree_violations() {
                        eprintln!("TREECHECK {line}");
                    }
                    for line in self.tree.layout_tree_violations() {
                        eprintln!("TREECHECK {line}");
                    }
                    for line in self.taffy_style_violations() {
                        eprintln!("TREECHECK {line}");
                    }
                }
                TreeCheckMode::Fail => {
                    let verdict = self.tree_check_verdict();
                    assert!(
                        verdict.fatal.is_empty(),
                        "RINCH_TREE_CHECK: resolve_layout left {} layout-tree \
                         violation(s):\n  {}\n\nThese are invariant failures, not \
                         test expectations — a box no compute pass can reach, a \
                         double-claimed Taffy edge, an element that generates no \
                         box while carrying one, or a DOM/box-tree disagreement. \
                         Nothing is waived (see RinchDocument::tree_check_verdict). \
                         RINCH_TREE_CHECK=warn downgrades this to a print.",
                        verdict.fatal.len(),
                        verdict.fatal.join("\n  "),
                    );
                }
            }
        }
    }
}

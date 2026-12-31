//! The layout pass: resolving styles and layout after signal changes, and the
//! work that follows a layout (bounds signals, scroll clamps, image errors,
//! queued `scroll_into_view` requests, editor overlays).

use super::*;

/// How many extra layouts one frame gives bounds-signal subscribers' writes
/// (`RinchApp::settle_bounds_writes`).
pub(super) const BOUNDS_SETTLE_PASSES: usize = 3;

impl RinchApp {
    // ── Layout / repaint ─────────────────────────────────────────────────

    /// Run the post-layout overlay pass for mounted editors (from an input handler,
    /// where a selection-only change doesn't dirty the document) and, if any overlay
    /// moved, schedule a repaint. A dirty-region repaint, not a full one: the
    /// overlays' style writes dirty them, the next resolve lays them out, and
    /// `prev_layout` still names the box each was last *painted* in however many
    /// resolves land first (`NodeTree::consume_paint_dirty`), so the region clears
    /// the old caret as well as drawing the new one. This used to throw the whole
    /// previous frame away on every keystroke, because the layout pass overwrote
    /// that old rect.
    ///
    /// A caret that owes a scroll (a local edit or selection move — the handle's
    /// `ScrollGate`) also queues a `scroll_into_view` on itself. It is
    /// deliberately **not** applied here: this runs straight out of an input
    /// handler, so the caret overlay's style has just been rewritten and its
    /// layout is stale — measuring it now would scroll to where the caret *was*.
    /// The repaint this schedules resolves layout and drains the queue one frame
    /// later, with the caret's real box.
    #[cfg(feature = "windowing")]
    pub(crate) fn refresh_editor_overlays(&mut self) {
        // The editor's selection may have become a range again.
        self.yield_node_view_selection();
        if crate::editor::update_all_carets(Some(self.doc_key()), self.focused_editor_id()) {
            self.scene_dirty = true;
        }
    }

    /// Re-resolve layout after signal changes. Returns `true` if a redraw
    /// is needed.
    pub fn resolve_and_repaint(&mut self, viewport_width: f32, viewport_height: f32) -> bool {
        self.drag_layout_owed = false;
        // Fonts installed since the scan (#2486): rebuilt before anything
        // resolves, so this frame lays out with them.
        let fonts_adopted = self.adopt_refreshed_system_fonts();
        // The reduced-motion preference changed (#2209): this sets the
        // document's styles dirty, so the frame does not short-circuit.
        self.adopt_reduced_motion();
        // The colour scheme changed (#3277): the same, for the Device's
        // `prefers-color-scheme`, and an owned theme that follows it.
        self.adopt_color_scheme();
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let doc = &doc;
        // Whether a change of the document is in this layout, for a
        // content-sized one's guard (#2552). Nothing outside the mode.
        self.note_content_sized_layout();

        // A `value` write to the focused input from outside any keystroke — a
        // click handler, a menu, a timer — is adopted here (issue #238); a
        // string compare when nothing was written.
        self.adopt_focused_input_value_from_dom();
        // Fields that left the document, or stopped (or started again) being
        // spellchecked (#2862); nothing when no field was ever checked.
        self.spell_frame();

        // A programmatic `selected`/`value` write made while a native
        // `<select>`'s popup is open moves the highlight to match (issue
        // #757's "vice versa") — a no-op when no popup is open or nothing
        // moved the resolved selection since the popup opened.
        self.sync_open_select_highlight_from_dom();

        // Check if theme CSS has changed (e.g. primary color or dark mode toggled)
        #[allow(unused_assignments, unused_mut)]
        let mut theme_changed = false;
        #[cfg(feature = "theme")]
        {
            let key = self.theme_key();
            theme_changed = self.theme_change_owed();

            if theme_changed {
                self.last_theme_key = Some(key);
                if let Some(theme) = self.effective_theme().filter(|t| !t.is_empty()) {
                    let mut d = doc.borrow_mut();
                    d.update_theme_variables(&theme.head);
                    // The same sheets keep the installed ones, parsed once:
                    // they read the theme through its custom properties.
                    d.set_component_sheets(theme.components);
                    d.recompute_all_styles_full();
                }
                // Force full repaint — recompute_all_styles_full() updates computed
                // styles but doesn't populate paint_dirty_nodes, so the software
                // renderer's dirty region optimization would skip most of the screen.
                #[cfg(damage_frames)]
                self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Theme);
            }
        }

        // New-editor block virtualization (design A3, phase 1) — run BEFORE the
        // short-circuit. Creating a window (or moving the materialized range) sets
        // the document's style/layout dirty flags, so this frame won't short-circuit
        // and the resolve below applies the collapse. A selection-only first
        // interaction otherwise never triggers the initial collapse.
        #[cfg(feature = "windowing")]
        {
            let focused = self.focused_editor_id();
            let mut d = doc.borrow_mut();
            crate::editor::virtualization_pre_layout(&mut d, focused);
        }

        // Short-circuit when nothing needs resolving — avoids redundant tree walks
        // when a ReRender event arrives after the drag handler already resolved.
        //
        // Some work needs resolving with no node dirty, and the test below
        // names each: a theme change, a refreshed system-font scan (#2486,
        // which leaves only `layout_dirty`), an owed editor overlay pass, a queued
        // `scroll_into_view` / `scroll_to_fraction` (`has_owed_scroll`,
        // drained by `apply_scroll_into_view` below — #1145), and a finished
        // image decode: the decoding thread cannot know which nodes carry that
        // `src`, so it queues the result and leaves the matching to
        // `resolve_layout`'s `drain_pending_images`. Returning early here means
        // that drain never happens, and an `<img>` loaded into an otherwise
        // idle screen keeps the 0x0 intrinsic size it was created with — laid
        // out as nothing and painted as nothing. Found while showing a
        // rasterised PDF page from local storage, where the app is completely
        // still between the tap that starts the import and the picture that is
        // supposed to appear.
        {
            let d = doc.borrow();
            if d.tree.invalidation.dirty_nodes.is_empty()
                && !d.tree.invalidation.styles_dirty
                && !theme_changed
                && !fonts_adopted
                && !rinch_dom::image_cache::has_pending(d.doc_key())
                && d.tree.images.pending_img_errors.is_empty()
                && !self.has_owed_editor_overlay_pass()
                && !Self::has_owed_scroll(&d)
                && !d.tree.has_deferred_minify()
            {
                return false;
            }
        }

        // Resolve layout
        {
            let mut d = doc.borrow_mut();
            // Pictures the last paint could not afford to filter (#2456) are
            // this frame's damage, as a DOM write before it would be.
            d.tree.drain_deferred_minify();
            d.clear_dirty_nodes();
            d.resolve_layout(viewport_width, viewport_height);
        }

        self.after_layout(doc, viewport_width, viewport_height);

        // Refresh element-bounds signals against the freshly-computed layout,
        // and lay out again what their subscribers wrote.
        self.refresh_bounds_signals();
        self.settle_bounds_writes(viewport_width, viewport_height);
        // A read-only selection follows text that changed under it.
        self.refresh_text_selection();

        self.scene_dirty = true;

        true
    }

    /// What follows a layout in a frame, before the bounds are published:
    /// owed scrolls, the editor's virtualization and overlay passes (which may
    /// lay out again), and the scroll events for offsets the layout clamped.
    /// Shared by the frame's layout and every [`Self::settle_bounds_writes`]
    /// pass, so a layout a bounds subscriber caused leaves no caret, selection
    /// or margin anchor measured against the one before it.
    #[cfg_attr(not(feature = "windowing"), allow(unused_variables))]
    pub(super) fn after_layout(
        &mut self,
        doc: &Rc<RefCell<RinchDocument>>,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        // Apply deferred scroll-into-view now that layout is fresh
        self.apply_scroll_into_view();
        // …and the smooth scrolls that waited for it.
        self.start_smooth_scroll_requests(doc);

        // New-editor block virtualization (design A3, phase 2): cache measured
        // heights and re-verify the materialized range with fresh positions, re
        // laying out once if a big scroll jump changed it. Before the caret pass so
        // the caret reads post-virtualization geometry.
        #[cfg(feature = "windowing")]
        {
            let focused = self.focused_editor_id();
            let mut d = doc.borrow_mut();
            crate::editor::virtualization_post_layout(
                &mut d,
                focused,
                viewport_width,
                viewport_height,
            );
        }

        // New-editor phase 2 (design A3): render each mounted editor's caret from
        // its selection now that layout geometry is fresh. If an overlay (caret /
        // selection / node-outline) actually moved, re-resolve so its new
        // transform is in its computed style. The overlays are placed by a
        // `transform` (#906), so for a pure move this resolve cascades them and
        // skips Taffy (`layout_skipped_paint_only`); only a changed overlay
        // *size* (a selection rect's width, a caret on a taller line) reaches
        // layout. The dirty region then covers the overlay's old
        // rect as well as its new one: this second resolve does not overwrite
        // `prev_layout`, which only the consuming paint advances
        // (`NodeTree::consume_paint_dirty`). It used to, and every keystroke
        // repainted the whole window to hide the ghost that left.
        // An editor's selection the app changed is a range again, maybe.
        #[cfg(feature = "windowing")]
        self.yield_node_view_selection();
        #[cfg(feature = "windowing")]
        if crate::editor::update_all_carets(Some(self.doc_key()), self.focused_editor_id()) {
            {
                let mut d = doc.borrow_mut();
                d.clear_dirty_nodes();
                d.resolve_layout(viewport_width, viewport_height);
            }
            // A caret that owes a scroll — after a local edit or selection move;
            // `EditorHandle::update_caret` decides, and queues a
            // `scroll_into_view` on the caret overlay. The drain at the top of
            // this frame ran *before* the caret pass, so without this the request
            // would sit in the queue until some later relayout happened to come
            // along. The re-resolve just above is what makes it safe to apply here:
            // the caret's box is current, which is exactly what
            // `apply_scroll_into_view` measures.
            self.apply_scroll_into_view();
            self.scene_dirty = true;
        }

        // Dispatch deferred scroll events for offsets the layout clamped, now
        // that the last resolve of the frame has run (#144).
        self.dispatch_scroll_clamp_events();
        // The `error` events of pictures that failed to load (#2202/#2203).
        self.dispatch_img_error_events();
    }

    /// Lay out again what bounds-signal subscribers wrote, in the frame that
    /// woke them (issue #1764), at most [`BOUNDS_SETTLE_PASSES`] times.
    ///
    /// A subscriber measures the layout that just finished and writes from
    /// it — a dropdown placed back inside the viewport, a spacer sized to a
    /// row (#529). Without this its write waited for the next frame, and the
    /// frame being painted showed the old geometry: a dropdown past the
    /// window's edge for one frame, a spacer at its estimate. Each pass
    /// publishes the bounds again, so a subscriber reading its own write's
    /// result settles here too; one that never settles is cut off by the cap
    /// and continues next frame, as it did before.
    pub(super) fn settle_bounds_writes(&mut self, viewport_width: f32, viewport_height: f32) {
        for _ in 0..BOUNDS_SETTLE_PASSES {
            let Some(doc) = self.doc.clone() else { return };
            {
                let mut d = doc.borrow_mut();
                if d.tree.invalidation.dirty_nodes.is_empty()
                    && !d.tree.invalidation.styles_dirty
                    && !d.layout_pending()
                {
                    return;
                }
                d.clear_dirty_nodes();
                d.resolve_layout(viewport_width, viewport_height);
            }
            self.after_layout(&doc, viewport_width, viewport_height);
            self.refresh_bounds_signals();
        }
        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            if !d.tree.invalidation.dirty_nodes.is_empty()
                || d.tree.invalidation.styles_dirty
                || d.layout_pending()
            {
                tracing::debug!(
                    "bounds subscribers still writing after {BOUNDS_SETTLE_PASSES} settle \
                     passes; the rest is laid out next frame"
                );
            }
        }
    }

    /// Refresh element-bounds signals against the freshly-computed layout,
    /// the scroll-size signals (#3675), the direction signals (#3735), and
    /// the document's viewport signals with the size it was laid out at
    /// (#3662).
    ///
    /// Measures every registered node **while holding the document borrow**,
    /// then releases it before publishing. Subscribers (e.g. timeline-style
    /// widgets reading a strip's measured width) re-run synchronously inside
    /// `update_bounds_signals`, and a reactive `style:` closure — the idiom
    /// [`NodeHandle::bounds_signal`]'s own docs recommend — takes
    /// `doc.borrow_mut()` to patch the attribute. Publishing under the read
    /// borrow made that a `BorrowMutError` (#141).
    ///
    /// Called from `resolve_and_repaint` and from `resize_layout` — the resize
    /// path drains the dirty set, so the subsequent paint skips
    /// `resolve_and_repaint` and this is the only refresh a pure resize gets
    /// (#145).
    pub(super) fn refresh_bounds_signals(&self) {
        let Some(doc) = &self.doc else { return };

        // Phase 1: measure under the read borrow.
        let (doc_key, measured, client_sizes, scroll_sizes, directions, viewport) = {
            let d = doc.borrow();
            let doc_key = d.doc_key();
            // The viewport this layout used, for `NodeHandle::viewport_signal`
            // (#3662): a resize that moves no watched box still reaches it.
            let viewport = rinch_core::dom::DomLayout::viewport_size(&*d);
            let measured: std::collections::HashMap<u64, (f32, f32, f32, f32)> =
                rinch_core::reactive::registered_bounds_nodes(doc_key)
                    .into_iter()
                    .filter_map(|node_id| {
                        d.tree.nodes.get(node_id)?;
                        // The box the node is *painted* in — the same rect
                        // `ClickContext::element_x` carries, which is the
                        // promise `NodeHandle::bounds_signal`'s own docs make
                        // (#203).
                        Some((node_id, painted_element_box(&d.tree, node_id)))
                    })
                    .collect();
            // `NodeHandle::client_size_signal` (#4021): the room inside a box
            // that kept its size.
            let client_sizes: std::collections::HashMap<u64, (f32, f32)> =
                rinch_core::reactive::registered_client_size_nodes(doc_key)
                    .into_iter()
                    .filter_map(|node_id| {
                        d.tree.nodes.get(node_id)?;
                        let id = rinch_core::dom::NodeId(node_id);
                        let w = rinch_core::dom::DomScroll::client_width(&*d, id);
                        let h = rinch_core::dom::DomScroll::client_height(&*d, id);
                        Some((node_id, (w as f32, h as f32)))
                    })
                    .collect();
            // `NodeHandle::scroll_size_signal` (#3675): content that changed
            // extent inside a box that kept its size.
            let scroll_sizes: std::collections::HashMap<u64, (f32, f32)> =
                rinch_core::reactive::registered_scroll_size_nodes(doc_key)
                    .into_iter()
                    .filter_map(|node_id| {
                        d.tree.nodes.get(node_id)?;
                        let id = rinch_core::dom::NodeId(node_id);
                        let w = rinch_core::dom::DomScroll::scroll_width(&*d, id);
                        let h = rinch_core::dom::DomScroll::scroll_height(&*d, id);
                        Some((node_id, (w as f32, h as f32)))
                    })
                    .collect();
            // `NodeHandle::computed_rtl_signal` (#3735): a style change that
            // flipped `direction` without moving a box.
            let directions: std::collections::HashMap<u64, bool> =
                rinch_core::reactive::registered_direction_nodes(doc_key)
                    .into_iter()
                    .filter_map(|node_id| {
                        let rtl = rinch_core::dom::DomLayout::computed_rtl(&*d, node_id)?;
                        Some((node_id, rtl))
                    })
                    .collect();
            (
                doc_key,
                measured,
                client_sizes,
                scroll_sizes,
                directions,
                viewport,
            )
        };

        // Phase 2: publish with no document borrow held, so a woken effect is
        // free to mutate the DOM.
        rinch_core::reactive::update_bounds_signals(doc_key, |node_id| {
            measured.get(&node_id).copied()
        });
        rinch_core::reactive::update_client_size_signals(doc_key, |node_id| {
            client_sizes.get(&node_id).copied()
        });
        rinch_core::reactive::update_scroll_size_signals(doc_key, |node_id| {
            scroll_sizes.get(&node_id).copied()
        });
        rinch_core::reactive::update_direction_signals(doc_key, |node_id| {
            directions.get(&node_id).copied()
        });
        if let Some(size) = viewport {
            rinch_core::reactive::update_viewport_signals(doc_key, size);
        }
    }

    /// Dispatch deferred scroll events for offsets the layout engine clamped.
    ///
    /// `resolve_layout` clamps a scroll container's offset when its content
    /// shrinks or its viewport grows (#144). The clamp runs while this app
    /// holds the document borrow, so the engine queues the (node, offset)
    /// pairs; this drains them once the borrow is released and fires the same
    /// `data-onscroll` handlers input-driven scrolling does.
    ///
    /// Every programmatic scroll that moved a box is queued the same way
    /// (`NodeTree::queue_scroll_event`): a `set_scroll_top`/`scroll_to`
    /// write, a scroll into view, a caret reveal. A browser fires `scroll`
    /// whatever moved the box, and a list that draws only the rows in view
    /// keeps its window on that event.
    ///
    /// Each event carries where the box is **now**, on both axes, as
    /// [`Self::scroll_event_for`] reads it for a gesture: a browser's
    /// handler reads `scrollTop` when it runs, and a write made after the one
    /// that queued the event (a later wheel step in the same frame) is what
    /// the handler must see. A handler that scrolls again queues its own
    /// event, which the next drain fires; this one does not loop.
    ///
    /// The scroll snap events queued since the last drain go with them, in
    /// Chrome's order (#3694): every `onscrollsnapchanging` first, then the
    /// `onscroll`s, then every `onscrollsnapchange`.
    pub(super) fn dispatch_scroll_clamp_events(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let (clamps, snaps) = {
            let mut d = doc.borrow_mut();
            (d.drain_scroll_clamps(), d.drain_snap_events())
        };
        if clamps.is_empty() && snaps.is_empty() {
            return;
        }
        let (changing, change) = Self::snap_event_handlers(&doc.borrow(), snaps);
        Self::fire_snap_events(changing);
        // Resolve handler ids under a read borrow, then drop it before
        // dispatching — handlers are user code and may call back into the
        // document.
        let mut to_fire: Vec<(usize, rinch_core::events::ScrollEvent)> = Vec::new();
        {
            let d = doc.borrow();
            for (node, _) in clamps {
                if let Some(handler_id) = d
                    .tree
                    .nodes
                    .get(node.0)
                    .and_then(|n| n.attributes().get("data-onscroll"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    to_fire.push((handler_id, Self::scroll_event_for(&d.tree, node.0)));
                }
            }
        }
        for (handler_id, event) in to_fire {
            use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
            dispatch_scroll_event(EventHandlerId(handler_id), event);
        }
        Self::fire_snap_events(change);
    }

    /// Fire `onerror` (`data-onerror`) on each `<img>` whose picture failed
    /// to load since the last call: the browser's `error` event (#2202,
    /// #2203). The failure is learnt during layout (a load's answer is drained
    /// there, and a malformed `data:` URL fails as its `src` is written), so
    /// the handlers run here, after it, with no borrow of the document held:
    /// they are app code and usually write to the document (a fallback
    /// picture, initials in its place), which the bounds settle pass that
    /// follows lays out in this same frame.
    pub(super) fn dispatch_img_error_events(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let failed = doc.borrow_mut().drain_img_errors();
        if failed.is_empty() {
            return;
        }
        let to_fire: Vec<usize> = {
            let d = doc.borrow();
            failed
                .iter()
                .filter_map(|node| {
                    d.tree
                        .nodes
                        .get(node.0)
                        .and_then(|n| n.attributes().get("data-onerror"))
                        .and_then(|s| s.parse::<usize>().ok())
                })
                .collect()
        };
        let _dispatching = rinch_core::push_dispatching_doc(self.doc_key());
        for handler_id in to_fire {
            rinch_core::events::dispatch_event(rinch_core::events::EventHandlerId(handler_id));
        }
    }

    /// The [`ScrollEvent`](rinch_core::events::ScrollEvent) describing where a
    /// container currently sits.
    ///
    /// Read off the node *after* every axis of a gesture has been applied, so a
    /// diagonal wheel's single event carries both new offsets rather than one
    /// new and one stale (#177).
    pub(crate) fn scroll_event_for(
        tree: &rinch_dom::NodeTree,
        node_id: u64,
    ) -> rinch_core::events::ScrollEvent {
        let (left, top) = tree.get(node_id).map_or((0.0, 0.0), |n| n.scroll_offset);
        rinch_core::events::ScrollEvent::new(top, left)
    }

    /// Apply deferred scroll-into-view requests.
    ///
    /// Must be called AFTER `resolve_layout` so node positions are valid.
    /// Each request moves every scroller the target is in, innermost first and
    /// the page last, on both axes — the browser's `scrollIntoView` (#842; see
    /// `scroll_into_view.rs`).
    pub(super) fn apply_scroll_into_view(&mut self) {
        if self.hold_scroll_requests {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let (nearest, placed) = {
            let mut d = doc.borrow_mut();
            (
                d.drain_scroll_into_view_requests(),
                d.drain_scroll_to_fraction_requests(),
            )
        };
        if nearest.is_empty() && placed.is_empty() {
            return;
        }
        // The "nearest" requests first, then the placed ones
        // (`NodeHandle::scroll_to_fraction`): a placement asked for in the same
        // frame as a caret's scroll is where the view ends up.
        let requests = nearest
            .into_iter()
            .map(|n| (n, None))
            .chain(placed.into_iter().map(|(n, f, m)| (n, Some((f, m)))));

        for (target, placement) in requests {
            let mut d = doc.borrow_mut();
            if scroll_into_view::reveal(&mut d, target.0, placement) {
                self.scene_dirty = true;
            }
        }
    }

    /// Resize the document layout.
    pub fn resize_layout(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        let Some(doc) = self.doc.clone() else { return };
        // A layout too: a content-sized document's guard reads its cause
        // (#2552), as `resolve_and_repaint` does.
        self.note_content_sized_layout();
        {
            let mut d = doc.borrow_mut();
            d.resolve_layout(width as f32, height as f32);
            d.clear_dirty_nodes();
        }
        self.scene_dirty = true;
        // Layout at the new size may have clamped scroll offsets — notify (#144).
        self.dispatch_scroll_clamp_events();
        // The drain above emptied the dirty set, so the subsequent paint skips
        // `resolve_and_repaint`; without this a pure resize leaves bounds
        // signals reporting the pre-resize geometry (#145).
        self.refresh_bounds_signals();
        self.settle_bounds_writes(width as f32, height as f32);
    }
}

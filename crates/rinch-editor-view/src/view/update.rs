//! Building the view, syncing its decorations, the [`EditorView`] seam's two
//! passes, and the view's accessors for the host.

use super::*;

impl RinchDomEditorView {
    /// Build a view over `state`, rendering its document into `container` (the host
    /// element standing in for the `doc` node). `container` is owned by the caller
    /// and never replaced.
    pub fn new(container: NodeHandle, doc: DocRef, state: &EditorState) -> RinchDomEditorView {
        Self::with_node_views(container, doc, state, Rc::default())
    }

    /// [`Self::new`] for an editor whose node views are `node_views`: a node a
    /// registered spec draws gets a slot, and its view is mounted by the work
    /// [`Self::take_node_view_work`] hands back.
    pub(crate) fn with_node_views(
        container: NodeHandle,
        doc: DocRef,
        state: &EditorState,
        node_views: Rc<Registry>,
    ) -> RinchDomEditorView {
        // Ship the default editor stylesheet (light + dark) so the editor looks
        // polished out of the box — injected once per document.
        crate::styles::ensure_default_styles(&doc);
        container.set_attribute("data-pm-type", state.doc.type_name());
        // `position: relative` + `z-index: 0` (the containing block + stacking
        // context the caret/selection overlays need) live in the default stylesheet
        // on `[data-pm-editor]`, NOT as inline styles here — otherwise a consumer's
        // `style:` prop on the `Editor {}` component would replace the container's
        // inline `style` attribute and silently break overlay positioning. The
        // selection rects (`z-index: -1`) then paint *behind* the in-flow text and
        // the caret (`z-index: 1`) in front.
        let mut children = Vec::with_capacity(state.doc.child_count());
        let mut node_view_work = Vec::new();
        let mut slots = Vec::new();
        // A schema whose top node is itself a textblock (`doc: text*`): its
        // runs are placed in their mark wrappers, as any textblock's (#1833).
        let inline_root = state.doc.is_textblock();
        let mut cx = Cx {
            doc: &doc,
            views: (!node_views.is_empty()).then_some(&*node_views),
            kept: &[],
            mapping: None,
            work: &mut node_view_work,
            slots: &mut slots,
        };
        for i in 0..state.doc.child_count() {
            if let Some(child) = ViewDesc::build(state.doc.child(i), &mut cx) {
                if !inline_root {
                    container.append_child(&child.dom);
                }
                children.push(child);
            }
        }
        let has_view = children.iter().any(|c| c.has_view);
        let mut root = ViewDesc {
            slot: None,
            has_view,
            node: state.doc.clone(),
            wraps: Vec::new(),
            inline_wrappers: Vec::new(),
            deferred: Vec::new(),
            dom: container,
            children,
            is_text: false,
            decos: Vec::new(),
            segments: Vec::new(),
            has_deco: false,
            host_decos: HostDecos::default(),
            has_node_deco: false,
            trailing_break: None,
            grid_placement: None,
        };
        if inline_root {
            root.regroup_inline(&mut cx);
        }
        let flat = doc
            .upgrade()
            .and_then(|d| d.try_borrow().ok().map(|d| FlatWidths::of(&*d)))
            .unwrap_or(FlatWidths::UTF8);
        let mut view = RinchDomEditorView {
            flat,
            doc,
            root,
            placeholder: None,
            placeholder_text: Rc::from(""),
            caret: None,
            last_caret: None,
            blink_shown: None,
            selection_rects: Vec::new(),
            last_selection: None,
            selection_hosts: Vec::new(),
            selection_doc_changed: false,
            node_outline: None,
            last_node_outline: None,
            cell_anchor_rect: None,
            caret_affinity: CaretAffinity::Downstream,
            preedit_node: None,
            preedit_text: None,
            preedit: None,
            last_preedit: None,
            decorations: DecorationSet::empty(),
            inline: Vec::new(),
            node_decos: Vec::new(),
            overlay_dirty: false,
            host_paints_text: false,
            reveal_probes: Vec::new(),
            drop_caret: None,
            last_drop_caret: None,
            node_views,
            node_view_work,
            slots,
            selected_slot: None,
            kept: Vec::new(),
            remote_mapping: None,
            node_views_off: false,
            view_boxes: Vec::new(),
        };
        view.sync_decorations(state);
        view.sync_selected_slot(state);
        view
    }

    /// Diff `state`'s decorations against the projected set and patch what they
    /// render to — independent of the document diff (design A4): the placeholder
    /// overlay for widgets, the wrapper spans over decorated text runs for
    /// inline decorations, and the classes and attributes on
    /// node hosts for node decorations.
    /// Whether the decoration set changed.
    fn sync_decorations(&mut self, state: &EditorState) -> bool {
        let next = state.decorations();
        let changed = next != self.decorations;
        if changed {
            self.sync_widget_decorations(&next);
            self.inline = inline_decos(&next);
            self.node_decos = node_decos(&next);
            self.decorations = next;
        }
        // Inline decorations are re-applied whenever any are present *or* any were
        // last time, even when the set itself compares equal. The document diff
        // runs first and may have rebuilt a decorated run — a fresh text node
        // carries no segments — so "the decorations did not change" does not imply
        // "what projects them is still there". The `has_deco` prune and the sorted
        // cursor keep that re-check to one test per top-level block plus one per
        // decoration it reaches (#848), and an unchanged run writes nothing.
        if !self.inline.is_empty() || self.root.has_deco {
            self.root.has_deco = sync_inline_decos(&mut self.root, &self.inline, 0, &self.doc);
        }
        // Node decorations likewise: the diff may have built, retagged or
        // re-used a host since they were last put on.
        if !self.node_decos.is_empty() || self.root.has_node_deco {
            let mut wrote = false;
            self.root.has_node_deco =
                sync_node_decos(&mut self.root, &self.node_decos, 0, &mut wrote);
            if wrote {
                // A class or a style can move any box with no change to the document or
                // the selection: the highlight is drawn again, and the pass
                // that places it and the caret is owed.
                self.last_selection = None;
                crate::registry::owe_overlay_pass(self.doc_key());
            }
        }
        changed
    }

    /// Diff `state`'s decorations again with no transaction (#2210): a
    /// plugin's decorations changed by themselves — the placeholder's text.
    pub(crate) fn refresh_decorations(&mut self, state: &EditorState) {
        self.sync_decorations(state);
    }

    /// The widget half of [`Self::sync_decorations`]: today the empty-editor
    /// placeholder (design A8).
    fn sync_widget_decorations(&mut self, next: &DecorationSet) {
        let placeholder_text = next.iter().find_map(|d| d.as_placeholder());
        match (placeholder_text, self.placeholder.is_some()) {
            (Some(text), true) if *text != *self.placeholder_text => {
                // The text changed (`EditorHandle::set_placeholder`, #2210):
                // a fresh overlay in the old one's place.
                if let Some(old) = self.placeholder.take() {
                    old.discard();
                }
                self.sync_widget_decorations(next);
            }
            (Some(text), false) => {
                self.placeholder_text = text.into();
                if let Some(node) = create_element(&self.doc, "div") {
                    node.set_attribute(PLACEHOLDER_ATTR, "true");
                    node.set_attribute("class", "rinch-editor-placeholder");
                    if let Some(t) = create_text(&self.doc, text) {
                        node.append_child(&t);
                    }
                    // Before the (empty) first block it overlays; with no
                    // block, still the root's first node, ahead of the caret
                    // and the other overlays (`ViewDesc::block_end_anchor`).
                    let first = self.root.first_child_dom().cloned();
                    match first.or_else(|| self.root.dom.children().into_iter().next()) {
                        Some(first) => self.root.dom.insert_before(&node, &first),
                        None => self.root.dom.append_child(&node),
                    }
                    self.placeholder = Some(node);
                }
            }
            (None, true) => {
                if let Some(node) = self.placeholder.take() {
                    // `take`n, so the handle is gone: discard (issue #719). The
                    // arm above builds a fresh placeholder when one is needed.
                    node.discard();
                }
            }
            // (Some, true) with the same text: the placeholder stays.
            // (None, false): nothing to do.
            _ => {}
        }
    }
}

impl EditorView for RinchDomEditorView {
    fn update_dom(&mut self, prev: &EditorState, next: &EditorState) -> Vec<ViewRequest> {
        // Phase 1 (before layout): diff the document and patch the host. The root's
        // host element is fixed, so only its children reconcile.
        //
        // A changed document can replace the host a held selection's wash is
        // owned by (`setCodeBlock` over a selection keeps the selection and
        // swaps the `p` for a `pre`): the wash is checked after layout and
        // drawn again if its hosts changed (review of #2670).
        if prev.doc != next.doc {
            self.selection_doc_changed = true;
        }
        let kept = std::mem::take(&mut self.kept);
        let mapping = self.remote_mapping.take();
        let registry = self.node_views.clone();
        {
            let mut cx = Cx {
                doc: &self.doc,
                views: (!self.node_views_off && !registry.is_empty()).then_some(&*registry),
                kept: &kept,
                mapping: mapping.as_ref(),
                work: &mut self.node_view_work,
                slots: &mut self.slots,
            };
            let regroup = self.root.diff_children(&next.doc, &mut cx, 0, 0);
            self.root.node = next.doc.clone();
            // A textblock root (`doc: text*`) places its runs as any
            // textblock does (#1833).
            if regroup && next.doc.is_textblock() {
                self.root.regroup_inline(&mut cx);
            }
        }
        self.root.has_view = self.root.children.iter().any(|c| c.has_view);
        self.root.node = next.doc.clone();
        if self.slots.iter().any(|s| s.is_removed()) {
            self.slots.retain(|s| !s.is_removed());
        }
        self.sync_selected_slot(next);
        // Decoration diff, independent of the document diff (A4).
        let decorations_changed = self.sync_decorations(next);
        // A highlight the host paints on the text holds DOM ranges, which a
        // rebuilt run collapses while the selection stays (#2667): a mark
        // toggled over it (a document change), or an inline decoration (a
        // spellcheck result, a find highlight) applied with no document
        // change at all. On such a host a range selection is then drawn
        // again, and the pass that draws it is owed (an update alone owes
        // none on the web); the host keeps a range whose bounds did not
        // move. Only then: drawing it after every update doubled the web's
        // work per press (the Firefox timeout of batch #2675).
        if self.host_paints_text
            && !next.selection.is_empty()
            && (decorations_changed || !prev.doc.same_ref(&next.doc))
        {
            self.last_selection = None;
            crate::registry::owe_overlay_pass(self.doc_key());
        }
        Vec::new()
    }

    fn update_caret(&mut self, next: &EditorState) -> Vec<ViewRequest> {
        // A node view that grew or shrank moved everything below it: the
        // selection highlight is keyed by position, so it is drawn again.
        if self.node_view_hosts_moved() {
            self.last_selection = None;
        }
        // Phase 2 (after layout): render the selection from `next.selection`.
        //
        // Every request below is emitted only when the selection overlay actually
        // *moved* — the `position_*` helpers early-return on an unchanged geometry
        // key, so "did it move" is exactly what they report. That is a hint, not
        // the scroll decision: an overlay also moves under a resize or a remote
        // edit, which must not scroll. `EditorHandle::update_caret` decides from
        // what changed the state (its `ScrollGate`).
        //
        // A node selection (a selected image / horizontal rule) outlines the node
        // and shows neither a text highlight nor a caret (design §6 node-views).
        if let rinch_editor_core::Selection::Node(_) = &next.selection {
            self.clear_selection_rects();
            self.hide_caret();
            self.hide_preedit();
            self.cell_anchor_rect = None;
            return scroll_if(self.render_node_selection(next));
        }
        // A cell selection (a rectangle of table cells) washes each selected cell
        // and shows neither a caret nor a node outline.
        if let rinch_editor_core::Selection::Cell(_) = &next.selection {
            self.clear_node_selection();
            self.hide_caret();
            self.hide_preedit();
            return scroll_if(self.render_cell_selection(next));
        }
        self.clear_node_selection();
        self.cell_anchor_rect = None;
        // Otherwise: the text selection highlight (for a range) and the caret (at a
        // collapsed cursor).
        self.render_selection(next);
        // No caret while a range is selected — the highlight conveys the head, a
        // caret blinking over a highlight reads as noise, and with no caret the
        // blink loop idles (`set_caret_blink` reports "nothing to blink").
        if !next.selection.is_empty() {
            self.hide_caret();
            self.hide_preedit();
            return Vec::new();
        }
        let Some((block, flat_byte)) = self.caret_target(&next.doc, next.selection.head()) else {
            self.hide_caret();
            self.hide_preedit();
            return Vec::new();
        };
        let Some(doc) = self.doc.upgrade() else {
            return Vec::new();
        };
        let block_id = block.node_id().0;
        // Query the caret geometry (local to the textblock's border box), then
        // translate into the container's coordinate space. An *empty* textblock has
        // no Parley layout, so `query_caret_position` returns `None` there — fall
        // back to the block's content origin with a sensible line height, so the
        // caret is still visible on a blank line.
        // The composing block's font, so the preedit overlay (a container child that
        // would otherwise inherit only the container's default font) matches the text
        // it composes into — a 32px heading vs. 16px body. Queried only while composing.
        let mut preedit_font = None;
        let geometry = {
            let d = doc.borrow();
            if self.preedit.is_some() {
                preedit_font = d.node_font(block_id);
            }
            self.caret_geometry(
                &*d,
                &next.doc,
                next.selection.head(),
                block_id,
                flat_byte,
                self.caret_affinity,
                next.stored_marks.as_deref(),
                // The composition overlay too: it holds the block's font at
                // that box's height, so the caret does not jump to the line
                // while composing.
                true,
            )
            .map(|(x, y, height)| (x, self.keep_caret_in_block(&*d, block_id, x), y, height))
        };
        match geometry {
            Some((x, caret_x, y, height)) => {
                // While composing, the preedit overlay stands in for the caret at
                // the cursor — show it and hide the blinking caret. Otherwise place
                // the caret as usual.
                if let Some(text) = self.preedit.clone() {
                    self.position_preedit(x, y, height, &text, preedit_font.as_ref());
                    self.hide_caret();
                    Vec::new()
                } else {
                    self.hide_preedit();
                    scroll_if(self.position_caret(caret_x, y, height))
                }
            }
            None => {
                self.hide_preedit();
                self.hide_caret();
                Vec::new()
            }
        }
    }
}

/// `[ScrollSelectionIntoView]` when the selection overlay moved, else nothing —
/// the "overlay moved" hint every arm of [`RinchDomEditorView::update_caret`] returns
/// through.
fn scroll_if(moved: bool) -> Vec<ViewRequest> {
    if moved {
        vec![ViewRequest::ScrollSelectionIntoView]
    } else {
        Vec::new()
    }
}

impl RinchDomEditorView {
    /// The host id of the editor container (the `doc` node's element).
    pub(crate) fn container_id(&self) -> u64 {
        self.root.dom.node_id().0
    }

    /// The host document's [`doc_key`](rinch_core::dom::DomTree::doc_key),
    /// or 0 if the document is gone. Scopes the blink target — container ids
    /// collide across documents on one thread (issue #134).
    pub(crate) fn doc_key(&self) -> u64 {
        self.doc
            .upgrade()
            .map(|d| d.borrow().doc_key())
            .unwrap_or(0)
    }

    /// Switch the editor's color scheme by setting `data-pm-theme` on the container,
    /// which the default stylesheet's dark rules key off of (see
    /// [`styles`](crate::styles)).
    pub(crate) fn set_dark_mode(&self, dark: bool) {
        self.root
            .dom
            .set_attribute("data-pm-theme", if dark { "dark" } else { "light" });
    }

    /// Mark the container read-only (`data-pm-readonly="true"`) or clear the mark.
    /// The attribute is a styling hook and nothing more — the default stylesheet
    /// hides the placeholder under it — and refusing edits is
    /// [`EditorHandle::set_read_only`](crate::EditorHandle::set_read_only)'s job,
    /// done on the model. Present-or-absent rather than `"true"`/`"false"`, like
    /// `readonly` on an `<input>`, so `[data-pm-readonly]` is the whole selector.
    pub(crate) fn set_read_only(&self, read_only: bool) {
        if read_only {
            self.root.dom.set_attribute("data-pm-readonly", "true");
        } else {
            self.root.dom.remove_attribute("data-pm-readonly");
        }
    }

    /// A handle on host node `id` of this view's document.
    pub(crate) fn host_node(&self, id: u64) -> NodeHandle {
        NodeHandle::new(rinch_core::dom::NodeId(id), self.doc.clone())
    }
}

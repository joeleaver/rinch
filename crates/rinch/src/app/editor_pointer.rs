//! The pointer over the rich-text editor: link and image hover, a click
//! placing the caret, and a drag extending the selection.

use super::*;

impl RinchApp {
    /// The link on the character under logical point `(x, y)`, given the hit
    /// test's answer `hit` for that point: `(editor container, its handle, the
    /// link)`. `None` unless the point is over a glyph (not beside a line's end,
    /// not in padding: no snapping to the nearest block, unlike
    /// [`Self::editor_point`]) and that character carries a link.
    ///
    /// Takes the hit rather than testing itself so a pointer move can share its
    /// one hit test with hover and cursor (update-path audit F2.1).
    pub(crate) fn editor_link_at_hit(
        &self,
        hit: u64,
        x: f32,
        y: f32,
    ) -> Option<(
        u64,
        crate::editor::EditorHandle,
        rinch_editor_core::LinkSpan,
    )> {
        let doc = self.doc.clone()?;
        let (container, tb, byte) = {
            let d = doc.borrow();
            let mut textblock = None;
            let mut container = None;
            let mut cur = Some(hit);
            while let Some(id) = cur {
                let node = d.tree.get(id)?;
                if textblock.is_none() && Self::is_editor_textblock(&d.tree, id) {
                    textblock = Some(id);
                }
                if node.attributes().get("data-pm-editor") == Some("true") {
                    container = Some(id);
                    break;
                }
                cur = node.parent;
            }
            let (container, tb) = (container?, textblock?);
            rinch_dom::text_residency::ensure_shaped(&d.tree, tb);
            let node = d.tree.get(tb)?;
            let layout = node.text_layout.as_ref()?;
            // The same mapping into the textblock's layout space as
            // `editor_point_address_in`.
            let (local_x, local_y) = pointer_in_node(&d.tree, tb, x, y);
            let rel_x =
                local_x - node.computed_style.padding_left.to_px() + node.scroll_offset.0 as f32;
            let rel_y =
                local_y - node.computed_style.padding_top.to_px() + node.scroll_offset.1 as f32;
            // The link drawn under the point (#2404).
            let range = rinch_dom::text_query::cluster_range_in_inline(layout, rel_x, rel_y)?;
            (container, tb, range.start)
        };
        let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
        let pos = handle.pos_at(tb, byte)?;
        let link = handle.link_at(pos)?;
        Some((container, handle, link))
    }

    /// Where `link` is painted, in logical window coordinates: the union of its
    /// per-line boxes, pushed through the composed transform like
    /// [`Self::editor_caret_point`]. A zero rect when it has no geometry yet.
    pub(super) fn editor_link_rect(
        &self,
        handle: &crate::editor::EditorHandle,
        link: &rinch_editor_core::LinkSpan,
    ) -> rinch_core::ElementBounds {
        let rect = || {
            let (tb, a) = handle.caret_address(link.from)?;
            let (tb_end, b) = handle.caret_address(link.to)?;
            if tb != tb_end {
                return None; // a link is inline content: one textblock
            }
            let doc = self.doc.clone()?;
            let d = doc.borrow();
            rinch_dom::text_residency::ensure_shaped(&d.tree, tb);
            let node = d.tree.get(tb)?;
            let layout = node.text_layout.as_ref()?;
            let pad_l = node.computed_style.padding_left.to_px() - node.scroll_offset.0 as f32;
            let pad_t = node.computed_style.padding_top.to_px() - node.scroll_offset.1 as f32;
            let fwd = |lx: f32, ly: f32| {
                let (wx, wy) = rinch_dom::paint::point_from_painted_box(
                    &d.tree,
                    tb,
                    1.0,
                    (pad_l + lx) as f64,
                    (pad_t + ly) as f64,
                );
                (wx as f32, wy as f32)
            };
            let mut bounds: Option<(f32, f32, f32, f32)> = None;
            for (lx, ly, w, h) in rinch_dom::text_query::selection_rects_for_inline(layout, a, b) {
                for (px, py) in [
                    fwd(lx, ly),
                    fwd(lx + w, ly + h),
                    fwd(lx + w, ly),
                    fwd(lx, ly + h),
                ] {
                    bounds = Some(match bounds {
                        None => (px, py, px, py),
                        Some((x0, y0, x1, y1)) => (x0.min(px), y0.min(py), x1.max(px), y1.max(py)),
                    });
                }
            }
            let (x0, y0, x1, y1) = bounds?;
            Some(rinch_core::ElementBounds {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            })
        };
        rect().unwrap_or_default()
    }

    /// Report the link under the pointer to [`crate::editor::set_link_hover`],
    /// which fires the editors' `on_link_hover` callbacks on a change. `hit` is
    /// the pointer move's shared hit test. The caller has checked
    /// [`crate::editor::link_hover_wanted`], so an app without a hover
    /// callback never gets here.
    pub(crate) fn update_editor_link_hover(&self, hit: Option<u64>, x: f32, y: f32) {
        let hovered =
            hit.and_then(|hit| self.editor_link_at_hit(hit, x, y))
                .map(|(_, handle, link)| {
                    let rect = self.editor_link_rect(&handle, &link);
                    (handle, crate::editor::LinkHover { link, rect })
                });
        crate::editor::set_link_hover(self.input_doc(), hovered);
    }

    /// The editor image whose `<img>` is `hit` or holds it, with its editor:
    /// the walk [`Self::editor_leaf_at`] makes, for images only, and the box
    /// the `<img>` was painted in (logical window pixels, through the composed
    /// transform, as `bounds_signal` reports it).
    pub(super) fn editor_image_at_hit(
        &self,
        hit: u64,
    ) -> Option<(crate::editor::EditorHandle, crate::editor::ImageHover)> {
        let doc = self.doc.clone()?;
        let (container, image, rect) = {
            let d = doc.borrow();
            let mut image = None;
            let mut cur = Some(hit);
            let container = loop {
                let id = cur?;
                let node = d.tree.get(id)?;
                if image.is_none() && node.attributes().get("data-pm-type") == Some("image") {
                    image = Some(id);
                }
                if node.attributes().get("data-pm-editor") == Some("true") {
                    break id;
                }
                cur = node.parent;
            };
            let image = image?;
            let (x, y, width, height) =
                crate::app::hit_testing::painted_element_box(&d.tree, image);
            (
                container,
                image,
                rinch_core::ElementBounds {
                    x,
                    y,
                    width,
                    height,
                },
            )
        };
        let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
        let (pos, attrs) = handle.image_at_host(image)?;
        Some((handle, crate::editor::ImageHover { pos, attrs, rect }))
    }

    /// Focus the new editor under a pointer click at logical `(x, y)` and set the
    /// selection per the click gesture. Returns whether the click landed in an
    /// editor.
    ///
    /// A click **anywhere inside** the editor container takes/keeps focus — even on
    /// the container's padding or empty `min-height` area (otherwise it would fall
    /// through to `handle_click` and blur the editor, silently killing input). The
    /// click resolves to a model position via the nearest textblock (the clicked
    /// line, or the nearest line for a click on padding / in a gap); from there the
    /// gesture chooses the selection:
    /// - `click_count == 2` → select the **word** under the pointer;
    /// - `click_count == 3` → select the whole **textblock**;
    /// - `shift` → **extend** the existing selection from its anchor to the click;
    /// - otherwise → place a collapsed **cursor** and arm a drag-select.
    ///
    /// Only the single-click cases arm a drag (a plain click drags from the click;
    /// Shift+click drags from the existing anchor). The only click that keeps the
    /// prior selection is one that resolves to no textblock at all (an empty editor
    /// with no addressable block).
    ///
    /// A single press on a linked character is first offered to the editor's
    /// [`on_link_click`](crate::editor::EditorHandle::on_link_click) callback;
    /// one it claims changes nothing but focus.
    pub(crate) fn try_new_editor_click(
        &mut self,
        x: f32,
        y: f32,
        scale: f64,
        window_size: (u32, u32),
        click_count: u8,
        modifiers: events::ModifierState,
    ) -> bool {
        let shift = modifiers.shift;
        let Some(container) = self.editor_container_at(x, y) else {
            return false;
        };
        let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) else {
            return false;
        };
        // Take keyboard focus through the arbiter (tears down a prior surface /
        // input / CE / different editor).
        self.set_focus_target(FocusTarget::Editor(container));
        // Text selected in one of its node views' components goes, as with a
        // press anywhere else.
        self.clear_text_selection();
        // A press is the user's interaction: the spellchecker starts (#2862).
        handle.spell_user_focus();
        // A click places the cursor at a new column, so abandon any vertical goal
        // column from a prior Up/Down run.
        self.editor_goal_x = None;
        // A press on a link is the app's first (`EditorHandle::on_link_click`),
        // before anything below moves the caret. Asked about the character
        // under the pointer, so a press just past a link's end is not on it.
        if click_count == 1
            && let Some(hit) = self
                .doc
                .as_ref()
                .and_then(|d| self.shared_hit(&d.borrow(), x, y))
            && let Some((c, link_handle, link)) = self.editor_link_at_hit(hit, x, y)
            && c == container
        {
            let click = crate::editor::LinkClick {
                link,
                primary: if cfg!(target_vendor = "apple") {
                    modifiers.meta
                } else {
                    modifiers.ctrl
                },
                ctrl: modifiers.ctrl,
                meta: modifiers.meta,
                shift: modifiers.shift,
                alt: modifiers.alt,
            };
            if link_handle.dispatch_link_click(&click) {
                crate::editor::end_drag(self.input_doc());
                self.refresh_editor_overlays();
                let (w, h) = Self::layout_viewport(window_size, scale);
                self.resolve_and_repaint(w, h);
                return true;
            }
        }
        // A click in a task item's checkbox gutter toggles its `checked` state instead
        // of placing a caret (the checkbox is a CSS `::before`, so the hit is geometric,
        // not a real element). Resolve the nearest textblock for a document position,
        // then toggle the enclosing task item.
        if self.editor_task_checkbox_at(x, y)
            && let Some(hit) = self.editor_point(x, y)
            && hit.container == container
            && let Some(pos) = hit.pos(&handle)
            && handle.toggle_task_checked_at(pos.0)
        {
            crate::editor::end_drag(self.input_doc());
            self.refresh_editor_overlays();
            let (w, h) = Self::layout_viewport(window_size, scale);
            self.resolve_and_repaint(w, h);
            return true;
        }
        // A click on a leaf node (an image or horizontal rule) selects the node
        // itself — a `Selection::Node`, outlined by the view — rather than placing a
        // text cursor (design §6 node-views). A node-select never arms a drag.
        if let Some(leaf) = self.editor_leaf_at(x, y)
            && let Some(selection) = handle.node_selection_at_host(leaf)
        {
            handle.set_selection(selection);
            crate::editor::end_drag(self.input_doc());
        } else if let Some(hit) = self.editor_point(x, y)
            && hit.container == container
            && let Some(clicked) = hit.pos(&handle)
        {
            use rinch_editor_core::Selection;
            let doc = handle.doc();
            let prior_anchor = handle.selection().anchor();
            let (selection, drag_anchor) = match click_count {
                2 => {
                    let (from, to) = rinch_editor_core::word_range_at(&doc, clicked);
                    (Selection::text(from, to), None)
                }
                3 => {
                    let (from, to) = rinch_editor_core::block_range_at(&doc, clicked);
                    (Selection::text(from, to), None)
                }
                _ if shift => (Selection::text(prior_anchor, clicked), Some(prior_anchor)),
                _ => (Selection::cursor(clicked), Some(clicked)),
            };
            // A press past a wrapped line's end lands on its wrap point, and
            // belongs to the line pressed on (#301).
            let affinity = if selection.is_empty() {
                self.editor_hit_affinity(&handle, clicked, y).0
            } else {
                rinch_core::dom::CaretAffinity::Downstream
            };
            handle.set_selection_with_affinity(selection, affinity);
            if let Some(anchor) = drag_anchor {
                crate::editor::begin_drag(self.input_doc(), container, anchor.0);
            }
        }
        // Position the caret first, then re-layout so the post-layout caret pass
        // finalizes it against fresh geometry.
        self.refresh_editor_overlays();
        let (w, h) = Self::layout_viewport(window_size, scale);
        self.resolve_and_repaint(w, h);
        true
    }

    /// Extend an in-progress drag-select to logical pointer `(x, y)`: the
    /// selection runs from the mousedown anchor to the position under the pointer.
    /// Returns whether a drag was active and updated.
    pub(crate) fn extend_editor_drag(
        &mut self,
        x: f32,
        y: f32,
        scale: f64,
        window_size: (u32, u32),
    ) -> bool {
        let Some((container, anchor)) = crate::editor::drag_anchor(self.input_doc()) else {
            return false;
        };
        let Some(hit) = self.editor_point(x, y) else {
            return true; // dragged off the text; keep the drag, don't change selection
        };
        if hit.container != container {
            return true;
        }
        let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) else {
            return false;
        };
        if let Some(head) = hit.pos(&handle) {
            use rinch_editor_core::{Pos, Selection, tables};
            let doc = handle.doc();
            // A drag that spans two different cells of one table is a cell (rectangle)
            // selection; otherwise it is an ordinary text selection.
            let anchor_pos = Pos(anchor);
            let sel = match (
                tables::cell_at_pos(&doc, anchor_pos),
                tables::cell_at_pos(&doc, head),
            ) {
                (Some(ac), Some(hc)) if ac != hc && tables::same_table(&doc, anchor_pos, head) => {
                    Selection::cell(Pos(ac), Pos(hc))
                }
                _ => Selection::text(anchor_pos, head),
            };
            handle.set_selection(sel);
            self.refresh_editor_overlays();
            let (w, h) = Self::layout_viewport(window_size, scale);
            self.resolve_and_repaint(w, h);
        }
        true
    }
}

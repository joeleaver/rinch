//! IME composition for the editor and for `<input>` text fields.
//!
//! The `<input>` half is ungated: it works on every build with an app loop.
//! The editor half needs the `windowing` feature, for the
//! [`EditorHandle`](crate::editor::EditorHandle).

use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    // ── IME (input method editor) ──────────────────────────────────────
    // Both targets consume the same portable `ImeEvent`; only the rendering of
    // the preedit differs (the editor's decoration overlay vs the `<input>`'s
    // `data-preedit` paint splice).

    /// Apply an [`ImeEvent`] to the focused new editor: preedit becomes a
    /// transient overlay (never in the document), commit clears it and inserts
    /// the text in one transaction, delete-surrounding deletes around the caret.
    #[cfg(feature = "windowing")]
    pub(super) fn dispatch_editor_ime(
        &mut self,
        handle: &crate::editor::EditorHandle,
        ime: ImeEvent,
    ) {
        match ime {
            ImeEvent::Enabled => {}
            ImeEvent::Preedit { text, cursor } => {
                handle.ime_set_preedit(&text, cursor);
            }
            ImeEvent::Commit(text) => {
                handle.ime_commit(&text);
                self.editor_goal_x = None;
            }
            ImeEvent::DeleteSurrounding { before, after } => {
                handle.ime_delete_surrounding(before, after);
                self.editor_goal_x = None;
            }
            ImeEvent::Disabled => {
                handle.ime_clear_preedit();
            }
        }
    }

    /// Apply an [`ImeEvent`] to the focused `<input>`: preedit is rendered inline
    /// at the caret via the `data-preedit` attribute, commit clears it and inserts
    /// the text, delete-surrounding maps to backward/forward deletes.
    ///
    /// `pub(super)` so the focus arbiter can flush a pending composition as an
    /// implicit commit when the input blurs (issue #226) — the browser's
    /// compositionend-before-blur.
    ///
    /// Answers whether the field may have changed on screen. `false` only for
    /// an event that changed nothing: `Enabled`, and an empty `Preedit` or a
    /// `Disabled` with no composition showing and no deferred write to apply.
    /// Those are what winit's Wayland text input sends when the window gains
    /// and loses the keyboard (#2763), and they used to repaint the whole field.
    pub(super) fn dispatch_input_ime(&mut self, node_id: u64, ime: ImeEvent) -> bool {
        // Every write of the field's caret attributes moves this, an adopted
        // deferred value's included.
        let synced = self.input_caret_generation.get();
        let mut changed = true;
        match ime {
            ImeEvent::Enabled => changed = false,
            ImeEvent::Preedit { text, cursor } => {
                let ended = text.is_empty();
                self.focused_input_preedit = if ended { None } else { Some((text, cursor)) };
                changed = self.sync_input_preedit_to_dom(node_id);
                if !ended {
                    // A composition changes a browser's `.value` (the preedit
                    // is in it), so it sets the dirty value flag (#1186).
                    self.mark_focused_input_edited();
                }
                if ended {
                    // An empty preedit *is* the end of the composition on the
                    // winit backends (an IME cancel delivers only this — no
                    // Commit, no Disabled). Drain a write the composition
                    // deferred, exactly like the Commit/Disabled arms below;
                    // otherwise it stays parked and later wins over whatever
                    // was written in the meantime (issue #238).
                    self.adopt_focused_input_value_from_dom();
                    changed |= self.input_caret_generation.get() != synced;
                }
            }
            ImeEvent::Commit(text) => {
                self.focused_input_preedit = None;
                self.sync_input_preedit_to_dom(node_id);
                // A value write deferred by the composition applies first, so
                // the committed text is inserted into it (issue #238).
                self.adopt_focused_input_value_from_dom();
                if !text.is_empty() {
                    self.handle_input_edit_command(EditCommand::InsertText(text));
                }
            }
            ImeEvent::DeleteSurrounding { before, after } => {
                for _ in 0..before {
                    self.handle_input_edit_command(EditCommand::DeleteBackward);
                }
                for _ in 0..after {
                    self.handle_input_edit_command(EditCommand::DeleteForward);
                }
            }
            ImeEvent::Disabled => {
                self.focused_input_preedit = None;
                changed = self.sync_input_preedit_to_dom(node_id);
                // The composition is over either way: apply a deferred write.
                self.adopt_focused_input_value_from_dom();
                changed |= self.input_caret_generation.get() != synced;
            }
        }
        changed
    }

    /// Write (or clear) the focused `<input>`'s `data-preedit` attribute so the
    /// paint path renders the composition string inline at the caret, and
    /// answer whether it changed.
    ///
    /// An unchanged attribute names no damage (#2763): winit's Wayland text
    /// input clears the composition at each keyboard enter (an empty
    /// `Preedit`) and leave (`Disabled`) whether or not one was showing, and
    /// naming the field for those repainted its whole box and text on every
    /// window focus change, for a frame that drew the same pixels.
    pub(super) fn sync_input_preedit_to_dom(&self, node_id: u64) -> bool {
        let Some(doc) = &self.doc else { return false };
        let mut d = doc.borrow_mut();
        let Some(node) = d.tree.nodes.get_mut(node_id) else {
            return false;
        };
        let want = self
            .focused_input_preedit
            .as_ref()
            .map(|(text, _)| text.as_str());
        if node.attributes().get("data-preedit") == want {
            return false;
        }
        match want {
            Some(text) => {
                node.write_attribute("data-preedit", text);
            }
            None => {
                node.erase_attribute("data-preedit");
            }
        }
        // The composition is painted inline from `data-preedit`: name the
        // field, or a partial frame keeps the old composition on screen.
        d.tree.mark_paint_dirty(node_id);
        // A field scrolls the composition's end into view (#1721, #827).
        let d = &mut *d;
        rinch_dom::form_control::reveal_caret(
            &mut d.tree,
            &mut d.font_cx,
            &mut d.layout_cx,
            node_id,
        );
        true
    }

    /// The focused field's caret rect in logical window space, for the IME
    /// candidate box: the caret paint draws — the displayed text's, so the
    /// end of an IME composition, through the field's scroll (#1721, #827) —
    /// from the metrics it keeps cached
    /// (`rinch_dom::form_control::input_displayed_caret_rect`), so the poll
    /// every event-loop pass makes shapes nothing at an unchanged state. A
    /// document already borrowed answers the text origin, full height
    /// ([`Self::input_text_origin_area`]).
    #[cfg(any(feature = "windowing", feature = "embed", test))]
    pub(crate) fn input_caret_area(&self, node_id: u64) -> Option<(f32, f32, f32, f32)> {
        let doc = self.doc.as_ref()?;
        if let Ok(mut d) = doc.try_borrow_mut() {
            let d = &mut *d;
            if let Some((x, y, h)) = rinch_dom::form_control::input_displayed_caret_rect(
                &d.tree,
                &mut d.font_cx,
                &mut d.layout_cx,
                node_id,
            ) {
                return Some((x, y, 1.0, h));
            }
        }
        self.input_text_origin_area(node_id)
    }

    /// A field's text origin (the start of its text column,
    /// `rinch_dom::form_control::text_column`), full height, in logical window
    /// space: the text context menu's anchor for an empty field, and the IME
    /// area's fallback.
    pub(crate) fn input_text_origin_area(&self, node_id: u64) -> Option<(f32, f32, f32, f32)> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        let node = d.tree.get(node_id)?;
        let (pad_l, _) = rinch_dom::form_control::text_column(node);
        let (_, _, _, h) = d.query_node_layout(node_id)?;
        // The candidate box goes where the field is *painted*, so the text
        // origin is pushed forward through the composed transform rather than
        // added to an untransformed parent-chain sum (#203).
        let (ax, ay) =
            rinch_dom::paint::point_from_painted_box(&d.tree, node_id, 1.0, pad_l as f64, 0.0);
        let (_, by) =
            rinch_dom::paint::point_from_painted_box(&d.tree, node_id, 1.0, pad_l as f64, h as f64);
        Some((ax as f32, ay as f32, 1.0, (by - ay).abs() as f32))
    }

    /// An IME event (`PlatformEvent::Ime`), routed through the focus arbiter
    /// to whichever text target holds the keyboard.
    pub(super) fn on_ime(&mut self, ime: ImeEvent, cx: EventCx, actions: &mut Vec<AppAction>) {
        // Only the editor branch repaints, so only it reads the viewport.
        #[cfg(not(feature = "windowing"))]
        let _ = cx;
        // Route IME composition through the focus arbiter (design A10),
        // exactly like KeyDown: whichever text target holds focus consumes
        // it. IME is a shared runtime service, not a per-widget path.
        match self.focus_target {
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                if let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) {
                    self.dispatch_editor_ime(&handle, ime);
                    self.refresh_editor_overlays();
                    self.resolve_and_repaint(cx.vp_w, cx.vp_h);
                    actions.push(AppAction::RequestRedraw);
                } else {
                    // Focused editor unmounted out from under us.
                    self.focus_target = FocusTarget::None;
                    self.sync_keyboard_editor();
                }
            }
            FocusTarget::Input(node_id) => {
                // A disabled field composes nothing (issue #315).
                // `dispatch_input_ime`'s `Preedit` arm writes
                // `data-preedit` straight to the DOM without touching
                // `live_focused_input_handler`, so it sat outside every
                // gate the rest of that issue installed: a preedit
                // painted into a disabled field, and — since `Commit`
                // *is* gated — could never resolve. Probing here
                // releases the claim through the same path a keystroke
                // would, so a field that goes disabled mid-composition
                // ends up in exactly one state whichever event lands
                // first.
                // An input method enabled changes nothing on screen:
                // its redraw presented the same frame again (#2698).
                // Nor does the empty composition winit's Wayland text
                // input clears at each keyboard enter and leave, when
                // none was showing (#2763).
                let changes = !matches!(ime, ImeEvent::Enabled)
                    && (self.live_focused_input_handler().is_none()
                        || self.dispatch_input_ime(node_id, ime));
                if changes {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            // A registered custom text component (issue #176) consumes
            // the same portable `ImeEvent` as the two built-in engines
            // — the routing half of "IME is a shared runtime service",
            // not a parallel path.
            FocusTarget::Node(node_id) => {
                // Self-heal a stale claim before delivering, exactly
                // like the KeyDown arm: node ids are recycled slab
                // indices, so a claim whose node was unmounted must not
                // keep the OS composing into nothing.
                if !self.node_target_is_live(node_id) {
                    self.set_focus_target(FocusTarget::None);
                } else if crate::focus_registry::offer_ime(self.doc_key(), node_id, &ime) {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            // Surfaces and no focus do not consume IME.
            _ => {}
        }
    }
}

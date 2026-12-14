//! The keyboard's context-menu keys (issue #3342): the menu key and
//! Shift+F10 send `contextmenu` to the focused element, as a browser does.
//!
//! Measured in Chrome 159 (Linux), and what this follows:
//!
//! - **The keys.** The menu key with no modifier, and F10 with Shift alone.
//!   Ctrl, Alt or Shift with the menu key, or Ctrl or Alt with Shift+F10,
//!   send nothing.
//! - **When.** It is the press's default action: the `keydown` listeners run
//!   first, and one that takes the key (`preventDefault`) cancels it. Here
//!   that is every handler the key order offers a press to before rinch's own
//!   defaults: the interceptor, the element's `onkeydown` and its ancestors',
//!   the popups' key entries, a registered widget's `on_key`, a surface's
//!   claim and the app-wide listeners (`on_app_key`).
//! - **Where.** At the focused element (the document's active element), or at
//!   `<body>` with nothing focused. The point is the centre of the element's
//!   box clipped to the viewport; in a text control, the caret at the
//!   selection's **start**, whatever its direction: its left edge, halfway down
//!   it; with nothing focused, `(1, 1)`.
//! - **Modifiers.** None, Shift+F10's included (`shiftKey` is false).
//!
//! The nearest live `data-oncontextmenu` on the target's ancestor chain runs
//! with its click context at that point, as for a right press. With none, a
//! focused text control opens the built-in text menu (#813) there, as a right
//! press on it does, keeping the selection, since no press moved it. Anything
//! else leaves the key unused: rinch has no page menu of its own.

use super::*;

/// Chrome's point when nothing is focused: `(1, 1)` in the viewport.
const NOTHING_FOCUSED_POINT: (f32, f32) = (1.0, 1.0);

/// Whether a press of `key` with `modifiers` is a context-menu key.
pub(super) fn is_context_menu_key(key: KeyCode, modifiers: Modifiers) -> bool {
    let Modifiers {
        shift,
        ctrl,
        alt,
        meta,
    } = modifiers;
    match key {
        KeyCode::ContextMenu => !shift && !ctrl && !alt && !meta,
        KeyCode::F10 => shift && !ctrl && !alt && !meta,
        _ => false,
    }
}

impl RinchApp {
    /// The default action of a context-menu key (see the module doc): answers
    /// whether it did something, the app's handler or the text menu. Called
    /// once every handler has declined the press.
    pub(super) fn keyboard_context_menu(
        &mut self,
        key: KeyCode,
        modifiers: Modifiers,
        (vp_w, vp_h): (f32, f32),
        actions: &mut Vec<AppAction>,
    ) -> bool {
        if !is_context_menu_key(key, modifiers) {
            return false;
        }
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let focused = {
            let d = doc.borrow();
            rinch_core::dom::DomFocus::active_element(&*d)
                .filter(|&n| rinch_core::dom::DomTree::is_connected(&*d, n))
                .map(|n| n.0)
        };
        let target = focused.unwrap_or_else(|| doc.borrow().body().0);
        let (x, y) = match focused {
            Some(node) => self.keyboard_context_menu_point(node, (vp_w, vp_h)),
            None => NOTHING_FOCUSED_POINT,
        };

        if let Some(claim) = Self::oncontextmenu_handler_at(&doc, target) {
            // No modifiers, even for Shift+F10: Chrome's keyboard-sourced
            // event has `shiftKey` false (measured, Chrome 159).
            // The handler can tell the keyboard sent it (a menu selects its
            // first item then, #2170).
            events::set_context_menu_from_keyboard(true);
            Self::fire_oncontextmenu(claim, x, y, vp_w, vp_h, events::ModifierState::default());
            events::set_context_menu_from_keyboard(false);
            // A focus move the handler made (a menu that focuses its first
            // item) is applied now, as after a press's handler.
            self.drain_focus_requests(false);
            self.scene_dirty = true;
            actions.push(AppAction::RequestRedraw);
            return true;
        }

        // The built-in text menu, for the text control that holds the keyboard
        // (`text_edit_state` answers only for one).
        if focused.is_none() || self.text_edit_state().is_none() {
            return false;
        }
        match self.text_menu_presentation {
            TextContextMenuPresentation::Dom => {
                if !self.open_text_context_menu(x, y, vp_w, vp_h) {
                    return false;
                }
            }
            TextContextMenuPresentation::Shell => actions.push(AppAction::ShowTextContextMenu),
        }
        actions.push(AppAction::RequestRedraw);
        true
    }

    /// Where a context-menu key places its event for the focused `node`, in
    /// logical window px (see the module doc).
    fn keyboard_context_menu_point(&mut self, node: u64, (vp_w, vp_h): (f32, f32)) -> (f32, f32) {
        if let Some((x, y, _w, h)) = self.selection_start_caret(node) {
            return (x, y + h / 2.0);
        }
        let Some(doc) = self.doc.clone() else {
            return NOTHING_FOCUSED_POINT;
        };
        let (bx, by, bw, bh) = painted_element_box(&doc.borrow().tree, node);
        // The part of the box inside the viewport; a box wholly outside it
        // keeps its own centre.
        let (left, top) = (bx.max(0.0), by.max(0.0));
        let (right, bottom) = ((bx + bw).min(vp_w), (by + bh).min(vp_h));
        if right > left && bottom > top {
            ((left + right) / 2.0, (top + bottom) / 2.0)
        } else {
            (bx + bw / 2.0, by + bh / 2.0)
        }
    }

    /// The caret rect `(x, y, w, h)` at the start of the selection of the text
    /// control `node`, when `node` is the focused `<input>`/`<textarea>` or the
    /// focused rich-text editor: where the caret for that offset is painted,
    /// an empty field's and a blank line's included.
    fn selection_start_caret(&mut self, node: u64) -> Option<(f32, f32, f32, f32)> {
        match self.focus_target {
            FocusTarget::Input(id) if id == node => {
                // A value the app wrote since the last frame is adopted first,
                // so the offsets index the text paint draws (as
                // `text_edit_state` does).
                self.adopt_focused_input_value_from_dom();
                let state = self.focused_input_state.as_ref()?;
                let start = state.selection.start().0;
                let head = state.selection.head.0;
                let doc = self.doc.clone()?;
                let mut d = doc.borrow_mut();
                let d = &mut *d;
                if !Self::is_text_like_field(d.tree.get(node)?) {
                    return None;
                }
                // The head is drawn with its affinity (an upstream caret at a
                // soft wrap ends the upper line, #941); any other offset is
                // downstream.
                let affinity = if start == head {
                    d.tree
                        .get(node)
                        .map(rinch_dom::form_control::caret_affinity)
                        .unwrap_or_default()
                } else {
                    rinch_core::dom::CaretAffinity::Downstream
                };
                // Paint's own caret: through the field's scroll and transform,
                // and for an empty field where its alignment puts the caret.
                let (x, y, h) = rinch_dom::form_control::painted_caret_rect(
                    &d.tree,
                    &mut d.font_cx,
                    &mut d.layout_cx,
                    node,
                    start,
                    affinity,
                )?;
                Some((x, y, 1.0, h))
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) if container == node => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
                // The editor's own caret rect, which answers on a blank line
                // too (`editor_caret_point` measures text only).
                let rect = handle.caret_rect(handle.selection().from())?;
                Some((rect.x, rect.y, 1.0, rect.height))
            }
            _ => None,
        }
    }
}

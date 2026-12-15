//! Where a context gesture lands for the text context menu: the text target
//! under a press, and the caret or selection the press makes there before the
//! menu (or a shell's toolbar) opens, in a field or in the rich-text editor.

use super::text_context_menu::*;
use super::*;

impl RinchApp {
    /// A context-menu gesture at `(x, y)`: if the press lands on a text target,
    /// run the ordinary right-press path (focus and the #316 claim rule; a
    /// right press clicks no `data-rid`, #1093) and then apply the **caret rule** — a press outside the current
    /// selection moves the caret to the press point, a press inside it keeps
    /// the selection, and a press on a misspelled word selects the word
    /// (#2862) — and answer the target's state. `None` when the press is
    /// not on a text target, or when the target refused the keyboard (a
    /// `disabled` field, issue #315).
    ///
    /// This is the half a shell with its own toolbar still needs; the DOM menu
    /// is [`Self::open_text_context_menu`], and
    /// `Self::text_context_menu_gesture` is the two composed. Actions the
    /// click path produced are appended to `actions`.
    ///
    /// **Side effects when it answers `Some`, and when it answers `None` on a
    /// text target**: the click path has run. The caller must not run it
    /// again — `Self::text_context_menu_gesture` reports that with its own
    /// return value.
    pub fn prepare_text_context_target(
        &mut self,
        x: f32,
        y: f32,
        vp_w: f32,
        vp_h: f32,
        actions: &mut Vec<AppAction>,
    ) -> Option<TextEditState> {
        // A shell may call this outside `handle_event`, which is where the
        // shared hit-test memo is otherwise dropped (#908): a tick since the
        // last event may have moved a transform without moving the generation.
        self.hit_memo.set(None);
        let target = self.text_target_at(x, y)?;
        self.prepare_target(
            target,
            x,
            y,
            vp_w,
            vp_h,
            actions,
            #[cfg(feature = "windowing")]
            None,
        )
    }

    /// The whole gesture: [`Self::prepare_text_context_target`], then the
    /// presentation the shell asked for. Returns whether the press landed on a
    /// text target — in which case the click path has run and the caller must
    /// not run it again, whether or not a menu opened.
    ///
    /// `press` is an editor press already resolved on the tree as it was
    /// pressed ([`Self::resolve_editor_context_press`]); `None` resolves it here.
    pub(crate) fn text_context_menu_gesture(
        &mut self,
        x: f32,
        y: f32,
        vp_w: f32,
        vp_h: f32,
        actions: &mut Vec<AppAction>,
        #[cfg(feature = "windowing")] press: Option<EditorContextPress>,
    ) -> bool {
        let Some(target) = self.text_target_at(x, y) else {
            return false;
        };
        if self
            .prepare_target(
                target,
                x,
                y,
                vp_w,
                vp_h,
                actions,
                #[cfg(feature = "windowing")]
                press,
            )
            .is_none()
        {
            return true;
        }
        match self.text_menu_presentation {
            TextContextMenuPresentation::Dom => {
                self.open_text_context_menu(x, y, vp_w, vp_h);
            }
            TextContextMenuPresentation::Shell => {
                actions.push(AppAction::ShowTextContextMenu);
            }
        }
        actions.push(AppAction::RequestRedraw);
        true
    }

    // ── Target resolution and the caret rule ─────────────────────────────────

    /// A text-like field: `<textarea>`, or an `<input>` whose `type` is one the
    /// text engine edits. The list is #812's: `checkbox`, `radio`, `range`,
    /// `button` and the rest have no text to cut.
    pub(crate) fn is_text_like_field(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("textarea") => true,
            Some("input") => node.attributes().get("type").is_none_or(|t| {
                matches!(
                    t.to_ascii_lowercase().as_str(),
                    "" | "text" | "search" | "url" | "tel" | "email" | "password" | "number"
                )
            }),
            _ => false,
        }
    }

    pub(super) fn is_password_field(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("password"))
    }

    /// The text target under `(x, y)`: the nearest text-like field or editor
    /// container on the hit node's ancestor chain.
    pub(super) fn text_target_at(&self, x: f32, y: f32) -> Option<TextTarget> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        let hit = self.shared_hit(&d, x, y);
        let mut cur = hit;
        while let Some(nid) = cur {
            let node = d.tree.get(nid)?;
            if Self::is_text_like_field(node) {
                return Some(TextTarget::Input(nid));
            }
            // Past a node view's host from inside its component: the press is the
            // component's, not the editor's.
            #[cfg(feature = "windowing")]
            if Some(nid) != hit
                && node
                    .attributes()
                    .contains_key(crate::editor::NODE_VIEW_ATTR)
            {
                return None;
            }
            #[cfg(feature = "windowing")]
            if node.attributes().get("data-pm-editor") == Some("true") {
                return Some(TextTarget::Editor(nid));
            }
            cur = node.parent;
        }
        None
    }

    /// Resolve what a context press at `(x, y)` points at in an editor — the
    /// node it selects (an image, a rule) or the document position it lands on
    /// — **before** anything moves the caret.
    ///
    /// Resolve once, apply later, because applying can invalidate the geometry
    /// the resolution read. A plugin whose decoration depends on the selection (a
    /// spellchecker that withdraws its squiggle once the caret enters the word)
    /// re-renders the pressed run the moment the caret moves, and nothing lays
    /// the document out again before the next read: a second resolution from
    /// `(x, y)` then maps the point against a text node with no layout and lands
    /// at the block start (review of #836, finding 2). So the press is resolved
    /// here, on the tree as it was pressed, and [`Self::apply_editor_context_press`]
    /// applies it — from the claimed path and the built-in menu's path alike.
    ///
    /// `None` unless the press lands inside an editor.
    #[cfg(feature = "windowing")]
    pub(crate) fn resolve_editor_context_press(
        &self,
        x: f32,
        y: f32,
    ) -> Option<EditorContextPress> {
        let Some(TextTarget::Editor(container)) = self.text_target_at(x, y) else {
            return None;
        };
        let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
        let at = if let Some(leaf) = self.editor_leaf_at(x, y)
            && let Some(node_sel) = handle.node_selection_at_host(leaf)
        {
            Some(EditorPressAt::Node(node_sel))
        } else if let Some(hit) = self.editor_point(x, y)
            && hit.container == container
            && let Some(pressed) = hit.pos(&handle)
        {
            Some(EditorPressAt::Pos(pressed))
        } else {
            None
        };
        Some(EditorContextPress { container, at })
    }

    /// Apply the **caret rule** for a press [resolved](Self::resolve_editor_context_press)
    /// earlier: a press on an image or rule selects the node (unless it is the
    /// node already selected), a press outside the selection moves the caret to
    /// the press point, a press inside it keeps the selection, and a press that
    /// missed every textblock keeps it too. Answers the handle, or `None` when
    /// the editor is gone.
    #[cfg(feature = "windowing")]
    pub(crate) fn apply_editor_context_press(
        &mut self,
        press: &EditorContextPress,
    ) -> Option<crate::editor::EditorHandle> {
        let handle = crate::editor::editor_for_doc(self.doc_key(), press.container)?;
        match &press.at {
            Some(EditorPressAt::Node(node_sel)) => {
                if handle.selection() != *node_sel {
                    handle.set_selection(node_sel.clone());
                }
            }
            Some(EditorPressAt::Pos(pressed)) => {
                let selection = handle.selection();
                let inside = !selection.is_empty()
                    && selection.from() <= *pressed
                    && *pressed <= selection.to();
                if !inside {
                    handle.set_selection(rinch_editor_core::Selection::cursor(*pressed));
                }
            }
            None => {}
        }
        Some(handle)
    }

    /// `press` is the editor press the caller already resolved on the tree as it
    /// was pressed, if any; `None` resolves it here, before the click path runs.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_target(
        &mut self,
        target: TextTarget,
        x: f32,
        y: f32,
        vp_w: f32,
        vp_h: f32,
        actions: &mut Vec<AppAction>,
        #[cfg(feature = "windowing")] press: Option<EditorContextPress>,
    ) -> Option<TextEditState> {
        match target {
            TextTarget::Input(node_id) => {
                // The press offset, and the selection it may land inside,
                // captured BEFORE the click path rebuilds the field's state
                // with a collapsed caret at the press. Both must index the
                // same text: the offset is measured on the DOM's `value`, so an
                // app write the focused field has not adopted yet is adopted
                // first — otherwise a stale selection is compared with, and
                // restored onto, text it does not index.
                if self.focus_target == FocusTarget::Input(node_id) {
                    self.adopt_focused_input_value_from_dom();
                }
                // The text is saved with the selection: the selection is put
                // back only onto the text it indexes.
                let saved = (self.focus_target == FocusTarget::Input(node_id))
                    .then(|| {
                        self.focused_input_state
                            .as_ref()
                            .map(|s| (s.document.to_text(), s.selection.clone()))
                    })
                    .flatten();
                let offset = {
                    let doc = self.doc.clone()?;
                    let d = doc.borrow();
                    Self::compute_input_cursor_from_click(
                        &d.tree,
                        &mut self.hit_test_font_cx,
                        &mut self.hit_test_layout_cx,
                        node_id,
                        x,
                        y,
                    )
                };
                // The ordinary right-press path, unchanged: it focuses the
                // field (or refuses a disabled one), places the caret at the
                // press, commits a blurred field's `onchange`. It clicks no
                // `data-rid` above the field: a right press is not a click
                // (#1093). `scale_factor` is unused by it.
                let click_actions =
                    self.handle_click_with_button(x, y, 1.0, MouseButton::Right, vp_w, vp_h);
                actions.extend(click_actions);
                if self.focus_target != FocusTarget::Input(node_id) {
                    return None;
                }
                // The click path used to click a `data-rid` above the field
                // here (#1093 took that away). The adoption stays so that a
                // write made by any user code the click path does run is taken
                // in before anything syncs the state back over it.
                self.adopt_focused_input_value_from_dom();
                // The caret rule's other half: a press inside the selection
                // keeps it. The click path collapsed it, so put it back — unless
                // the text changed under the press, when the old offsets index
                // nothing and the write already placed the caret.
                if let Some((text, sel)) = saved
                    && !sel.is_cursor()
                    && sel.start().0 <= offset
                    && offset <= sel.end().0
                    && let Some(state) = self.focused_input_state.as_mut()
                    && state.document.to_text() == text
                {
                    state.selection = sel;
                    self.sync_input_cursor_to_dom();
                    self.scene_dirty = true;
                }
                // A press on a misspelled word selects it (#2862).
                self.text_spell = None;
                self.spell_select_in_input(node_id, offset);
                self.text_edit_state()
            }
            #[cfg(feature = "windowing")]
            TextTarget::Editor(container) => {
                // Resolved before anything below can re-render the editor.
                let press = press
                    .filter(|p| p.container == container)
                    .or_else(|| self.resolve_editor_context_press(x, y))
                    .filter(|p| p.container == container)?;
                // The ordinary right-press path first (the blur of whatever
                // else held the keyboard, whose `onchange` commit is user
                // code), then the claim the left press would have made.
                // Re-checked after, because that code may have re-rendered the
                // editor away. A right press clicks no `data-rid` (#1093).
                let click_actions =
                    self.handle_click_with_button(x, y, 1.0, MouseButton::Right, vp_w, vp_h);
                actions.extend(click_actions);
                crate::editor::editor_for_doc(self.doc_key(), container)?;
                self.set_focus_target(FocusTarget::Editor(container));
                self.editor_goal_x = None;
                self.apply_editor_context_press(&press)?;
                // A press on a misspelled word selects it (#2862).
                self.text_spell = None;
                self.spell_select_in_editor(container, &press);
                // A press that missed every textblock keeps the selection.
                self.refresh_editor_overlays();
                self.resolve_and_repaint(vp_w, vp_h);
                self.text_edit_state()
            }
        }
    }

    /// The box spanned by the caret rects at the selection's two ends, in
    /// window px — a single-line selection's rect, and for a multi-line one
    /// the box from the first caret to the last.
    #[cfg(feature = "windowing")]
    pub(super) fn editor_selection_anchor(
        &self,
        handle: &crate::editor::EditorHandle,
        selection: &rinch_editor_core::Selection,
    ) -> Option<(f32, f32, f32, f32)> {
        let (x1, y1, h1) = self.editor_caret_point(handle, selection.from())?;
        if selection.is_empty() {
            return Some((x1, y1, 1.0, h1));
        }
        let (x2, y2, h2) = self.editor_caret_point(handle, selection.to())?;
        let left = x1.min(x2);
        let top = y1.min(y2);
        let right = x1.max(x2);
        let bottom = (y1 + h1).max(y2 + h2);
        Some((left, top, (right - left).max(1.0), bottom - top))
    }
}

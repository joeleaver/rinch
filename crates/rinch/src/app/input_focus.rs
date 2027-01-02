//! A text field taking focus: building its editing state from the DOM, and
//! adopting a value or selection the DOM changed while it is focused.

use super::*;

/// Replace `state`'s text with `new`, keeping each selection end at the same
/// UTF-16 offset (a browser's `selectionStart`), clamped to `new` — how Chrome
/// 153 moves the caret when a pristine textarea's default value changes
/// (#1186). An offset that falls inside a surrogate pair lands before it.
pub(super) fn replace_keeping_offsets(state: &mut EditableState<StringDocument>, new: &str) {
    let old = state.document.to_text();
    let utf16_at = |byte: usize| -> usize {
        let byte = byte.min(old.len());
        let byte = (0..=byte)
            .rev()
            .find(|&b| old.is_char_boundary(b))
            .unwrap_or(0);
        old[..byte].encode_utf16().count()
    };
    let byte_at = |units: usize| -> usize {
        let mut seen = 0;
        for (b, ch) in new.char_indices() {
            if seen + ch.len_utf16() > units {
                return b;
            }
            seen += ch.len_utf16();
        }
        new.len()
    };
    let anchor = byte_at(utf16_at(state.selection.anchor.0));
    let head = byte_at(utf16_at(state.selection.head.0));
    state.document = StringDocument::with_text(new);
    state.selection = Selection::new(anchor, head);
}

/// Convert a **UTF-16 code-unit** offset into `text` to a byte offset —
/// [`DomFocus::set_selection_range`](rinch_core::dom::DomFocus::set_selection_range)'s
/// unit, matching the DOM's own `setSelectionRange` (issue #552). `units`
/// past the text's end clamps to `text.len()`, as `byte_at` in
/// [`replace_keeping_offsets`] does for the same reason.
pub(crate) fn utf16_units_to_byte_offset(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (b, ch) in text.char_indices() {
        if seen + ch.len_utf16() > units {
            return b;
        }
        seen += ch.len_utf16();
    }
    text.len()
}

/// The [`Selection`] for a `[start, end)` byte range with the given
/// [`SelectionDirection`](rinch_core::dom::SelectionDirection) (issue #552):
/// `start`/`end` out of order are swapped first, as a browser's own
/// `setSelectionRange` does, then `Backward` puts the anchor at the high end
/// and the head at the low end, `Forward`/`None` the other way around (see
/// `SelectionDirection`'s doc comment for why `None` is not distinguished from
/// `Forward` here).
pub(super) fn selection_for_range(
    direction: rinch_core::dom::SelectionDirection,
    start_byte: usize,
    end_byte: usize,
) -> Selection {
    let lo = start_byte.min(end_byte);
    let hi = start_byte.max(end_byte);
    match direction {
        rinch_core::dom::SelectionDirection::Backward => Selection::new(hi, lo),
        _ => Selection::new(lo, hi),
    }
}

impl RinchApp {
    /// Programmatically focus an element by node ID (`request_focus` /
    /// `NodeHandle::focus()` land here).
    ///
    /// For a text field ([`Self::node_takes_text_focus`]: a text control by
    /// its element, or a `data-oninput` control), sets up the full input
    /// focus state (handler ID if any, editable state, cursor) — the programmatic equivalent of
    /// clicking it. For a generic `tabindex >= 0` node, takes Node focus
    /// through the arbiter (issue #228). Programmatic focus is not
    /// keyboard-driven, so it does not set the `:focus-visible` ring.
    ///
    /// A text field scrolls its caret into view, as a browser's `focus()` and
    /// Tab do. A press that gives it the keyboard uses
    /// [`Self::focus_from_press`], which does not.
    pub(crate) fn try_focus_input(&mut self, node_id: u64) {
        self.focus_node_with(node_id, true);
    }

    /// [`Self::try_focus_input`] for a pointer press that places no caret: a
    /// text field takes the keyboard with its selection and its scroll offset
    /// as they are. The press aims at what is on screen, so the text must not
    /// move under it: scrolled to its caret, a `<textarea>` pressed on its own
    /// scrollbar had its thumb gone from under the pointer (#3980). The next
    /// key that edits or moves the caret reveals it. (Chrome 159 scrolls
    /// nothing at the press either.)
    pub(super) fn focus_from_press(&mut self, node_id: u64) {
        self.focus_node_with(node_id, false);
    }

    fn focus_node_with(&mut self, node_id: u64, reveal_caret: bool) {
        let Some(doc) = &self.doc else { return };
        let d = doc.borrow();
        let Some(node) = d.tree.get(node_id) else {
            return;
        };

        // A disabled control takes no focus at all, programmatic included, and
        // an `<input>` is no exception (issue #315) — the check sits above the
        // branch so it covers the input and generic-node paths alike.
        if Self::node_is_disabled_in_tree(&d.tree, node_id) {
            return;
        }

        // A rich-text editor's container (`EditorHandle::focus`, or a
        // `NodeHandle::focus` on the container): take the keyboard as a press
        // in it does — through the arbiter, which tears the previous owner
        // down — but leave the selection where it is, and ask for no scroll
        // (`EditorHandle::scroll_into_view` is the app's to ask for); a caret
        // scroll the handle already owes is performed by the caret pass. The
        // overlay pass draws its caret or highlight; its layout is current or
        // the next frame's resolve makes it so, as after a click.
        #[cfg(feature = "windowing")]
        if crate::editor::editor_for_doc(d.doc_key(), node_id).is_some() {
            drop(d);
            self.set_focus_target(FocusTarget::Editor(node_id));
            self.editor_goal_x = None;
            self.refresh_editor_overlays();
            self.scene_dirty = true;
            return;
        }

        // Route by **tag** first, `data-oninput` second (issue #424). A
        // `<select>` with a change handler writes `data-oninput` like any other
        // control an app listens to, and branching on the attribute alone
        // installed an `EditableState` over the select's `value` — Tab onto it
        // made it a typable text field. A text control the app does not
        // listen to is a text field too (#2585). See `node_takes_text_focus`.
        if !Self::node_takes_text_focus(node) {
            // Any effective tabindex makes a node programmatically focusable —
            // including negative ones: `tabindex="-1"` is the standard
            // focusable-but-not-tabbable idiom (`element.focus()` into a
            // just-opened dialog), and only the Tab collector excludes it. The
            // tag-implied ones (issue #252) count too, which is how a focused
            // `<select>` lands here as `FocusTarget::Node` — closed, like a
            // browser, and opened by Enter/Space/Alt+Down.
            // (Disabled was already refused above, for both branches.)
            let focusable = Self::effective_tabindex(node).is_some();
            drop(d);
            if focusable {
                // Deferred for the same reason the input path below defers its
                // commit: the blurred owner's callback is user code and must
                // not run before this node's DOM focus is installed.
                let (changed, work) = self.set_focus_target_deferred(FocusTarget::Node(node_id));
                if let Some(doc) = &self.doc {
                    doc.borrow_mut().update_focus(Some(node_id));
                }
                self.scene_dirty = true;
                Self::fire_focus_work(work);
                // Only a real transition is a gain: re-focusing the node that
                // already holds the claim must not announce a second
                // `on_focus_gained` with no `on_focus_lost` between them.
                if changed {
                    self.notify_node_focus_gained(node_id);
                }
            }
            return;
        }
        let Some(handler_id) = Self::text_field_handler(node) else {
            return;
        };
        let value = rinch_dom::form_control::control_value(&d.tree.nodes, node_id)
            .map(|v| v.into_owned())
            .unwrap_or_default();
        // The selection the control shows when it gains the keyboard is the
        // one `NodeHandle::selection_range()` reads for it now (issue #1678):
        // a range set on it before focus, the one it had when it last lost
        // the keyboard, the end after a `value` write, else the start — as a
        // browser's `focus()` keeps the control's own selection.
        let kept_selection =
            rinch_core::dom::DomFocus::text_selection_range(&*d, rinch_core::dom::NodeId(node_id));
        drop(d);

        // Take input focus through the arbiter (tears down a prior surface / CE /
        // editor / different input; re-focusing the same input is a no-op). The
        // blurred input's change commit is deferred until this input's state is
        // installed below — the handler is user code and may rewrite the very
        // input being focused (#244 review).
        let (focus_changed, work) = self.set_focus_target_deferred(FocusTarget::Input(node_id));

        // Move DOM `:focus` too, like the generic-node branch above — the
        // programmatic path has no mousedown to do it, and the Node teardown
        // may just have blurred the previous holder, so skipping this would
        // leave the newly focused input matching no `:focus` CSS at all.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().update_focus(Some(node_id));
        }

        // Same as the click path: re-focusing the already-focused input must not
        // let a pending programmatic write pass for a user edit (issue #238).
        self.adopt_focused_input_value_from_dom();
        self.focused_input_handler_id = handler_id;
        self.focused_input_value = value.clone();
        self.focused_input_node_id = Some(node_id);
        if focus_changed {
            // A fresh gesture: snapshot the commit baseline (issue #226) —
            // re-focusing the already-focused input continues its gesture.
            self.focused_input_baseline = value.clone();
        }

        // Create EditableState with the control's own selection (above) —
        // a `set_selection_range()`/`select()` that reached it before it was
        // focused (issue #552) included, as a browser's own pre-armed
        // `setSelectionRange()` shows the first time the control is focused.
        // A control with no readable selection (`email`, `number`) gets the
        // caret at the end.
        self.pending_text_selection.remove(&node_id);
        let mut state = EditableState::new(StringDocument::with_text(&value));
        state.selection = match kept_selection {
            Some((start, end, direction)) => {
                let start_byte = utf16_units_to_byte_offset(&value, start);
                let end_byte = utf16_units_to_byte_offset(&value, end);
                selection_for_range(direction, start_byte, end_byte)
            }
            None => Selection::cursor(value.len()),
        };
        self.focused_input_state = Some(state);
        if reveal_caret {
            self.sync_input_cursor_to_dom();
        } else {
            self.write_input_cursor_to_dom();
        }
        self.scene_dirty = true;

        // Installation complete: fire the blurred input's commit, then adopt
        // any rewrite its handler made to this input (a no-op when the DOM
        // value already matches).
        let commit_fired = Self::fire_focus_work(work);
        if commit_fired {
            self.adopt_focused_input_value_from_dom();
            self.focused_input_baseline = self.focused_input_value.clone();
        }
    }

    /// Adopt a programmatic `value` write to the focused `<input>` into the
    /// editable state (issue #238).
    ///
    /// Every write that is not the runtime's own — a `value_fn` effect, a
    /// normalizing `oninput`, a swatch pick, a timer — goes through the
    /// `DomDocument` trait and lands only on the attribute paint reads. The
    /// keystrokes edit `focused_input_state`, so without this the next key
    /// edits stale text and `sync_input_cursor_to_dom` paints it back over
    /// the write. Called after every edit command's dispatch, at the IME
    /// commit/cancel, at the commit boundaries that used to rebuild the
    /// state, and once per frame resolve; a string compare when nothing
    /// changed.
    ///
    /// The text is spliced in place (`EditableState::adopt_text`) — never
    /// rebuilt — and the selection is mapped through the rewrite so the caret
    /// keeps its logical place.
    ///
    /// A write adopted here **clears the field's undo and redo history**, as a
    /// browser does for any script write to `.value` (measured in Chrome 153;
    /// issue #288): it is not the user's edit, so undo must not bring back the
    /// text an app cleared after a submit. The one exception is the rewrite a
    /// field's own `oninput` makes in answer to a keystroke, which
    /// `handle_input_edit_command` adopts through
    /// [`Self::adopt_focused_input_rewrite_from_dom`] and folds into that
    /// keystroke's undo step. While an IME
    /// composition is in flight the write is deferred (moving the caret under
    /// the composition would corrupt it) and applied when it ends.
    ///
    /// The `data-onchange` baseline (issue #226) follows the browser's dirty
    /// flag: a write that lands before any user edit in this gesture moves the
    /// baseline with the value, so a purely programmatic change never commits;
    /// a write after a user edit leaves the baseline, so the gesture still
    /// commits — with the rewritten text.
    pub(crate) fn adopt_focused_input_value_from_dom(&mut self) {
        self.adopt_focused_input_dom_value(false);
    }

    /// [`Self::adopt_focused_input_value_from_dom`] for the rewrite a field's
    /// `oninput` made in answer to the command being dispatched: recorded on
    /// the undo stack rather than clearing it, so the caller can fold it into
    /// the command's step (issue #288).
    pub(super) fn adopt_focused_input_rewrite_from_dom(&mut self) {
        self.adopt_focused_input_dom_value(true);
    }

    pub(super) fn adopt_focused_input_dom_value(&mut self, keeps_history: bool) {
        let FocusTarget::Input(node_id) = self.focus_target else {
            return;
        };
        let Some(doc) = &self.doc else { return };
        // Compare before cloning: this runs once per frame for as long as any
        // field holds focus, and the common case is "nothing was written".
        let dom_value = {
            let d = doc.borrow();
            if d.tree.get(node_id).is_none() {
                return;
            }
            // Through `control_value`, as focus read it (#1159). A textarea
            // whose `value` attribute is removed holds "" and stays dirty
            // (#1222), as rinch-web's does; it does not return to its text
            // children.
            let dom =
                rinch_dom::form_control::control_value(&d.tree.nodes, node_id).unwrap_or_default();
            let dom: &str = dom.as_ref();
            if dom == self.focused_input_value && self.focused_input_deferred_value.is_none() {
                return;
            }
            dom.to_string()
        };
        if self.focused_input_preedit.is_some() {
            // Composition in flight: hold the write; the latest one wins.
            if dom_value != self.focused_input_value {
                self.focused_input_deferred_value = Some(dom_value);
                // Hold the write back from the DOM as well, not just from the
                // engine. The painter splices the preedit into the `value`
                // attribute at the `data-cursor-pos` offset, and those caret
                // attributes still index the *engine* text — a `value` the
                // offsets don't index draws the composition in the wrong place
                // and, when the offset lands inside a multi-byte char, panics
                // the slice. Restoring the engine text keeps the node coherent
                // until the composition ends; this also matches the web
                // backend, where a deferred write never reaches `.value`.
                self.sync_input_cursor_to_dom();
            }
            // NOTE: an app write that happens to equal the engine text cannot be
            // told apart from the restore above, so it does not cancel an
            // outstanding deferral. Every write that actually differs does
            // replace it, so "the latest write wins" holds for all of them.
            return;
        }
        let value = self
            .focused_input_deferred_value
            .take()
            .unwrap_or(dom_value);
        if value == self.focused_input_value {
            return;
        }
        let pristine_textarea = self.doc.as_ref().is_some_and(|doc| {
            doc.borrow()
                .tree
                .get(node_id)
                .is_some_and(rinch_dom::form_control::is_pristine_textarea)
        });
        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        if pristine_textarea {
            // The children changed under a field nobody has edited: its
            // default value moved, and with it the value. Chrome 153 keeps
            // the selection's offsets (in UTF-16 units), clamped to the new
            // text, where a `value` write maps them through the rewrite
            // (#1186).
            replace_keeping_offsets(state, &value);
        } else {
            state.adopt_text(&value);
        }
        if !keeps_history {
            state.undo_stack.clear();
        }
        if self.focused_input_value == self.focused_input_baseline {
            self.focused_input_baseline = value.clone();
        }
        self.focused_input_value = value;
        self.sync_input_cursor_to_dom();
        self.scene_dirty = true;
    }

    /// Update the DOM `value` attribute on the focused input element.
    ///
    /// This keeps the DOM in sync with the accumulated text so that
    /// subsequent clicks re-read the correct value, and the renderer
    /// paints the current text.
    pub(super) fn update_focused_input_dom_value(&self, handler_id: usize, value: &str) {
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            // Find the node ID first (immutable scan)
            let target_id = d.tree.nodes.iter().find_map(|(id, node)| {
                node.attributes()
                    .get("data-oninput")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&h| h == handler_id)
                    .map(|_| id)
            });
            // Then mutate with the known ID
            if let Some(node_id) = target_id {
                if let Some(node) = d.tree.nodes.get_mut(node_id) {
                    node.write_live_value(value);
                    node.dirty.insert(rinch_dom::DirtyFlags::PAINT);
                }
                d.tree.damage.paint_dirty_nodes.push(node_id);
                d.tree.invalidation.dirty_nodes.insert(node_id);
                d.note_field_value_changed(node_id);
            }
        }
    }
}

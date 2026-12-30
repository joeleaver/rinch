//! The focused text field's selection and clipboard commands: select all,
//! select word, copy, cut, paste, undo and redo.

use super::*;

/// The word around a caret, as `(start, end)` byte offsets, or `None` when
/// the caret touches no word character on either side. A word character is a
/// letter, digit or `_`; a caret *between* two characters belongs to the word
/// on either side of it (the right one first), so a caret at a word's start or
/// end selects that word rather than its neighbour. The word is the rich
/// editor's ([`rinch_words::text_word_at`], #1619): `3.14` and `don't` are one
/// word, `foo-bar` two. `caret` is clamped to the text and snapped back to a
/// char boundary.
pub(crate) fn word_around(text: &str, caret: usize) -> Option<(usize, usize)> {
    rinch_words::text_word_at(text, caret)
}

impl RinchApp {
    /// Select all, in the focused field or, with none, of the read-only text a
    /// selection is in; with no selection either, of the page's if `page` says
    /// so (`text_selection_all`).
    ///
    /// This and the commands below answer whether the chord was used
    /// (`RinchApp::key_down_unused`, #3075): a focused field owns it, whatever
    /// it finds to do; with none it is used only when it acted.
    pub(super) fn handle_select_all(&mut self, page: bool) -> bool {
        if self.live_focused_input_handler().is_none() {
            return self.select_all_text(page);
        }
        self.handle_input_edit_command(EditCommand::SelectAll);
        true
    }

    /// Select the word around the focused field's caret — the platform
    /// convention for a long press on Android (issue #813) — and say whether
    /// there was one. A caret on whitespace or punctuation, or in an empty
    /// field, selects nothing and stays where the press put it, which is what
    /// leaves an empty field showing only Paste. A read-only field still
    /// selects: selecting is not a mutation. A selection that already exists
    /// is kept — the seam's caret rule keeps it for a press inside it, and a
    /// long press on a selection is a request to act on it, not to shrink it
    /// to one word.
    ///
    /// Not an `EditCommand`: `SelectWordLeft`/`SelectWordRight` extend from
    /// the caret in one direction, and a caret sitting at the *start* of a
    /// word would have `MoveWordLeft` walk into the previous word first.
    /// `word_around` is the boundary rule, on its own so it can be pinned.
    pub fn select_word_at_caret(&mut self) -> bool {
        if self.live_focused_input_handler().is_none() {
            return false;
        }
        self.adopt_focused_input_value_from_dom();
        let Some(state) = self.focused_input_state.as_mut() else {
            return false;
        };
        // A press inside an existing selection keeps it (the seam's caret
        // rule), and that selection is what the toolbar acts on.
        if state.selection.anchor != state.selection.head {
            return true;
        }
        let text = state.document.to_text();
        let Some((start, end)) = word_around(&text, state.selection.head.offset()) else {
            return false;
        };
        state.selection = Selection::new(start, end);
        self.sync_input_cursor_to_dom();
        true
    }
    /// Copy the focused field's selection or, with no field, the page's: only
    /// one of them exists (`selection_owner`). An editor's is `editor_copy`.
    pub(super) fn handle_copy(&mut self) -> bool {
        if self.live_focused_input_handler().is_none() {
            return self.copy_text_selection();
        }
        self.handle_input_edit_command(EditCommand::Copy);
        true
    }
    /// Paste the clipboard's text into the focused `<input>`/`<textarea>`.
    ///
    /// **Asynchronous** (issue #328), as the editor's paste has been since
    /// #149. Reading the clipboard is a request to another process; against a
    /// hung X11 selection owner arboard waits up to four seconds, and this
    /// read used to happen on the UI thread — no repaint, no input, for that
    /// long. Now the read runs on the clipboard worker and the insertion is
    /// [deferred work](Self::run_deferred_work) that runs with the app when it
    /// answers (`complete_input_paste`). Answers whether a read was
    /// started: the field is unchanged when this returns either way.
    ///
    /// A **read-only** field starts no read at all, as a read-only editor
    /// does: the insertion would be refused, and a read is not free to make
    /// and discard (a four-second worst case, a clipboard-access prompt on
    /// some platforms). Neither does a field whose handler has gone or that
    /// has become disabled.
    ///
    /// The chord, the built-in context menu's Paste and a shell's toolbar
    /// (`perform_text_edit`, Android's floating toolbar) all come here.
    pub(crate) fn handle_paste(&mut self) -> bool {
        #[cfg(feature = "clipboard")]
        {
            if self.live_focused_input_handler().is_none() || self.focused_input_is_readonly() {
                return false;
            }
            let Some(node_id) = self.focused_input_node_id else {
                return false;
            };
            let epoch = self.focus_epoch;
            let sender = self.app_work_sender();
            crate::clipboard::paste_text_async(move |result| {
                // Sent whatever the read answered, so the completion — not
                // this worker-side closure — is the one place that decides.
                let text = result.unwrap_or_default();
                sender.send(move |app: &mut RinchApp| {
                    app.complete_input_paste(node_id, epoch, text);
                });
            });
            true
        }
        #[cfg(not(feature = "clipboard"))]
        {
            false
        }
    }

    /// The completion of [`Self::handle_paste`], on the main thread, once the
    /// read answered.
    ///
    /// The browser's rule for where it lands: the field's **current**
    /// selection, if the field that asked still holds the keyboard in the
    /// same focus gesture (`focus_epoch`), and nowhere otherwise. Focus that
    /// moved while the read was in flight — to another field, away and back,
    /// or off the page's controls — drops the paste rather than aiming it at
    /// something the user never pasted into. Everything else is the ordinary
    /// edit path's: a field that became read-only refuses it, a disabled one
    /// loses the keyboard (#315), a value the app wrote meanwhile is adopted
    /// first (#238), and the paste plus its `oninput`'s rewrite is one undo
    /// step (#288).
    #[cfg(feature = "clipboard")]
    pub(crate) fn complete_input_paste(&mut self, node_id: u64, epoch: u64, text: String) {
        if text.is_empty()
            || self.focus_target != FocusTarget::Input(node_id)
            || self.focus_epoch != epoch
        {
            return;
        }
        self.handle_input_edit_command(EditCommand::Paste(text));
    }
    pub(super) fn handle_cut(&mut self) -> bool {
        let field = self.live_focused_input_handler().is_some();
        self.handle_input_edit_command(EditCommand::Cut);
        field
    }
    // Refused while an IME composition is shown: the preedit sits at the
    // caret in the engine's text, and undo would move the text under it, so
    // the commit would land somewhere the user never composed.
    pub(super) fn handle_undo(&mut self) -> bool {
        self.replay_history(EditCommand::Undo)
    }
    pub(super) fn handle_redo(&mut self) -> bool {
        self.replay_history(EditCommand::Redo)
    }
    fn replay_history(&mut self, command: EditCommand) -> bool {
        let field = self.live_focused_input_handler().is_some();
        if self.focused_input_preedit.is_none() {
            self.handle_input_edit_command(command);
        }
        field
    }
}

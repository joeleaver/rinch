//! The text context menu's spelling rows (#2862, stage 3): the misspelled
//! word a context press selected, its suggestions as they arrive, and the
//! Suggestion / Add to dictionary actions.

use super::text_context_menu::*;
use super::*;

impl RinchApp {
    /// [`TextEditState::spelling`]: the misspelled word the last context
    /// gesture selected, while it is still the selection and still marked.
    pub(super) fn live_spelling(&self) -> Option<TextSpelling> {
        let t = self.live_spell_target()?;
        Some(TextSpelling {
            word: t.word.clone(),
            suggestions: t.suggestions.clone(),
            suggestions_pending: t.pending,
            can_add_to_dictionary: t.add,
            show_no_suggestions: t.no_row,
        })
    }

    pub(super) fn live_spell_target(&self) -> Option<&SpellTarget> {
        let t = self.text_spell.as_ref()?;
        if t.target != self.focus_target {
            return None;
        }
        match t.target {
            FocusTarget::Input(id) => {
                let state = self.focused_input_state.as_ref()?;
                if state.selection.start().0 != t.range.start
                    || state.selection.end().0 != t.range.end
                {
                    return None;
                }
                let text = state.document.to_text();
                (text.get(t.range.clone()) == Some(t.word.as_str())
                    && self.spell_misspelling_at(id, t.range.start, &text) == Some(t.range.clone()))
                .then_some(t)
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
                let selection = handle.selection();
                let m = handle.misspelling_at(rinch_editor_core::Pos(t.range.start))?;
                (selection.from().0 == t.range.start
                    && selection.to().0 == t.range.end
                    && m.from.0 == t.range.start
                    && m.to.0 == t.range.end
                    && m.word == t.word)
                    .then_some(t)
            }
            _ => None,
        }
    }

    /// After the caret rule in a field: a press at byte `offset` of a word
    /// the spellchecker marked selects the word (Chrome's rule), unless the
    /// press kept a selection that is something else (a press inside a wider
    /// selection keeps it and offers no spelling, as in Chrome), and starts
    /// its suggestions.
    pub(super) fn spell_select_in_input(&mut self, node_id: u64, offset: usize) {
        if self.spelling.is_empty() {
            return;
        }
        let Some(state) = self.focused_input_state.as_ref() else {
            return;
        };
        let text = state.document.to_text();
        let Some(range) = self.spell_misspelling_at(node_id, offset, &text) else {
            return;
        };
        let (start, end) = (state.selection.start().0, state.selection.end().0);
        if !state.selection.is_cursor() && (start, end) != (range.start, range.end) {
            return;
        }
        let word = text[range.clone()].to_owned();
        if let Some(state) = self.focused_input_state.as_mut() {
            state.selection = Selection::new(range.start, range.end);
        }
        self.sync_input_cursor_to_dom();
        self.scene_dirty = true;
        self.text_spell = self.new_spell_target(FocusTarget::Input(node_id), range, word);
    }

    /// The editor's half of [`Self::spell_select_in_input`].
    #[cfg(feature = "windowing")]
    pub(super) fn spell_select_in_editor(&mut self, container: u64, press: &EditorContextPress) {
        let Some(EditorPressAt::Pos(pos)) = press.at else {
            return;
        };
        let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) else {
            return;
        };
        let Some(m) = handle.misspelling_at(pos) else {
            return;
        };
        let selection = handle.selection();
        if !selection.is_empty() && (selection.from(), selection.to()) != (m.from, m.to) {
            return;
        }
        handle.set_selection(rinch_editor_core::Selection::text(m.from, m.to));
        self.text_spell =
            self.new_spell_target(FocusTarget::Editor(container), m.from.0..m.to.0, m.word);
    }

    /// The word's menu entry, its suggestions asked for. They are computed on
    /// the one suggestion thread ([`rinch_spell::runtime::suggest`], which
    /// drops a request a newer one supersedes, so repeated presses never pile
    /// up), and the press waits up to
    /// [`menu_suggest_wait_ms`](rinch_spell::runtime::SpellcheckConfig::menu_suggest_wait_ms)
    /// for them; later ones arrive through the app's inbox
    /// ([`Self::text_spell_arrived`]). Under inline jobs (tests, wasm) they are
    /// computed here.
    pub(super) fn new_spell_target(
        &mut self,
        target: FocusTarget,
        range: std::ops::Range<usize>,
        word: String,
    ) -> Option<SpellTarget> {
        let session = rinch_spell::runtime::session()?;
        self.text_spell_requests += 1;
        let request = self.text_spell_requests;
        let max = session.menu_suggestions();
        let checker = session.loaded_checker().filter(|_| max > 0);
        let (suggestions, pending) = match checker {
            None => (Vec::new(), false),
            Some(checker) => {
                let (tx, rx) = std::sync::mpsc::channel();
                let sender = self.app_work_sender();
                rinch_spell::runtime::suggest(checker, word.clone(), max, move |found| {
                    // Inline, the receiver below takes it and the inbox copy
                    // finds the target no longer pending.
                    let _ = tx.send(found.clone());
                    sender.send(move |app| app.text_spell_arrived(request, found));
                });
                let wait =
                    std::time::Duration::from_millis(u64::from(session.menu_suggest_wait_ms()));
                match rx.recv_timeout(wait) {
                    Ok(found) => (found, false),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (Vec::new(), true),
                    // Superseded unrun (another window's press): none.
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => (Vec::new(), false),
                }
            }
        };
        Some(SpellTarget {
            target,
            range,
            word,
            suggestions,
            pending,
            request,
            add: session.menu_add_to_dictionary(),
            no_row: session.menu_no_suggestions_row(),
        })
    }

    /// Suggestions that took longer than the press's wait arrived: fill them
    /// in, and redraw the menu that is waiting for them.
    pub(crate) fn text_spell_arrived(&mut self, request: u64, found: Vec<String>) {
        let Some(t) = self.text_spell.as_mut() else {
            return;
        };
        if t.request != request || !t.pending {
            return;
        }
        t.suggestions = found;
        t.pending = false;
        if let Some(open) = &self.open_text_menu
            && open.spell_request == Some(request)
        {
            let ((x, y), (w, h)) = (open.at, open.viewport);
            // The row the user had arrowed or pointed onto stays highlighted
            // (by its action: the new rows shift its place).
            let kept = open.highlighted.map(|i| open.items[i].action);
            self.open_text_context_menu(x, y, w, h);
            let at = kept.and_then(|action| {
                self.open_text_menu
                    .as_ref()?
                    .items
                    .iter()
                    .position(|r| r.action == action && r.enabled)
            });
            if at.is_some() {
                self.set_text_menu_highlight(at);
                self.resolve_and_repaint(w, h);
            }
        }
    }

    /// [`TextEditAction::Suggestion`]: the word is selected (the spelling
    /// state says so), so the suggestion goes in as typed text replacing the
    /// selection, through the path a typed key takes: one undo step, `oninput`
    /// (the field) or `on_change` (the editor), the caret after it, and the
    /// word's mark dropped by the edit itself.
    pub(super) fn replace_misspelling(&mut self, index: usize) -> Vec<AppAction> {
        let Some(t) = self.live_spell_target() else {
            return Vec::new();
        };
        let Some(replacement) = t.suggestions.get(index).cloned() else {
            return Vec::new();
        };
        let target = t.target;
        self.text_spell = None;
        match target {
            FocusTarget::Input(_) => {
                self.handle_input_edit_command(EditCommand::InsertText(replacement));
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                if let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) {
                    handle.insert_text(&replacement);
                }
                self.refresh_editor_overlays();
            }
            _ => return Vec::new(),
        }
        self.scene_dirty = true;
        vec![AppAction::RequestRedraw]
    }

    /// [`TextEditAction::AddToDictionary`]: the word joins the personal
    /// dictionary; every mark of it goes now, in every field (here) and every
    /// editor (their own listeners). The selection stays, as in Chrome.
    pub(super) fn add_misspelling_to_dictionary(&mut self) -> Vec<AppAction> {
        let Some(word) = self
            .live_spell_target()
            .filter(|t| t.add)
            .map(|t| t.word.clone())
        else {
            return Vec::new();
        };
        self.text_spell = None;
        if !rinch_spell::runtime::add_to_dictionary(&word) {
            return Vec::new();
        }
        self.spell_words_accepted();
        #[cfg(feature = "windowing")]
        self.refresh_editor_overlays();
        self.scene_dirty = true;
        vec![AppAction::RequestRedraw]
    }
}

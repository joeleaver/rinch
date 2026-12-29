//! IME composition: preedit, commit and surrounding-text deletion.

use super::*;

impl EditorHandle {
    /// Show the IME composition string `text` as a transient overlay at the caret
    /// (never inserted into the document). An empty `text` clears the overlay.
    /// `cursor` is the candidate cursor within `text`; the overlay ignores it for
    /// now (the platform candidate box is placed from the model caret instead). A
    /// no-op before mount.
    ///
    /// A [read-only](Self::set_read_only) editor, or one frozen by a collaboration
    /// freeze ([`Self::collab_oversized_tables`]), shows no composition: the commit it
    /// would lead to is refused, so the overlay would be text that can never land.
    pub fn ime_set_preedit(&self, text: &str, _cursor: Option<(usize, usize)>) {
        let mut core = self.core_mut();
        let text = if core.locked() { "" } else { text };
        if let Some(view) = core.view.as_mut() {
            view.set_preedit(text);
        }
    }

    /// Whether an IME composition (preedit) is being shown: the input method
    /// owns the keyboard until it commits or cancels, so the platform runtime
    /// offers a key to no app hook meanwhile ([`offer_key`](Self::offer_key)
    /// answers `false`, and the app-wide key listeners are not asked). `false`
    /// before mount.
    pub fn is_composing(&self) -> bool {
        self.core()
            .view
            .as_ref()
            .is_some_and(RinchDomEditorView::is_composing)
    }

    /// Clear the IME composition overlay without inserting anything (composition
    /// cancelled / disabled). A no-op before mount.
    pub fn ime_clear_preedit(&self) {
        if let Some(view) = self.core_mut().view.as_mut() {
            view.set_preedit("");
        }
    }

    /// End a composition in progress as a commit: the text being composed goes into
    /// the document this editor holds **now**, as one ordinary edit
    /// ([`on_change`](Self::on_change) fires), and the platform's input method is
    /// made to drop it, so it is not delivered a second time.
    ///
    /// Answers whether a composition was in progress. When nothing is being composed,
    /// or before the editor is mounted, it answers `false` and does nothing: no edit, no
    /// `on_change`, no change of focus or selection, and the input method is left alone.
    ///
    /// The composing text is in no document until its composition ends, so call
    /// this before reading the document to save it, and before
    /// [`load_doc`](Self::load_doc) puts another in its place (a load drops a
    /// composition still in progress: its text belongs to neither the new document
    /// nor, by then, the old one). The platform calls it itself for a press
    /// anywhere, for the keyboard leaving the editor or the window, and for the
    /// window closing.
    ///
    /// - **Desktop** (Linux, Windows, macOS) inserts the text on the spot, and
    ///   restarts the input method at the end of the event-loop turn. The text is the
    ///   composition as shown: a candidate not yet chosen goes in as it was typed.
    /// - **Embedded** (`RinchContext`) inserts it the same way; the host restarts its
    ///   input method by applying what `take_ime_change` answers.
    /// - **Web** has the browser end it (`compositionend`) by blurring and
    ///   refocusing the editor's capture textarea, during the call; the text is what
    ///   the browser commits, and the editor keeps the keyboard.
    ///
    /// Call it with no signal or model borrow held: it runs the app's hooks.
    pub fn finish_composition(&self) -> bool {
        let ended = {
            let core = self.core();
            core.view.as_ref().and_then(|view| {
                let text = view.preedit()?.to_string();
                Some((view.container().node_id().0, view.doc_key(), text))
            })
        };
        let Some((container, doc_key, text)) = ended else {
            return false;
        };
        if let Some(blur) = crate::registry::blur_handler() {
            blur(container);
            self.focus();
            return true;
        }
        // Noted before the insert: its hooks may ask about the composition.
        crate::registry::note_composition_ended(doc_key, text.clone());
        self.ime_commit(&text);
        true
    }

    /// Commit composed `text`: clear the preedit overlay, then insert the text at
    /// the selection as one ordinary edit (so it joins the undo history like
    /// typing). An empty commit just clears the overlay.
    pub fn ime_commit(&self, text: &str) {
        if let Some(view) = self.core_mut().view.as_mut() {
            view.set_preedit("");
        }
        if !text.is_empty() {
            self.insert_text(text);
        }
    }

    /// Delete `before` characters before the caret and `after` after it — the
    /// surrounding-text edit some IMEs use to recompose. Clears any preedit first,
    /// then deletes the clamped `[head - before, head + after)` range in one edit.
    /// A defensive no-op if the range is empty or the delete is invalid (e.g. it
    /// would cross a block boundary the schema rejects). Only reached once a backend
    /// advertises surrounding-text support.
    pub fn ime_delete_surrounding(&self, before: usize, after: usize) {
        if let Some(view) = self.core_mut().view.as_mut() {
            view.set_preedit("");
        }
        if before == 0 && after == 0 {
            return;
        }
        self.dispatch(
            |state| {
                let head = state.selection.head().0;
                let from = head.saturating_sub(before);
                let to = (head + after).min(state.doc.content().size());
                if from >= to {
                    return None;
                }
                // Through the selection delete, so a range across a cell's
                // edge (fitted since #1930) gets the table repair the other
                // delete paths get (#1847).
                let mut tr = state.tr();
                tr.set_selection(Selection::text(Pos(from), Pos(to)));
                tr.delete_selection().ok()?;
                Some(tr)
            },
            true,
        );
    }
}

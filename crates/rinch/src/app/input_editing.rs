//! Editing the focused `<input>` or `<textarea>`: typed text, Backspace,
//! Enter, the edit commands, and keeping the field's DOM attributes in step
//! with its editing state.

use super::*;

impl RinchApp {
    // ── Input keyboard handling ─────────────────────────────────────────
    // Routes editing commands through EditableState<StringDocument> for
    // proper cursor tracking, selection, and undo support.

    /// The focused input's handler id, **if its handler is still registered**.
    ///
    /// Disposing a scope frees the event handlers it owns (issue #141), so this
    /// cached id dangles the instant the focused `<input>`'s branch is torn down
    /// — a modal closing, an `if` flipping, a `for` item being removed. Every
    /// consumer below then fails silently: `dispatch_input_event` returns a
    /// `false` nobody reads, `update_focused_input_dom_value` matches no node so
    /// the DOM stops tracking `focused_input_value`, and the window keeps IME
    /// enabled for an element that no longer exists.
    ///
    /// So a miss self-heals by dropping focus entirely, mirroring what
    /// `FocusTarget::Editor` already does when its container is unmounted. That
    /// also clears `focused_input_node_id`, which matters: it is a slab index,
    /// and a recycled one would aim the caret/value attribute writes at an
    /// unrelated element.
    ///
    /// A **disabled** field is inert here too, and that is the third leg of
    /// issue #315. The focus-side fixes (the Tab collector, the mousedown
    /// claim) stop you *reaching* a field that was disabled when you got there;
    /// only this one covers a field that goes disabled **while focused** — a
    /// reactive `disabled` prop re-rendering under a live caret — which would
    /// otherwise stay fully typable. Every key command funnels through
    /// [`Self::handle_input_edit_command`] or lands here directly
    /// ([`Self::handle_enter`]'s commit), so one guard covers them all.
    ///
    /// The claim is **released**, through
    /// [`Self::release_focus_for_disabled`] — which is what a browser does
    /// (focus moves to the body) — but without the `data-onchange` commit a
    /// normal blur would fire, because a control going disabled is not the
    /// user committing an edit. Keeping an inert claim instead would leave a
    /// `:focus` ring on a control that owns no keyboard, keep the OS IME
    /// enabled and its candidate box parked on it (`ime_state` reports
    /// `enabled: true` for any `FocusTarget::Input`), and keep
    /// `has_focused_input()` answering `true`, which is what an embed host
    /// routes its keyboard on.
    ///
    /// Must be called with no outstanding borrow of `self.doc` — `set_focus_target`
    /// writes DOM attributes.
    ///
    /// The answer is the field's `oninput` handler, itself an `Option`: a text
    /// control the app does not listen to (issue #2585) is a live field with
    /// no handler, `Some(None)`. Having no handler to probe, its liveness is
    /// its node's: still in the tree and still a text field with no
    /// `data-oninput` — what a recycled slot would not be.
    pub(super) fn live_focused_input_handler(&mut self) -> Option<Option<usize>> {
        let node_id = self.focused_input_node_id?;
        match self.focused_input_handler_id {
            Some(handler_id) => {
                if !events::has_input_handler(events::EventHandlerId(handler_id)) {
                    tracing::debug!(
                        "focused input handler {handler_id} was freed with its scope; dropping focus"
                    );
                    self.set_focus_target(FocusTarget::None);
                    return None;
                }
            }
            None => {
                let still_a_field = self.doc.as_ref().is_some_and(|doc| {
                    let d = doc.borrow();
                    d.tree.get(node_id).and_then(Self::text_field_handler) == Some(None)
                });
                if !still_a_field {
                    tracing::debug!(
                        "focused text field {node_id} is no longer one; dropping focus"
                    );
                    self.set_focus_target(FocusTarget::None);
                    return None;
                }
            }
        }
        if self.focused_input_is_disabled() {
            self.release_focus_for_disabled();
            return None;
        }
        Some(self.focused_input_handler_id)
    }

    /// Whether the field currently holding the input claim is disabled — by its
    /// own attribute or by an enclosing `<fieldset disabled>`.
    pub(super) fn focused_input_is_disabled(&self) -> bool {
        let Some(node_id) = self.focused_input_node_id else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        Self::node_is_disabled_in_tree(&d.tree, node_id)
    }

    /// Whether the field currently holding the input claim is read-only.
    pub(super) fn focused_input_is_readonly(&self) -> bool {
        let Some(node_id) = self.focused_input_node_id else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        d.tree.get(node_id).is_some_and(Self::node_is_readonly)
    }

    /// Central dispatch: execute an EditCommand on the focused input's EditableState.
    pub(super) fn handle_input_edit_command(&mut self, cmd: EditCommand) {
        let Some(handler_id) = self.live_focused_input_handler() else {
            return;
        };
        // A read-only field still focuses, moves its caret, selects and copies
        // — it only refuses to change. So the gate is per *command*, not per
        // field, and `EditCommand::mutates_text` is the exhaustive answer.
        if cmd.mutates_text() && self.focused_input_is_readonly() {
            return;
        }
        // Without the `clipboard` feature there is nowhere to cut *to*: a Cut
        // would delete the selection and copy it nowhere (issue #823). It does
        // nothing instead — the rich-text editor's Cut arms, and the context
        // menu's greyed Cut row, say the same. Every route to a plain
        // control's Cut (the chord, the menu item, `perform_text_edit`) ends
        // here.
        #[cfg(not(feature = "clipboard"))]
        if matches!(cmd, EditCommand::Cut) {
            return;
        }
        // The edit applies to what the field displays: adopt any `value` write
        // that landed since the last sync (issue #238).
        self.adopt_focused_input_value_from_dom();
        // A single-line field folds the line breaks of what is inserted into
        // it, as Chrome's `<input>` does (issue #824); a `<textarea>` keeps
        // them. What folds away entirely (a lone `\n`) still replaces a
        // selection, and at a caret is no edit at all.
        let cmd = match cmd {
            EditCommand::InsertText(text) => EditCommand::InsertText(self.insertable_text(text)),
            EditCommand::Paste(text) => EditCommand::Paste(self.insertable_text(text)),
            other => other,
        };
        let edited_node = self.focused_input_node_id;
        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        if let EditCommand::InsertText(text) | EditCommand::Paste(text) = &cmd
            && text.is_empty()
            && state.selection.is_cursor()
        {
            return;
        }

        // The command and whatever its own `oninput` rewrites in answer to it
        // are one undo step (issue #288). Otherwise undoing a keystroke in a
        // normalizing field restores the raw text the handler is about to
        // rewrite again — a fresh edit, which clears the redo stack — and the
        // user can never undo past it. Undo and redo push nothing (the mark
        // does not move), so after one of them only its handler's rewrite is
        // grouped: a step of its own.
        let replays_history = matches!(cmd, EditCommand::Undo | EditCommand::Redo);
        let old_text = state.document.to_text();
        let group = state.undo_stack.mark();
        let clipboard_text = state.execute(cmd);
        let new_text = state.document.to_text();

        // Handle clipboard output (Copy/Cut)
        if let Some(text) = clipboard_text {
            #[cfg(feature = "clipboard")]
            {
                let _ = crate::clipboard::copy_text(&text);
            }
            let _ = text;
        }

        // Anything the command put on the undo stack is the user's edit, and
        // sets the dirty value flag even when the text came out unchanged
        // (#1186); a changed text sets it through the sync below.
        let edited = state.undo_stack.mark() != group;

        // Sync value to our buffer
        self.focused_input_value = new_text.clone();
        if edited {
            self.mark_focused_input_edited();
        }
        self.sync_input_cursor_to_dom();

        // Fire oninput if text changed (a field with no handler, #2585, has
        // nobody to tell; everything else below applies to it alike).
        if new_text != old_text {
            if let Some(handler_id) = handler_id {
                events::dispatch_input_event(events::EventHandlerId(handler_id), new_text);
            }
            // Effects flush synchronously inside the dispatch: a controlled
            // input's `value_fn` (or a normalizing handler) may just have
            // rewritten the value. Adopt it now, so the rewrite is what the
            // next keystroke edits and what the caret is placed in — not the
            // stale text that would otherwise be painted back over it on the
            // next sync (issue #238).
            self.adopt_focused_input_rewrite_from_dom();
            // The edited words are checked once typing pauses (#2862).
            if let Some(node) = edited_node
                && self.focused_input_node_id == edited_node
                && rinch_spell::runtime::is_active()
            {
                let value = self.focused_input_value.clone();
                self.spell_user_edit(node, &value);
            }
            // Only on the same field: a handler that moved focus has handed
            // the keyboard to another field's state, which the mark is not of.
            if self.focused_input_node_id == edited_node
                && let Some(state) = self.focused_input_state.as_mut()
            {
                if !replays_history && state.document.to_text() == old_text {
                    // The handler rejected the keystroke — wrote the field
                    // back to what it showed before. Nothing happened, so
                    // nothing is left to undo: drop the keystroke and its
                    // rewrite rather than leave a step Ctrl+Z spends on no
                    // change. (Its push has cleared redo, as the browser's
                    // script write clears the whole history.)
                    let _ = state.undo_stack.take_since(group);
                } else {
                    state.group_undo_since(group);
                }
            }
        }
    }

    /// The text the focused field takes when the user inserts `text` — a
    /// paste, an IME commit, a key's text (issue #824). A single-line field
    /// (anything but a `<textarea>`, the one control whose value holds a
    /// line break — [`Self::node_is_textarea`]) folds line breaks the way
    /// Chrome does: an inner `\r\n`, `\r` or `\n` is one space, trailing
    /// ones are dropped ([`rinch_editable::single_line_insert`]). A
    /// `<textarea>`, or no focused field, takes `text` as it is.
    ///
    /// [`Self::handle_input_edit_command`] applies it to every insertion, so
    /// the clipboard, the IME and typed text all reach it. Android's soft
    /// keyboard also applies it to a whole committed text before splitting
    /// it into one key per character (`apply_ime_action`): one character at
    /// a time, an inner `\n` would look trailing and vanish.
    pub(crate) fn insertable_text(&self, text: String) -> String {
        if !matches!(self.focus_target, FocusTarget::Input(_)) || self.focused_input_is_multiline()
        {
            return text;
        }
        match rinch_editable::single_line_insert(&text) {
            std::borrow::Cow::Borrowed(_) => text,
            std::borrow::Cow::Owned(folded) => folded,
        }
    }

    pub(super) fn handle_text_input(&mut self, text: &str) {
        if self.focused_input_state.is_some() {
            self.handle_input_edit_command(EditCommand::InsertText(text.to_string()));
        } else if let Some(Some(handler_id)) = self.live_focused_input_handler() {
            // Fallback for inputs without EditableState (shouldn't happen)
            self.focused_input_value.push_str(text);
            let value = self.focused_input_value.clone();
            self.update_focused_input_dom_value(handler_id, &value);
            events::dispatch_input_event(events::EventHandlerId(handler_id), value);
        }
    }
    pub(super) fn handle_backspace(&mut self) {
        if self.focused_input_state.is_some() {
            self.handle_input_edit_command(EditCommand::DeleteBackward);
        } else if let Some(Some(handler_id)) = self.live_focused_input_handler() {
            self.focused_input_value.pop();
            let value = self.focused_input_value.clone();
            self.update_focused_input_dom_value(handler_id, &value);
            events::dispatch_input_event(events::EventHandlerId(handler_id), value);
        }
    }
    /// A caret or delete key in the focused text field, through the
    /// platform's text keymap ([`text_key_action`], issue #951).
    ///
    /// In a password field a word is the whole value, as in Chrome (155,
    /// measured for the deletes; Blink's selection modifier moves by line
    /// there): a word delete deletes to the value's start or end and a word
    /// move goes there, so neither reveals where the spaces are.
    ///
    /// Answers whether the key was used (`RinchApp::key_down_unused`, #3062):
    /// it extended the read-only selection, or a text field holds the keyboard
    /// and the keymap gives the key a caret or delete action there. With no
    /// field and no selection to extend, nothing below acts.
    pub(super) fn handle_text_key(&mut self, key: KeyCode, modifiers: Modifiers) -> bool {
        let Some(action) = text_key_action(self.text_keymap, key, modifiers) else {
            return false;
        };
        // With no field holding the keyboard, a Shift chord extends the
        // read-only selection (#2953).
        // Alt is no text chord on Windows and Linux (Alt+Arrow is a
        // browser's history keys): Chrome 158 extends nothing with it.
        if let TextKeyAction::Move {
            motion,
            extend: true,
        } = action
            && !(self.text_keymap == TextKeymap::Standard && modifiers.alt)
            && self.live_focused_input_handler().is_none()
            && self.extend_text_selection_by_key(motion)
        {
            return true;
        }
        if self.live_focused_input_handler().is_none() {
            return false;
        }
        let password = self.focused_input_is_password();
        match action {
            TextKeyAction::Move { motion, extend } => {
                let motion = match motion {
                    TextMotion::WordLeft if password => TextMotion::LineStart,
                    TextMotion::WordRight if password => TextMotion::LineEnd,
                    motion => motion,
                };
                self.move_input_caret(motion, extend)
            }
            TextKeyAction::DeleteBackward { word: false } => self.handle_backspace(),
            TextKeyAction::DeleteBackward { word: true } => {
                self.handle_input_edit_command(if password {
                    EditCommand::DeleteToLineStart
                } else {
                    EditCommand::DeleteWordBackward
                })
            }
            TextKeyAction::DeleteForward { word } => {
                self.handle_input_edit_command(match (word, password) {
                    (false, _) => EditCommand::DeleteForward,
                    (true, false) => EditCommand::DeleteWordForward,
                    (true, true) => EditCommand::DeleteToLineEnd,
                })
            }
            TextKeyAction::Inert | TextKeyAction::ScrollPage { .. } => return false,
        }
        true
    }
    /// Enter in a focused text control.
    ///
    /// `shift` is what separates a `<textarea>`'s two meanings for the key —
    /// see the newline block below. An `<input>` ignores it.
    ///
    /// Answers whether Enter did something (`RinchApp::key_down_unused`,
    /// #3062): fired the field's change or submit handler, or inserted a line
    /// break. Enter in a field that listens for neither, or with no field
    /// focused, is unused.
    pub(super) fn handle_enter(&mut self, shift: bool) -> bool {
        // Check if a text input is focused and has onchange/onsubmit handlers.
        // Probe liveness first: with a freed id the block below still runs, the
        // node lookups match nothing, and Enter is swallowed rather than falling
        // through to the global handlers (issue #141).
        if self.live_focused_input_handler().is_none() {
            return false;
        }
        // Enter is a commit boundary but not an edit command, so neither of
        // `handle_input_edit_command`'s adopts has run: pull in any pending
        // `value` write first, so the change gate below compares — and the
        // payload carries — the text the field actually displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        // Resolve the focused input's node: the stored id, else a linear scan
        // for the node carrying the focused oninput handler.
        let node_id = self.focused_input_node_id.or_else(|| {
            let doc = self.doc.as_ref()?;
            let d = doc.borrow();
            d.tree.nodes.iter().find_map(|(id, node)| {
                node.attributes()
                    .get("data-oninput")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&h| Some(h) == self.focused_input_handler_id)
                    .map(|_| id)
            })
        });
        // Resolve the change handler (walking up: `change` bubbles on the web,
        // so a delegating ancestor's handler counts — the desktop matches),
        // the commit payload, and the control's tag. `data-onsubmit` is
        // deliberately resolved AFTER the change dispatch below: a change
        // handler may re-render the input, freeing and re-registering the
        // submit handler, and dispatching the stale id would silently eat
        // Enter (#244 review).
        let (change_handler_id, change_payload, is_textarea) = match (node_id, &self.doc) {
            (Some(nid), Some(doc)) => {
                let d = doc.borrow();
                (
                    Self::input_attr_handler_up(&d.tree, nid, "data-onchange"),
                    rinch_dom::form_control::control_value(&d.tree.nodes, nid)
                        .map(|v| v.into_owned()),
                    Self::node_is_textarea(&d.tree, nid),
                )
            }
            _ => (None, None, false),
        };

        // Enter is an explicit commit (issue #226) for single-line inputs: fire
        // `data-onchange` before `data-onsubmit` — HTML orders change before
        // submit — and only if the value changed since the gesture began. A
        // `<textarea>` is exempt: browsers never fire change on Enter there,
        // so its gesture (and baseline) runs until blur.
        let mut used = false;
        if !is_textarea
            && self.focused_input_value != self.focused_input_baseline
            && let Some(hid) = change_handler_id
            && events::has_input_handler(events::EventHandlerId(hid))
        {
            used = true;
            // Payload: the live `value` attribute — what the field displays and
            // what the web backend delivers — falling back to the keystroke
            // buffer. The buffer-vs-baseline gate above stays authoritative for
            // "did the user change anything".
            let payload = change_payload.unwrap_or_else(|| self.focused_input_value.clone());
            events::dispatch_input_event(events::EventHandlerId(hid), payload);
            // A controlled change handler may have rewritten the value (e.g. a
            // normalize-on-commit); pull the rewrite into the editable state
            // (a no-op when nothing was rewritten, so the caret stays put).
            self.adopt_focused_input_value_from_dom();
        }
        // Post-change submit resolution — see the comment above. Resolved by
        // walking **up**, like `data-onchange`: the web backend's keydown
        // delegation fires the nearest ancestor's `data-onsubmit`, so a field
        // wrapped in a submitting container has to mean the same thing here —
        // all the more now that the fallback is an insert rather than a
        // no-op. A freed id is no handler at all (issue #141): dispatching it
        // would swallow Enter, and in a `<textarea>` that means no line break
        // can be typed until the field re-renders.
        let submit_handler_id = node_id
            .and_then(|nid| {
                let doc = self.doc.as_ref()?;
                let d = doc.borrow();
                Self::input_attr_handler_up(&d.tree, nid, "data-onsubmit")
            })
            .filter(|&hid| events::has_click_handler(events::EventHandlerId(hid)));

        // A `<textarea>` is the one control where Enter has a second meaning:
        // insert a line break. Which of the two it takes follows the web
        // backend's keydown delegation (`rinch-web`'s `event_delegation`), so
        // one rsx! tree reads the same in a browser and on a phone:
        //
        //   * Shift+Enter always inserts. It is the escape hatch out of a
        //     submit, and the idiom every chat composer has taught; the web
        //     backend leaves it to the browser, which inserts.
        //   * A plain Enter submits when the author put `data-onsubmit` on the
        //     field — declaring that Enter means send — and inserts when they
        //     did not. Without this second half a `<textarea>` with no submit
        //     handler swallows the key and no line break can be typed at all.
        //
        // An `<input>` is untouched by any of it: a line break is not
        // representable in a single-line value, so Enter there stays a commit
        // (and Shift+Enter with it — leaving a modifier that does nothing at
        // all would be a regression bought for nothing).
        //
        // A composition in flight is nobody's line break: the preedit is not in
        // the document yet, and the painter splices it into `value` at
        // `data-cursor-pos`, so inserting here would move the caret out from
        // under the composition and drop the `\n` in the middle of it. The web
        // backend skips its Enter path on `isComposing` for the same reason —
        // that Enter belongs to the IME, confirming the candidate.
        let insert_newline = is_textarea
            && self.focused_input_preedit.is_none()
            && (shift || submit_handler_id.is_none());

        if insert_newline {
            // Through the ordinary edit path, so the break is one undo step,
            // carries the caret and fires `oninput` exactly as a typed
            // character does — on the web a line break *is* an input event
            // (`inputType: insertLineBreak`), not a separate kind of edit.
            // A read-only `<textarea>` refuses the edit.
            used |= !self.focused_input_is_readonly();
            self.handle_input_edit_command(EditCommand::InsertNewline);
        } else if let Some(handler_id) = submit_handler_id {
            used = true;
            events::dispatch_event(events::EventHandlerId(handler_id));

            // After onsubmit, the handler may have changed the signal (e.g., cleared it).
            // Re-read the value and adopt it into the editable state.
            self.adopt_focused_input_value_from_dom();
        }
        if !is_textarea {
            // Enter committed: the gesture measures from here on, so the
            // eventual real blur doesn't re-fire an already-committed change.
            // (A textarea never committed — its gesture continues.)
            self.focused_input_baseline = self.focused_input_value.clone();
        }
        used
    }

    // ── Input cursor DOM sync ─────────────────────────────────────────

    /// Write cursor/selection attributes to the focused input's DOM node, and
    /// its text to `value`.
    ///
    /// Except for a **pristine** `<textarea>` (no `value` attribute — its
    /// dirty value flag is clear) whose text is still its children's: writing
    /// `value` there would set the flag, and a focus or a caret move is not an
    /// edit (#1186). Every edit and every composition sets the flag first
    /// ([`Self::mark_focused_input_edited`]), so the text compare here is a
    /// net rather than the mechanism: a pristine field whose engine text
    /// differs from its children gets `value` written, because paint would
    /// otherwise draw the children while the caret attributes index the
    /// engine text. No path is known to reach it; no fixture pins it.
    pub(super) fn sync_input_cursor_to_dom(&self) {
        // Any caret/text change invalidates a vertical move's goal x (#307).
        self.input_caret_generation
            .set(self.input_caret_generation.get().wrapping_add(1));
        let affinity = self
            .pending_input_caret_affinity
            .replace(rinch_core::dom::CaretAffinity::Downstream);
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(state) = &self.focused_input_state else {
            return;
        };
        let Some(doc) = &self.doc else { return };

        let mut d = doc.borrow_mut();
        let text = state.document.to_text();
        // Leave the field's `value` as it is when it already reads as the
        // engine text: a pristine textarea keeps showing its children
        // (#1186), and an `<input>` keeps the attribute as written while its
        // sanitized value is the text (`"a\nb"` reads `"ab"`, #1554) — the
        // first edit that changes the text writes it.
        let keeps_value = d.tree.nodes.get(node_id).is_some_and(|node| {
            (rinch_dom::form_control::is_pristine_textarea(node)
                || node.attributes().contains_key("value"))
                && rinch_dom::form_control::control_value(&d.tree.nodes, node_id).as_deref()
                    == Some(text.as_str())
        });
        if let Some(node) = d.tree.nodes.get_mut(node_id) {
            if !keeps_value {
                node.write_attribute("value", &text);
            }
            node.write_attribute("data-focused", "true");
            node.write_attribute("data-cursor-pos", &state.selection.head.0.to_string());
            node.write_attribute(
                "data-selection-start",
                &state.selection.anchor.0.to_string(),
            );
            // The caret's side of a soft wrap (#941): written for the move
            // that set it, removed by every other sync.
            if affinity == rinch_core::dom::CaretAffinity::Upstream {
                node.write_attribute(rinch_dom::form_control::CARET_AFFINITY_ATTR, "upstream");
            } else {
                node.erase_attribute(rinch_dom::form_control::CARET_AFFINITY_ATTR);
            }
            node.dirty.insert(rinch_dom::DirtyFlags::PAINT);
            d.tree.damage.paint_dirty_nodes.push(node_id);
        }
        d.tree.invalidation.dirty_nodes.insert(node_id);
        // A `dir=auto` field takes its direction from the value (#2272).
        if !keeps_value {
            d.note_field_value_changed(node_id);
        }
        // A field scrolls its caret into view at the move that put it there
        // — an `<input>` horizontally (#1721), a `<textarea>` vertically
        // (#827) — so a run of keys between two frames scrolls as they would
        // one frame apart. Paint and the hit-test builders read the same
        // offset afterwards.
        let d = &mut *d;
        rinch_dom::form_control::reveal_caret(
            &mut d.tree,
            &mut d.font_cx,
            &mut d.layout_cx,
            node_id,
        );
    }

    /// Set the focused field's dirty value flag: write its text to `value`,
    /// for an edit that left the text as it was (retyping a selected
    /// character over itself), which [`Self::sync_input_cursor_to_dom`] cannot
    /// tell from no edit. Chrome sets the flag for it (#1186).
    pub(super) fn mark_focused_input_edited(&self) {
        let (Some(node_id), Some(state), Some(doc)) = (
            self.focused_input_node_id,
            self.focused_input_state.as_ref(),
            self.doc.as_ref(),
        ) else {
            return;
        };
        let mut d = doc.borrow_mut();
        if let Some(node) = d.tree.nodes.get_mut(node_id)
            && !node.attributes().contains_key("value")
        {
            node.write_attribute("value", &state.document.to_text());
            d.note_field_value_changed(node_id);
        }
    }

    /// Clear focus-related attributes from the previously focused input node.
    pub(super) fn clear_input_focus_attrs(&self) {
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(doc) = &self.doc else { return };

        let mut d = doc.borrow_mut();
        // The selection stays with the control when it loses the keyboard, as
        // a browser's `selectionStart`/`selectionEnd` do: remember it for
        // `NodeHandle::selection_range` (issue #1678). Read from the bytes the
        // last sync wrote, which are what the field showed.
        let kept =
            rinch_core::dom::DomFocus::text_selection_range(&*d, rinch_core::dom::NodeId(node_id));
        if let Some(kept) = kept {
            d.tree.interaction.text_selections.insert(node_id, kept);
        }
        if let Some(node) = d.tree.nodes.get_mut(node_id) {
            node.erase_attribute("data-focused");
            node.erase_attribute("data-cursor-pos");
            node.erase_attribute("data-selection-start");
            node.erase_attribute(rinch_dom::form_control::CARET_AFFINITY_ATTR);
            node.erase_attribute("data-preedit");
            // A blur scrolls a single-line field back to its start (Chrome
            // 155), and the next focus starts from there (#1721).
            node.input_scroll_x.set(f32::NAN);
        }
        // The blurred field's caret and selection highlight go with these
        // attributes, and paint reads them straight off the node: name it, or
        // a partial frame leaves the caret drawn.
        d.tree.mark_paint_dirty(node_id);
    }
}

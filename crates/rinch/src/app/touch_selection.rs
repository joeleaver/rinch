//! Selecting text with a finger, for the iOS shell: what a tap on the text
//! already selected means, where the two handles of a selection go and what
//! dragging one does, and the caret a finger moves from the keyboard's space
//! bar.
//!
//! A drag of a handle is the pointer's own drag-select (`field_select`, the
//! editor's `begin_drag`) begun at the selection's other end, so it scrolls a
//! field and crosses table cells as that does.

use super::text_context_menu::TextTarget;
use super::*;
use rinch_core::dom::CaretAffinity;
use rinch_editor_core::{Pos, Selection as EditorSelection};

/// A selection of either kind of text.
#[derive(Clone, PartialEq)]
enum Selected {
    Field {
        text: String,
        selection: rinch_editable::Selection,
    },
    Editor {
        doc: rinch_editor_core::Node,
        selection: EditorSelection,
    },
}

/// Where a place of the text is to the selection.
enum Place {
    Without,
    AtStart,
    Within,
    AtEnd,
}

impl Place {
    fn of<T: PartialOrd>(at: T, start: T, end: T) -> Self {
        if at < start || end < at {
            Self::Without
        } else if at == start {
            Self::AtStart
        } else if at == end {
            Self::AtEnd
        } else {
            Self::Within
        }
    }
}

/// A tap about to be dispatched ([`RinchApp::before_text_tap`]).
pub(crate) struct TextTap {
    /// The text under it.
    target: FocusTarget,
    /// What was selected there, and whether the tap is on it, if that text had
    /// the focus already.
    was: Option<(Selected, bool)>,
}

/// The two ends of a selection, as the carets there: `(x, y, width, height)`.
/// An end that is scrolled or covered out of sight is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SelectionEnds {
    pub(crate) start: Option<(f32, f32, f32, f32)>,
    pub(crate) end: Option<(f32, f32, f32, f32)>,
}

fn target_of(target: TextTarget) -> FocusTarget {
    match target {
        TextTarget::Input(node) => FocusTarget::Input(node),
        TextTarget::Editor(container) => FocusTarget::Editor(container),
    }
}

impl RinchApp {
    fn focused_editor(&self) -> Option<(u64, crate::editor::EditorHandle)> {
        let FocusTarget::Editor(container) = self.focus_target else {
            return None;
        };
        let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
        Some((container, handle))
    }

    /// The focused text and its selection.
    fn selected(&self) -> Option<Selected> {
        if let Some((_, handle)) = self.focused_editor() {
            return Some(Selected::Editor {
                doc: handle.doc(),
                selection: handle.selection(),
            });
        }
        let FocusTarget::Input(_) = self.focus_target else {
            return None;
        };
        let state = self.focused_input_state.as_ref()?;
        Some(Selected::Field {
            text: state.document.to_text(),
            selection: state.selection.clone(),
        })
    }

    fn has_selection(&self) -> bool {
        match self.selected() {
            Some(Selected::Field { selection, .. }) => !selection.is_cursor(),
            Some(Selected::Editor { selection, .. }) => !selection.is_empty(),
            None => false,
        }
    }

    /// The composition showing in the focused field, which a press is to end as
    /// it stands. An editor ends its own (`editor_composition_end`); a field
    /// leaves it to the input method, which iOS's is not told of a touch.
    pub(crate) fn field_composition(&self) -> Option<String> {
        self.focused_input_preedit
            .as_ref()
            .map(|(text, _)| text.clone())
    }

    /// Whether all of the focused field's text is selected, and there is no
    /// more to ask for. Of an editor's, only Select All knows.
    pub(crate) fn field_is_all_selected(&self) -> bool {
        match self.selected() {
            Some(Selected::Field { text, selection }) => {
                selection.start().0 == 0 && selection.end().0 == text.len()
            }
            _ => false,
        }
    }

    /// The byte of field `node`'s value a press at `(x, y)` lands on.
    fn field_offset_at(&mut self, node: u64, x: f32, y: f32) -> Option<usize> {
        let doc = self.doc.clone()?;
        let d = doc.borrow();
        Some(Self::compute_input_cursor_from_click(
            &d.tree,
            &mut self.hit_test_font_cx,
            &mut self.hit_test_layout_cx,
            node,
            x,
            y,
        ))
    }

    /// Whether a tap that falls at the very end of the selection, or its very
    /// start, is on it: the blank after a line's last letter is that place
    /// too, and a tap there is how to be rid of a selection of everything.
    fn beside_an_end(&mut self, x: f32, y: f32, at_end: bool) -> bool {
        const NEAR: f32 = 8.0;
        let Some(ends) = self.selection_ends() else {
            return false;
        };
        let caret = if at_end { ends.end } else { ends.start };
        let Some((cx, cy, _, h)) = caret else {
            return false;
        };
        let along = if at_end { cx - x } else { x - cx };
        along >= -NEAR && (cy - NEAR..=cy + h + NEAR).contains(&y)
    }

    /// What a tap at `(x, y)` is about to land on, asked before it is
    /// dispatched as a press and a release, for [`Self::after_text_tap`].
    /// `None` when that is not text to edit.
    pub(crate) fn before_text_tap(&mut self, x: f32, y: f32) -> Option<TextTap> {
        self.hit_memo.set(None);
        let target = target_of(self.text_target_at(x, y)?);
        if self.focus_target != target {
            return Some(TextTap { target, was: None });
        }
        self.adopt_focused_input_value_from_dom();
        let was = self.selected()?;
        let place = match &was {
            Selected::Field { selection, .. } => {
                let FocusTarget::Input(node) = target else {
                    return None;
                };
                let at = self.field_offset_at(node, x, y)?;
                Place::of(at, selection.start().0, selection.end().0)
            }
            Selected::Editor { selection, .. } => {
                let (_, handle) = self.focused_editor()?;
                let at = self.editor_point(x, y).and_then(|p| p.pos(&handle))?;
                Place::of(at, selection.from(), selection.to())
            }
        };
        let inside = match place {
            Place::Within => true,
            Place::Without => false,
            Place::AtStart => self.beside_an_end(x, y, false),
            Place::AtEnd => self.beside_an_end(x, y, true),
        };
        Some(TextTap {
            target,
            was: Some((was, inside)),
        })
    }

    /// Whether the tap asked for the edit menu: one on the selection, which
    /// then stays, one on the caret, and the second and third of a run, which
    /// select a word and a paragraph.
    pub(crate) fn after_text_tap(&mut self, tap: TextTap) -> bool {
        // A handler of the tap's may have moved the focus.
        if self.focus_target != tap.target {
            return false;
        }
        if self.click_count > 1 {
            return self.has_selection();
        }
        let (Some((was, inside)), Some(now)) = (tap.was, self.selected()) else {
            return false;
        };
        match (was, now) {
            (Selected::Field { text, selection }, Selected::Field { text: now, .. })
                if text == now && inside && !selection.is_cursor() =>
            {
                if let Some(state) = self.focused_input_state.as_mut() {
                    state.selection = selection;
                }
                self.sync_input_cursor_to_dom();
                self.scene_dirty = true;
                true
            }
            (Selected::Editor { doc, selection }, Selected::Editor { doc: now, .. })
                if doc == now && inside && !selection.is_empty() =>
            {
                if let Some((_, handle)) = self.focused_editor() {
                    handle.set_selection(selection);
                    self.refresh_editor_overlays();
                    self.scene_dirty = true;
                }
                true
            }
            // On the caret: it stayed where it was.
            (was, now) => was == now,
        }
    }

    /// How many taps of a run the last one was.
    #[cfg(target_os = "ios")]
    pub(crate) fn taps_in_a_row(&self) -> u8 {
        self.click_count
    }

    /// Select the word at the caret, as a long press does; all of a password,
    /// whose words are not to be told. A selection stays as it is.
    pub(crate) fn select_word_for_touch(&mut self) {
        if self.has_selection() {
            return;
        }
        let Some(now) = self.typing_state().filter(|now| now.knows_text) else {
            // A read-only field.
            self.select_word_at_caret();
            return;
        };
        if now.traits.secure {
            self.handle_select_all(false);
            return;
        }
        let at = now.selection.start;
        // An emoji is no word, but it is what was pressed.
        let word = super::input_commands::word_around(&now.text, at).or_else(|| {
            let (start, end) = rinch_words::text_word_range(&now.text, at);
            let odd = |c: char| !c.is_ascii() && !c.is_whitespace();
            now.text[start..end]
                .chars()
                .all(odd)
                .then_some((start, end))
                .filter(|(start, end)| start < end)
        });
        if let Some((start, end)) = word {
            let units = |upto: usize| now.text[..upto].encode_utf16().count();
            self.select_for_typing(units(start)..units(end));
        }
    }

    /// Where the handles of the focused text's selection go; `None` without a
    /// selection of text.
    pub(crate) fn selection_ends(&mut self) -> Option<SelectionEnds> {
        // The end belongs to the line it ends, not to the one after a wrap.
        let sides = [CaretAffinity::Downstream, CaretAffinity::Upstream];
        let carets = match self.selected()? {
            Selected::Field { selection, .. } => {
                let FocusTarget::Input(node) = self.focus_target else {
                    return None;
                };
                if selection.is_cursor() || self.focused_input_preedit.is_some() {
                    return None;
                }
                let doc = self.doc.clone()?;
                let mut d = doc.borrow_mut();
                let d = &mut *d;
                let mut caret = |at, side| {
                    rinch_dom::form_control::painted_caret_rect(
                        &d.tree,
                        &mut d.font_cx,
                        &mut d.layout_cx,
                        node,
                        at,
                        side,
                    )
                };
                [
                    caret(selection.start().0, sides[0]),
                    caret(selection.end().0, sides[1]),
                ]
            }
            Selected::Editor { selection, .. } => {
                let (_, handle) = self.focused_editor()?;
                let is_text = matches!(selection, EditorSelection::Text(_));
                if !is_text || selection.is_empty() || handle.is_composing() {
                    return None;
                }
                let caret = |at, side| {
                    let r = handle.caret_rect_with_affinity(at, side)?;
                    Some((r.x, r.y, r.height))
                };
                [
                    caret(selection.from(), sides[0]),
                    caret(selection.to(), sides[1]),
                ]
            }
        };
        self.hit_memo.set(None);
        let focus = self.focus_target;
        // Seen when a press just inside the selection would reach the text.
        let seen = |caret: Option<(f32, f32, f32)>, inwards: f32| {
            let (x, y, h) = caret?;
            let under = self.text_target_at(x + inwards, y + h / 2.0)?;
            (target_of(under) == focus).then_some((x, y, 1.0, h))
        };
        Some(SelectionEnds {
            start: seen(carets[0], 1.0),
            end: seen(carets[1], -1.0),
        })
    }

    /// A finger took the handle at the selection's start, or its end, with
    /// the caret there at `(x, y)`.
    pub(crate) fn begin_handle_drag(&mut self, at_start: bool, x: f32, y: f32) {
        match self.selected() {
            Some(Selected::Field { text, selection }) => {
                let (start, end) = (selection.start().0, selection.end().0);
                let (fixed, moving) = if at_start { (end, start) } else { (start, end) };
                self.hold_field_selection(&text, fixed, moving);
            }
            Some(Selected::Editor { selection, .. }) => {
                let FocusTarget::Editor(container) = self.focus_target else {
                    return;
                };
                let fixed = if at_start {
                    selection.to()
                } else {
                    selection.from()
                };
                crate::editor::begin_drag(self.input_doc(), container, fixed.0);
            }
            None => return,
        }
        self.note_press_pointer(MouseButton::Left, (x, y));
    }

    /// The caret at the handle being dragged is to be at `(x, y)`. The
    /// selection never closes: there would be no handle to hold.
    pub(crate) fn drag_handle_to(
        &mut self,
        x: f32,
        y: f32,
        window_size: (u32, u32),
        scale_factor: f64,
    ) {
        self.hit_memo.set(None);
        self.note_press_pointer_move((x, y));
        let before = self.selected();
        if self.extend_field_selection_to(x, y).is_none() {
            self.extend_editor_drag(x, y, scale_factor, window_size);
        }
        if self.has_selection() {
            return;
        }
        match before {
            Some(Selected::Field { selection, .. }) if !selection.is_cursor() => {
                if let Some(state) = self.focused_input_state.as_mut() {
                    state.selection = selection;
                }
                self.sync_input_cursor_to_dom();
            }
            Some(Selected::Editor { selection, .. }) if !selection.is_empty() => {
                if let Some((_, handle)) = self.focused_editor() {
                    handle.set_selection(selection);
                    self.refresh_editor_overlays();
                }
            }
            _ => {}
        }
        self.scene_dirty = true;
    }

    pub(crate) fn end_handle_drag(&mut self) {
        self.release_field_select();
        crate::editor::end_drag(self.input_doc());
        self.forget_released_pointer(MouseButton::Left);
    }

    /// Put the caret at the place nearest to `by` from where it is drawn now,
    /// and answer how far from that place it then is: what to add to the next
    /// `by`, so that a caret that can only stand between letters still goes
    /// as far as the finger did. Scrolling the text in between changes
    /// nothing in it.
    pub(crate) fn move_caret_by(&mut self, by: (f32, f32)) -> (f32, f32) {
        let stay = (0.0, 0.0);
        let bounds = |app: &Self, node| {
            let doc = app.doc.as_ref()?.borrow();
            Some(painted_element_box(&doc.tree, node))
        };
        // No further off than a line above and below what is in sight.
        let aim = |(x, y, h): (f32, f32, f32), (left, top, w, height): (f32, f32, f32, f32)| {
            (
                (x + by.0).clamp(left, left + w.max(0.0)),
                (y + h / 2.0 + by.1).clamp(top - h, top + height.max(0.0) + h),
            )
        };
        if self.focused_input_preedit.is_some() {
            return stay;
        }
        if let FocusTarget::Input(node) = self.focus_target {
            let (Some((x, y, _, h)), Some(bounds)) =
                (self.input_caret_area(node), bounds(self, node))
            else {
                return stay;
            };
            let to = aim((x, y, h), bounds);
            let Some(at) = self.field_offset_at(node, to.0, to.1) else {
                return stay;
            };
            let Some(state) = self.focused_input_state.as_mut() else {
                return stay;
            };
            state.selection = rinch_editable::Selection::cursor(at);
            self.write_input_cursor_to_dom();
            let now = self.input_caret_area(node);
            // Only now may the field scroll.
            self.sync_input_cursor_to_dom();
            self.scene_dirty = true;
            return now.map_or(stay, |(x, y, _, h)| (to.0 - x, to.1 - y - h / 2.0));
        }
        let Some((container, handle)) = self.focused_editor().filter(|(_, h)| !h.is_composing())
        else {
            return stay;
        };
        let caret = |at: Pos| {
            let r = handle.caret_rect(at)?;
            Some((r.x, r.y, r.height))
        };
        let (Some(from), Some(bounds)) =
            (caret(handle.selection().head()), bounds(self, container))
        else {
            return stay;
        };
        let to = aim(from, bounds);
        let at = self
            .editor_point_by_geometry(container, to.0, to.1)
            .and_then(|p| p.pos(&handle));
        let Some(at) = at else {
            return stay;
        };
        let (affinity, _) = self.editor_hit_affinity(&handle, at, to.1);
        handle.set_selection_with_affinity(EditorSelection::cursor(at), affinity);
        self.editor_goal_x = None;
        self.refresh_editor_overlays();
        self.scene_dirty = true;
        caret(at).map_or(stay, |(x, y, h)| (to.0 - x, to.1 - y - h / 2.0))
    }

    /// Paste what the system handed over, where a paste of rinch's own would
    /// have read the clipboard: iOS asks the user about any read but the one
    /// its own menu makes.
    #[cfg(feature = "clipboard")]
    pub(crate) fn paste_given(&mut self, text: Option<String>, html: Option<String>) {
        use rinch_clipboard::RichPaste;
        if let FocusTarget::Input(node) = self.focus_target {
            if let Some(text) = text.filter(|_| !self.focused_input_is_readonly()) {
                self.complete_input_paste(node, self.focus_epoch, text);
            }
        } else if let Some((_, handle)) = self.focused_editor() {
            let content = match (html, text) {
                (Some(html), text) => (RichPaste::Html(html), text),
                (None, Some(text)) => (RichPaste::Text(text), None),
                (None, None) => return,
            };
            if handle.refuses_edits() {
                return;
            }
            let anchor = handle.anchor_selection();
            super::editor_paste::apply_paste_at_anchor(&handle, &anchor, content.0, content.1);
            self.refresh_editor_overlays();
        }
        self.scene_dirty = true;
    }
}

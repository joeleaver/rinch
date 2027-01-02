//! Mouse selection in a text field — an `<input>` of a text-like type or a
//! `<textarea>` (#3255), as Chrome selects in one:
//!
//! - a **press** places the caret and holds the pointer: **dragging** selects
//!   from the press to the pointer, and a pointer outside the field scrolls it
//!   toward the pointer every frame ([`RinchApp::tick_field_select_auto_scroll`]);
//! - a **double press** selects the word under it ([`rinch_words::text_word_range`],
//!   the rich editor's double-click segment), and dragging after it extends
//!   by whole words;
//! - a **triple press** selects the line of an `<input>` (all of it) or the
//!   paragraph of a `<textarea>` (through its line break), and dragging
//!   extends by whole paragraphs;
//! - **Shift+press** moves the selection's head there and keeps its anchor,
//!   by the unit of the press that made the selection while that selection
//!   still stands (Shift+click after a double-click extends by words).
//!
//! A password field selects all of its value for a word, since its words do
//! not show (Chrome). Only the primary button selects: a right press keeps the
//! text context menu's caret rule.
//!
//! The gesture is [`FieldSelectGesture`], kept after the release so a later
//! Shift+press can continue it; it is dropped with the field's focus.

use super::*;
use rinch_editable::Selection;

/// What a press, and a drag after it, selects by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FieldUnit {
    Char,
    Word,
    Paragraph,
}

impl FieldUnit {
    /// The unit of a press `click_count` times over.
    fn of_clicks(click_count: u8) -> Self {
        match click_count {
            0 | 1 => Self::Char,
            2 => Self::Word,
            _ => Self::Paragraph,
        }
    }
}

/// A mouse selection in the focused field: the press's unit, the range it
/// started on (the gesture's anchor), and the selection it last made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FieldSelectGesture {
    pub(crate) node: u64,
    pub(crate) unit: FieldUnit,
    /// The range the press selected: the caret's spot, the word or the
    /// paragraph. A drag selects from it to the pointer's unit.
    pub(crate) anchor: (usize, usize),
    /// The selection the gesture last set, as `(anchor, head)`: a Shift+press
    /// continues the gesture only while the field still has it.
    pub(crate) made: (usize, usize),
    /// The text the gesture's offsets index ([`text_key`]). An edit while
    /// it runs (a key typed with the button held, an IME commit, the app
    /// rewriting the value) leaves them pointing into old text, maybe inside
    /// a char: the gesture ends there.
    pub(crate) text: u64,
    /// Whether the primary button is still down.
    pub(crate) held: bool,
}

/// A fingerprint of a field's text, to tell whether a gesture's offsets
/// still index it.
fn text_key(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The kind of field a gesture runs in.
#[derive(Clone, Copy, Debug, Default)]
struct FieldKind {
    single_line: bool,
    password: bool,
}

/// `byte` clamped to `text` and snapped back to a char boundary.
fn clamp_to_char(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// The paragraph of a `<textarea>`'s value holding `byte`: from the line's
/// start through its `'\n'` (to the text's end on the last line), as Chrome's
/// triple-click selects it.
fn paragraph_range(text: &str, byte: usize) -> (usize, usize) {
    let start = text[..byte].rfind('\n').map_or(0, |nl| nl + 1);
    let end = text[byte..]
        .find('\n')
        .map_or(text.len(), |nl| byte + nl + 1);
    (start, end)
}

/// The range of `unit` at `byte` of `text` (a caret's spot for
/// [`FieldUnit::Char`]).
fn unit_range(text: &str, byte: usize, unit: FieldUnit, kind: FieldKind) -> (usize, usize) {
    let byte = clamp_to_char(text, byte);
    match unit {
        FieldUnit::Char => (byte, byte),
        FieldUnit::Word | FieldUnit::Paragraph if kind.password => (0, text.len()),
        FieldUnit::Word => rinch_words::text_word_range(text, byte),
        FieldUnit::Paragraph if kind.single_line => (0, text.len()),
        FieldUnit::Paragraph => paragraph_range(text, byte),
    }
}

/// The selection from the gesture's `anchor` range to the pointer's `point`
/// range, as `(anchor, head)`: the two ranges' union, its head on the
/// pointer's side (backward when the pointer is before the anchor).
pub(crate) fn extend(anchor: (usize, usize), point: (usize, usize)) -> (usize, usize) {
    if point.0 < anchor.0 {
        (anchor.1, point.0)
    } else if point.1 > anchor.1 {
        (anchor.0, point.1)
    } else {
        anchor
    }
}

impl RinchApp {
    /// What field `node` is, from the document.
    fn field_kind(&self, node: u64) -> FieldKind {
        let Some(doc) = &self.doc else {
            return FieldKind::default();
        };
        let d = doc.borrow();
        d.tree
            .get(node)
            .map_or_else(FieldKind::default, |n| FieldKind {
                single_line: rinch_dom::form_control::is_single_line(n),
                password: n.attributes().get("type") == Some("password"),
            })
    }

    /// The selection a primary press at byte `offset` of field `node`'s
    /// `text` makes, and the gesture it starts: by the press's click count,
    /// or, with Shift held in a field already focused (`prior` is its
    /// selection), from that selection's anchor.
    pub(super) fn press_field_selection(
        &mut self,
        node: u64,
        text: &str,
        offset: usize,
        prior: Option<&Selection>,
    ) -> Selection {
        let kind = self.field_kind(node);
        let press_unit = FieldUnit::of_clicks(self.click_count);
        let prior = prior.filter(|_| self.modifier_state().shift);
        let (unit, anchor, made) = match prior {
            Some(sel) => {
                let current = (
                    clamp_to_char(text, sel.anchor.0),
                    clamp_to_char(text, sel.head.0),
                );
                let (unit, anchor) = match self.field_select {
                    // The gesture that made this selection goes on, by its
                    // unit (or the press's, if that is larger).
                    Some(g) if g.node == node && g.made == current && g.text == text_key(text) => {
                        (g.unit.max(press_unit), g.anchor)
                    }
                    _ => (press_unit, (current.0, current.0)),
                };
                let point = unit_range(text, offset, unit, kind);
                (unit, anchor, extend(anchor, point))
            }
            None => {
                let range = unit_range(text, offset, press_unit, kind);
                (press_unit, range, range)
            }
        };
        self.field_select = Some(FieldSelectGesture {
            node,
            unit,
            anchor,
            made,
            text: text_key(text),
            held: true,
        });
        Selection::new(made.0, made.1)
    }

    /// Hold the selection from `fixed` to `moving` of the focused field's
    /// `text`, as a press at `fixed` dragged there would: a finger on a
    /// selection's handle.
    #[cfg(all(feature = "windowing", any(target_os = "ios", test)))]
    pub(super) fn hold_field_selection(&mut self, text: &str, fixed: usize, moving: usize) {
        let Some(node) = self.focused_input_node_id else {
            return;
        };
        self.field_select = Some(FieldSelectGesture {
            node,
            unit: FieldUnit::Char,
            anchor: (fixed, fixed),
            made: (fixed, moving),
            text: text_key(text),
            held: true,
        });
    }

    /// The held gesture, if its field is still the focused one. A gesture
    /// whose field lost focus is dropped.
    fn held_field_select(&mut self) -> Option<FieldSelectGesture> {
        let g = self.field_select.filter(|g| g.held)?;
        if self.focused_input_node_id != Some(g.node) || self.focused_input_state.is_none() {
            self.field_select = None;
            return None;
        }
        Some(g)
    }

    /// Whether a press in a field holds the pointer for a drag-select.
    pub(crate) fn field_select_held(&self) -> bool {
        self.field_select.is_some_and(|g| g.held)
    }

    /// Release the held gesture (the button came up, or the press was
    /// cancelled). The selection stays, and so does the gesture, for a
    /// Shift+press to continue. Answers whether one was held.
    pub(super) fn release_field_select(&mut self) -> bool {
        match &mut self.field_select {
            Some(g) if g.held => {
                g.held = false;
                true
            }
            _ => false,
        }
    }

    /// Move the head of the held gesture's selection to the pointer at
    /// window point `(x, y)`, by its unit. The point may be outside the
    /// field: it then lands on the text beyond the field's edge, and the
    /// caret sync scrolls the field to show it (Chrome's autoscroll). Answers
    /// `None` with no gesture held, else whether the selection changed.
    pub(super) fn extend_field_selection_to(&mut self, x: f32, y: f32) -> Option<bool> {
        let g = self.held_field_select()?;
        let doc = self.doc.clone()?;
        let offset = {
            let d = doc.borrow();
            Self::compute_input_cursor_from_click(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                g.node,
                x,
                y,
            )
        };
        let kind = self.field_kind(g.node);
        let state = self.focused_input_state.as_mut()?;
        let text = state.document.to_text();
        if text_key(&text) != g.text {
            // The field was edited under the held button: the selection is
            // the edit's now, and the drag is over.
            self.field_select = None;
            return None;
        }
        let made = extend(g.anchor, unit_range(&text, offset, g.unit, kind));
        if (state.selection.anchor.0, state.selection.head.0) == made {
            return Some(false);
        }
        state.selection = Selection::new(made.0, made.1);
        if let Some(g) = &mut self.field_select {
            g.made = made;
        }
        self.sync_input_cursor_to_dom();
        self.scene_dirty = true;
        Some(true)
    }

    /// One frame of a field drag-select's autoscroll: with the pointer held
    /// outside the field's box, extend the selection to it again — the field
    /// scrolled toward it last frame, so it reaches further text — the way
    /// Chrome's autoscroll timer updates the selection each frame with the
    /// pointer still. Answers whether the selection moved, which is whether
    /// the frame clock must keep turning.
    pub(crate) fn tick_field_select_auto_scroll(&mut self) -> bool {
        let Some(g) = self.held_field_select() else {
            return false;
        };
        let Some((x, y)) = self.press_pointer_pos() else {
            return false;
        };
        let outside = self.doc.as_ref().is_some_and(|doc| {
            let d = doc.borrow();
            let (bx, by, bw, bh) = super::hit_testing::painted_element_box(&d.tree, g.node);
            x < bx || x >= bx + bw || y < by || y >= by + bh
        });
        outside && self.extend_field_selection_to(x, y) == Some(true)
    }
}

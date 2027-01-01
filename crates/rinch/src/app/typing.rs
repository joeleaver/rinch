//! The focused field as an on-screen keyboard needs to know it: its text and
//! selection, and which keyboard it wants. Read by the iOS shell, whose
//! keyboard asks for all of it (`shell::typing_mirror`).

use std::ops::Range;

use super::input_focus::utf16_units_to_byte_offset;
use super::*;
use rinch_editable::Selection;

/// See the module.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypingState {
    /// The field's node.
    pub(crate) field: u64,
    /// The field's text, without a composition: a password's as bullets, an
    /// editor's as the block its caret is in.
    pub(crate) text: String,
    /// The selected bytes of `text`.
    pub(crate) selection: Range<usize>,
    /// Whether `text` says anything. A component that takes composition on its
    /// own (`FocusEntry::on_ime`) keeps its text to itself.
    pub(crate) knows_text: bool,
    /// Whether the field shows a composition.
    pub(crate) composing: bool,
    pub(crate) traits: TypingTraits,
}

/// The keyboard a field asks for, by the attributes a browser reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TypingTraits {
    pub(crate) keys: Keys,
    pub(crate) enter: EnterKey,
    pub(crate) capitals: Capitals,
    pub(crate) autocorrect: bool,
    pub(crate) spellcheck: bool,
    pub(crate) secure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    Text,
    Number,
    Decimal,
    /// Digits and punctuation: a number may have a sign or an exponent.
    NumberInput,
    Phone,
    Email,
    Url,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnterKey {
    Return,
    Done,
    Go,
    Next,
    Search,
    Send,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capitals {
    None,
    Sentences,
    Words,
    Characters,
}

impl TypingTraits {
    /// The keyboard for a field with these attributes, `type` only read on an
    /// `<input>`. `submits` is whether Enter submits it.
    pub(crate) fn of<'a>(
        attr: impl Fn(&str) -> Option<&'a str>,
        is_input: bool,
        submits: bool,
    ) -> Self {
        let word = |name: &str| attr(name).map(|v| v.trim().to_ascii_lowercase());
        let word = |name: &str| word(name).unwrap_or_default();
        let ty = if is_input {
            word("type")
        } else {
            String::new()
        };
        let keys = match &*word("inputmode") {
            "text" => Keys::Text,
            "numeric" => Keys::Number,
            "decimal" => Keys::Decimal,
            "tel" => Keys::Phone,
            "email" => Keys::Email,
            "url" => Keys::Url,
            "search" => Keys::Search,
            _ => match &*ty {
                "number" => Keys::NumberInput,
                "tel" => Keys::Phone,
                "email" => Keys::Email,
                "url" => Keys::Url,
                _ => Keys::Text,
            },
        };
        let enter = match &*word("enterkeyhint") {
            "done" => EnterKey::Done,
            "go" => EnterKey::Go,
            "next" => EnterKey::Next,
            "search" => EnterKey::Search,
            "send" => EnterKey::Send,
            "enter" | "previous" => EnterKey::Return,
            _ if ty == "search" => EnterKey::Search,
            _ if is_input && submits => EnterKey::Go,
            _ => EnterKey::Return,
        };
        // An address or a password is no prose, whatever the field says of
        // capitals (HTML's rule for `autocapitalize`, and for `autocorrect`).
        let prose = !matches!(&*ty, "email" | "url" | "password");
        let capitals = match &*word("autocapitalize") {
            _ if !prose => Capitals::None,
            "off" | "none" => Capitals::None,
            "words" => Capitals::Words,
            "characters" => Capitals::Characters,
            _ => Capitals::Sentences,
        };
        let secure = ty == "password";
        Self {
            keys,
            enter,
            capitals,
            autocorrect: prose && word("autocorrect") != "off",
            spellcheck: prose && word("spellcheck") != "false",
            secure,
        }
    }
}

/// A component with a text of its own: a keyboard that guesses nothing, for it
/// could not be told what there is to correct.
const UNKNOWN: TypingTraits = TypingTraits {
    keys: Keys::Text,
    enter: EnterKey::Return,
    capitals: Capitals::None,
    autocorrect: false,
    spellcheck: false,
    secure: false,
};

impl RinchApp {
    /// What the keyboard types into now, or `None` when that takes no text: a
    /// checkbox, a read-only field (which shows no keyboard in a browser
    /// either), no field.
    pub(crate) fn typing_state(&self) -> Option<TypingState> {
        match self.focus_target {
            FocusTarget::Input(node_id) => {
                let state = self.focused_input_state.as_ref()?;
                let d = self.doc.as_ref()?.borrow();
                let node = d.tree.get(node_id)?;
                if Self::node_is_readonly(node) {
                    return None;
                }
                let submits = Self::input_attr_handler_up(&d.tree, node_id, "data-onsubmit");
                let traits = TypingTraits::of(
                    |name| node.attributes().get(name),
                    node.tag() == Some("input"),
                    submits.is_some(),
                );
                let text = state.document.to_text();
                let (start, end) = (state.selection.start().0, state.selection.end().0);
                let (text, selection) = if traits.secure {
                    let bullets = |upto: usize| "\u{2022}".repeat(text[..upto].chars().count());
                    let selection = bullets(start).len()..bullets(end).len();
                    (bullets(text.len()), selection)
                } else {
                    (text, start..end)
                };
                Some(TypingState {
                    field: node_id,
                    text,
                    selection,
                    knows_text: true,
                    composing: self.focused_input_preedit.is_some(),
                    traits,
                })
            }
            FocusTarget::Editor(container) => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
                if handle.refuses_edits() {
                    return None;
                }
                let traits = {
                    let d = self.doc.as_ref()?.borrow();
                    let node = d.tree.get(container)?;
                    TypingTraits::of(|name| node.attributes().get(name), false, false)
                };
                let (text, selection) = editor_block(&handle).unwrap_or_default();
                Some(TypingState {
                    field: container,
                    text,
                    selection,
                    knows_text: true,
                    composing: handle.is_composing(),
                    traits,
                })
            }
            FocusTarget::Node(node_id)
                if crate::focus_registry::wants_ime(self.doc_key(), node_id) =>
            {
                Some(TypingState {
                    field: node_id,
                    text: String::new(),
                    selection: 0..0,
                    knows_text: false,
                    composing: false,
                    traits: UNKNOWN,
                })
            }
            _ => None,
        }
    }

    /// Select `range` of [`Self::typing_state`]'s text, in UTF-16 code units,
    /// the caret at its end.
    pub(crate) fn select_for_typing(&mut self, range: Range<usize>) {
        let Some(now) = self.typing_state().filter(|now| now.knows_text) else {
            return;
        };
        let start = utf16_units_to_byte_offset(&now.text, range.start);
        let end = utf16_units_to_byte_offset(&now.text, range.end.max(range.start));
        match self.focus_target {
            FocusTarget::Input(_) => {
                let Some(state) = self.focused_input_state.as_mut() else {
                    return;
                };
                let text = state.document.to_text();
                // A bullet stands for one character.
                let value_at = |at: usize| {
                    if now.traits.secure {
                        let chars = now.text[..at].chars().count();
                        text.char_indices().nth(chars).map_or(text.len(), |c| c.0)
                    } else {
                        at
                    }
                };
                state.selection = Selection::new(value_at(start), value_at(end));
                self.sync_input_cursor_to_dom();
            }
            FocusTarget::Editor(container) => {
                let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) else {
                    return;
                };
                let Some(block) = block_start(&handle) else {
                    return;
                };
                let pos =
                    |at: usize| rinch_editor_core::Pos(block + now.text[..at].chars().count());
                handle.set_selection(rinch_editor_core::Selection::text(pos(start), pos(end)));
                self.editor_goal_x = None;
                self.refresh_editor_overlays();
            }
            _ => return,
        }
        self.scene_dirty = true;
    }
}

/// Where the content of the textblock the caret is in starts.
fn block_start(handle: &crate::editor::EditorHandle) -> Option<usize> {
    let head = handle.selection().head();
    let at = handle.doc().resolve(head).ok()?;
    at.parent()
        .is_textblock()
        .then(|| head.0 - at.parent_offset())
}

/// The textblock the caret is in, a character for each of its positions (a
/// hard break is a line break, any other leaf U+FFFC), and the bytes of it
/// selected. A selection past it is clipped to it.
fn editor_block(handle: &crate::editor::EditorHandle) -> Option<(String, Range<usize>)> {
    let start = block_start(handle)?;
    let selection = handle.selection();
    let at = handle.doc().resolve(selection.head()).ok()?;
    let mut text = String::new();
    for child in at.parent().content().children() {
        match child.text() {
            Some(t) => text.push_str(t),
            None if child.type_name() == "hard_break" => text.push('\n'),
            None => text.extend(std::iter::repeat_n('\u{FFFC}', child.node_size())),
        }
    }
    let byte = |pos: usize| {
        let chars = pos.saturating_sub(start);
        text.char_indices().nth(chars).map_or(text.len(), |c| c.0)
    };
    let selected = byte(selection.from().0)..byte(selection.to().0);
    Some((text, selected))
}

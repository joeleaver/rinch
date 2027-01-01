//! The focused field as UIKit's keyboard sees it, for the iOS shell.
//!
//! A `UITextInput` is asked about its text in the middle of a key: what is
//! before the caret, where the word starts, what is marked. The document can
//! not answer then, for the edit before this one may still be waiting for the
//! loop. So the keyboard reads and edits a copy ([`TypingMirror`]); each edit
//! also comes back as a [`TypingEdit`] for the app to do on the loop's next
//! turn, and after that turn the copy is held against the field
//! ([`TypingMirror::reconcile`]). They differ when the app had its own idea (a
//! handler that rewrites the value, a press elsewhere), and then the field
//! wins and the keyboard is told.
//!
//! Offsets are UTF-16 code units, which is what UIKit counts in.
//!
//! **Marked text is in the copy and not in the field.** UIKit has the
//! composition in the text, rinch draws it beside the value
//! ([`ImeEvent::Preedit`](rinch_platform::ImeEvent::Preedit)). So ending a
//! composition has to commit it, as on Android (`android_ime`).

use std::ops::Range;

use crate::app::typing::TypingState;
use crate::app::utf16_units_to_byte_offset;

/// What a keyboard did, for the app to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TypingEdit {
    /// Select this much of the field's text.
    Select(Range<usize>),
    /// Type text over the selection.
    Insert(String),
    Return,
    Tab,
    Backspace,
    /// Show a composition at the caret, or none for an empty one. The cursor
    /// is a byte range of it.
    Preedit(String, Option<(usize, usize)>),
    /// End the composition with this text in its place.
    Commit(String),
}

/// What [`TypingMirror::reconcile`] had to change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Corrected {
    pub(crate) text: bool,
    pub(crate) selection: bool,
}

/// The composition.
#[derive(Clone, Debug)]
struct Marked {
    /// Where the copy has it.
    range: Range<usize>,
    /// What was typed. In a password the copy has bullets in its place, so
    /// this is what to commit or show again, never the copy's text.
    text: String,
}

/// See the module.
#[derive(Clone, Debug, Default)]
pub(crate) struct TypingMirror {
    /// The field's node.
    field: Option<u64>,
    /// Its text, the marked text in place.
    text: Vec<u16>,
    selection: Range<usize>,
    marked: Option<Marked>,
    /// The field is a password, and its text here is bullets.
    secure: bool,
    /// The field is not to be corrected (`autocorrect="off"`).
    verbatim: bool,
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl TypingMirror {
    pub(crate) fn len(&self) -> usize {
        self.text.len()
    }

    pub(crate) fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub(crate) fn marked(&self) -> Option<Range<usize>> {
        self.marked.as_ref().map(|marked| marked.range.clone())
    }

    /// The copy's text, which is bullets in a password: for the keyboard to
    /// read, not to make an edit of.
    pub(crate) fn text_in(&self, range: Range<usize>) -> String {
        String::from_utf16_lossy(&self.text[self.whole(range)])
    }

    /// `at`, in the text and not inside a surrogate pair.
    fn boundary(&self, at: usize) -> usize {
        let at = at.min(self.text.len());
        let inside = at > 0
            && at < self.text.len()
            && (0xDC00..0xE000).contains(&self.text[at])
            && (0xD800..0xDC00).contains(&self.text[at - 1]);
        if inside { at - 1 } else { at }
    }

    /// The place an arrow key goes to from `at`, `lines` down (up when
    /// negative): the same column of the line there, or the text's end past
    /// the last. The lines are those of its line breaks; where the screen
    /// wraps one is not known here.
    pub(crate) fn lines_from(&self, at: usize, lines: isize) -> usize {
        let at = self.boundary(at);
        let starts: Vec<usize> = std::iter::once(0)
            .chain(
                (0..self.len())
                    .filter(|&i| self.text[i] == 10)
                    .map(|i| i + 1),
            )
            .collect();
        let line = starts.partition_point(|&start| start <= at) - 1;
        let Some(to) = line.checked_add_signed(lines) else {
            return 0;
        };
        let Some(start) = starts.get(to) else {
            return self.len();
        };
        let end = starts.get(to + 1).map_or(self.len(), |next| next - 1);
        self.boundary((start + at - starts[line]).min(end))
    }

    fn whole(&self, range: Range<usize>) -> Range<usize> {
        let start = self.boundary(range.start);
        start..self.boundary(range.end).max(start)
    }

    /// `text` as the copy holds it.
    fn shown(&self, text: &str) -> Vec<u16> {
        if self.secure {
            units(&"\u{2022}".repeat(text.chars().count()))
        } else {
            units(text)
        }
    }

    /// Put `text` in `range`'s place, and the caret after it.
    fn put(&mut self, range: Range<usize>, text: &str) {
        let shown = self.shown(text);
        let end = range.start + shown.len();
        self.text.splice(range, shown);
        self.selection = end..end;
    }

    /// `insertText:`, over the marked text if there is some.
    pub(crate) fn insert(&mut self, text: &str) -> Vec<TypingEdit> {
        let mut edits = Vec::new();
        let is_break = matches!(text, "\n" | "\r" | "\r\n");
        if is_break || text == "\t" {
            edits.extend(self.unmark());
            self.put(self.selection(), text);
            edits.push(if is_break {
                TypingEdit::Return
            } else {
                TypingEdit::Tab
            });
        } else if let Some(marked) = self.marked.take() {
            self.put(marked.range, text);
            edits.push(TypingEdit::Commit(text.into()));
        } else if !text.is_empty() {
            self.put(self.selection(), text);
            edits.push(TypingEdit::Insert(text.into()));
        }
        edits
    }

    /// `replaceRange:withText:`: a correction, a prediction taken, dictation.
    /// A caret elsewhere stays with the text it was in.
    pub(crate) fn replace(&mut self, range: Range<usize>, text: &str) -> Vec<TypingEdit> {
        let range = self.whole(range);
        if self.marked().as_ref() == Some(&range) {
            return self.insert(text);
        }
        // Two spaces are made a full stop, which no trait turns off: the first
        // is replaced, then the second typed. Declined, both are spaces.
        let full_stop = text == "." && self.text[range.clone()] == [u16::from(b' ')];
        if self.verbatim && full_stop && self.selection == (range.end..range.end) {
            return Vec::new();
        }
        let mut edits = self.unmark();
        let before = self.selection();
        // A word the keyboard looked at and left, which it does at every
        // space: no edit, to an app that saves or checks each. Held against
        // `text` as it is: as bullets, any two passwords of a length are one.
        if before.is_empty() && !range.is_empty() && self.text[range.clone()] == units(text) {
            return edits;
        }
        let after = self.len() - range.end;
        edits.extend(self.select(range.clone()));
        if text.is_empty() {
            if !range.is_empty() {
                edits.extend(self.delete_backward());
            }
        } else {
            edits.extend(self.insert(text));
        }
        let end = self.len() - after;
        let moved = |at: usize| {
            if at <= range.start {
                at
            } else if at <= range.end {
                end
            } else {
                at - range.end + end
            }
        };
        edits.extend(self.select(moved(before.start)..moved(before.end)));
        edits
    }

    /// `setSelectedTextRange:`. Inside the marked text it is the composition's
    /// own cursor; outside, it ends the composition.
    pub(crate) fn select(&mut self, range: Range<usize>) -> Vec<TypingEdit> {
        let range = self.whole(range);
        let inside = |marked: &Range<usize>| marked.start <= range.start && range.end <= marked.end;
        if self.marked().as_ref().is_some_and(inside) {
            self.selection = range;
            return Vec::new();
        }
        let mut edits = self.unmark();
        if range != self.selection {
            self.selection = range.clone();
            edits.push(TypingEdit::Select(range));
        }
        edits
    }

    /// `setMarkedText:selectedRange:`: the whole composition each time. One
    /// begun over a selection takes its place.
    pub(crate) fn set_marked(&mut self, text: &str, cursor: Range<usize>) -> Vec<TypingEdit> {
        let mut edits = Vec::new();
        let was = match self.marked.take() {
            Some(marked) => marked.range,
            None if text.is_empty() => return edits,
            None => {
                if !self.selection.is_empty() {
                    edits.extend(self.delete_backward());
                }
                self.selection()
            }
        };
        let start = was.start;
        self.put(was, text);
        let range = start..self.selection.end;
        // The cursor counts in `text`, which bullets are not as long as.
        let from = utf16_units_to_byte_offset(text, cursor.start);
        let to = utf16_units_to_byte_offset(text, cursor.end.max(cursor.start));
        edits.push(TypingEdit::Preedit(
            text.into(),
            (!text.is_empty()).then_some((from, to)),
        ));
        if !text.is_empty() {
            let place = |byte: usize| start + self.shown(&text[..byte]).len();
            self.selection = place(from)..place(to);
            self.marked = Some(Marked {
                range,
                text: text.into(),
            });
        }
        edits
    }

    /// `unmarkText`: the composition stands as it is.
    pub(crate) fn unmark(&mut self) -> Vec<TypingEdit> {
        let Some(marked) = self.marked.take() else {
            return Vec::new();
        };
        self.selection = marked.range.end..marked.range.end;
        vec![TypingEdit::Commit(marked.text)]
    }

    pub(crate) fn delete_backward(&mut self) -> Vec<TypingEdit> {
        if let Some(marked) = &self.marked {
            let mut left = marked.text.clone();
            left.pop();
            let end = units(&left).len();
            return self.set_marked(&left, end..end);
        }
        let mut gone = self.selection();
        if gone.is_empty() {
            let before = self.text_in(0..gone.end);
            let start = rinch_words::backspace_start(&before, before.len());
            gone.start = units(&before[..start]).len();
        }
        self.put(gone, "");
        // At the very start too: an editor joins two blocks there.
        vec![TypingEdit::Backspace]
    }

    /// Hold the copy against the field, once the app has done every edit, and
    /// answer what was not as the keyboard believes.
    pub(crate) fn reconcile(&mut self, now: &TypingState) -> Corrected {
        self.verbatim = !now.traits.autocorrect;
        let selection = units(&now.text[..now.selection.start]).len()
            ..units(&now.text[..now.selection.end]).len();
        let same_field = self.field == Some(now.field) && self.secure == now.traits.secure;
        if same_field {
            // A composition that began or ended without the keyboard: ended by
            // the app, or by a press.
            let agrees = now.composing == self.marked.is_some();
            if agrees && !now.knows_text {
                return Corrected::default();
            }
            let mut committed = self.text.clone();
            if let Some(marked) = self.marked() {
                committed.drain(marked);
            }
            if agrees && now.knows_text && committed == units(&now.text) {
                let at = self.marked().map_or(self.selection(), |m| m.start..m.start);
                // A composition is drawn at the caret, so that one has to be
                // the same; the cursor inside it is the keyboard's.
                if at == selection {
                    return Corrected::default();
                }
                if self.marked.is_none() {
                    self.selection = selection;
                    return Corrected {
                        text: false,
                        selection: true,
                    };
                }
            }
        }
        *self = Self {
            field: Some(now.field),
            text: units(&now.text),
            selection,
            marked: None,
            secure: now.traits.secure,
            verbatim: self.verbatim,
        };
        Corrected {
            text: true,
            selection: true,
        }
    }
}

#[cfg(test)]
#[path = "typing_mirror_tests.rs"]
mod tests;

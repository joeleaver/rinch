//! Reading a block's text once: its string, its mark spans and its atom chars.

use yrs::types::text::YChange;
use yrs::{Any, Assoc, IndexedSequence, Out, ReadTxn, Text, TextRef};

use rinch_editor_core::{AttrValue, Attrs};

use super::overlay::TEXT_SCANS;
use super::{ATOM_FOR, ATOM_ID, ATOM_STAMP};
use crate::attr_value::decode_mark_value;
use crate::error::{CollabError, Result};
use crate::projection::{ATOM_MARK, ATOM_PLACEHOLDER};

/// One char of a block's text carrying an `@atom` value, as written.
#[derive(Debug, Clone)]
pub(crate) struct AtomChar {
    /// Char offset in the block's text.
    pub index: usize,
    /// UTF-16 offset in the block's text.
    pub u16: u32,
    /// Whether the char is the placeholder (an `@atom` over any other char is a stray
    /// the next local edit clears; it is never an atom).
    pub placeholder: bool,
    /// The `@atom` value without [`ATOM_ID`] and [`ATOM_FOR`]: the atom's type and
    /// attrs when the char was written.
    pub value: Attrs,
    /// The value's [`ATOM_ID`].
    pub carried: Option<String>,
    /// The value's [`ATOM_FOR`]: the char the [`ATOM_ID`] was written for.
    pub carried_for: Option<String>,
}

impl AtomChar {
    /// The atom's identity: its carried id when that was written for this char, or its
    /// char's yrs id. `None` only for a char yrs cannot locate, which a live char always
    /// is.
    pub fn identity<T: ReadTxn>(&self, txn: &T, text: &TextRef) -> Option<String> {
        let own = char_id(txn, text, self.u16)?;
        match (&self.carried, &self.carried_for) {
            (Some(id), Some(target)) if *target == own => Some(id.clone()),
            _ => Some(own),
        }
    }

    /// Whether this char's identity is a carried one (written for it), not its own id.
    pub(super) fn carries<T: ReadTxn>(&self, txn: &T, text: &TextRef) -> bool {
        self.carried.is_some()
            && self.carried_for.is_some()
            && self.carried_for == char_id(txn, text, self.u16)
    }
}

/// The yrs id of the char at UTF-16 offset `u16`, as `"<client>:<clock>"`.
pub(super) fn char_id<T: ReadTxn>(txn: &T, text: &TextRef, u16: u32) -> Option<String> {
    let sticky = text.sticky_index(txn, u16, Assoc::After)?;
    let id = sticky.id()?;
    Some(format!("{}:{}", id.client, id.clock))
}

/// A block's text read once: the string, the spans of every attribute but `@atom`, and
/// every char carrying `@atom`.
pub(crate) struct ScannedText {
    pub text: String,
    pub spans: Vec<(String, Attrs, usize, usize)>,
    pub atoms: Vec<AtomChar>,
}

/// Read a `Text` as [`ScannedText`]. Fails loud on an embedded value and on a
/// formatting value [`decode_mark_value`] refuses.
pub(crate) fn scan_text<T: ReadTxn>(txn: &T, text: &TextRef) -> Result<ScannedText> {
    TEXT_SCANS.with(|c| c.set(c.get() + 1));
    let mut s = String::new();
    let mut chars = 0usize;
    let mut u16 = 0u32;
    let mut spans = Vec::new();
    let mut atoms: Vec<AtomChar> = Vec::new();
    for chunk in text.diff(txn, YChange::identity) {
        let Out::Any(Any::String(part)) = &chunk.insert else {
            return Err(CollabError::unsupported(
                "an embedded value inside a block's text is not supported; an inline \
                 atom is projected as a placeholder char with an `@atom` attribute, \
                 never as a yrs embed",
            ));
        };
        let start = chars;
        let n = part.chars().count();
        let mut atom_value: Option<&Any> = None;
        if let Some(attrs) = &chunk.attributes {
            for (name, value) in attrs.iter() {
                // A cleared format can linger as an explicit null; it is not a mark.
                if matches!(value, Any::Null | Any::Undefined) || name.as_ref() == ATOM_STAMP {
                    continue;
                }
                if name.as_ref() == ATOM_MARK {
                    atom_value = Some(value);
                } else {
                    spans.push((
                        name.to_string(),
                        decode_mark_value(value)?,
                        start,
                        start + n,
                    ));
                }
            }
        }
        if let Some(value) = atom_value {
            let decoded = decode_mark_value(value)?;
            let carried = match decoded.get(ATOM_ID) {
                None => None,
                Some(AttrValue::Str(id)) => Some(id.to_string()),
                Some(other) => {
                    return Err(CollabError::schema(format!(
                        "an inline atom's `{ATOM_ID}` must be a string, got {other:?}"
                    )));
                }
            };
            let carried_for = match decoded.get(ATOM_FOR) {
                Some(AttrValue::Str(id)) => Some(id.to_string()),
                _ => None,
            };
            let stripped = decoded.without(ATOM_ID).without(ATOM_FOR);
            let mut at = u16;
            for (k, c) in part.chars().enumerate() {
                atoms.push(AtomChar {
                    index: start + k,
                    u16: at,
                    placeholder: c == ATOM_PLACEHOLDER,
                    value: stripped.clone(),
                    carried: carried.clone(),
                    carried_for: carried_for.clone(),
                });
                at += c.len_utf16() as u32;
            }
        }
        s.push_str(part);
        chars += n;
        u16 += part.chars().map(|c| c.len_utf16() as u32).sum::<u32>();
    }
    Ok(ScannedText {
        text: s,
        spans,
        atoms,
    })
}

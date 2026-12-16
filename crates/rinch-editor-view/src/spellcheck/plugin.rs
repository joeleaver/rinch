//! [`SpellcheckPlugin`]: the misspelled words as decorations, mapped through
//! every transaction.

use std::any::Any;
use std::rc::Rc;

use rinch_editor_core::pos::Pos;
use rinch_editor_core::state::{EditorState, Transaction};
use rinch_editor_core::transform::Mapping;
use rinch_editor_core::{Attrs, Decoration, DecorationSet, Node, Plugin, PluginKey};

use super::{
    META, SPELL_ERROR_CLASS, SPELLCHECK_KEY, Skip, SpellMeta, SpellState, fresh_generation,
};

/// Marks misspelled words (see the module docs). Its state lives in the
/// editor state.
///
/// `create_editor` installs one with the defaults when the app has spellcheck
/// configured; an editor built with [`EditorHandle::new`](crate::handle::EditorHandle::new) and its own plugin
/// list adds one itself (`SpellcheckPlugin::new()`), and the handle drives it
/// the same way. Everything is checked by default, as in Chrome;
/// [`skip_nodes`](Self::skip_nodes) and [`skip_marks`](Self::skip_marks)
/// leave text out by node type (`code_block`) or mark (`code`), and a
/// textblock whose host element, or an element between it and the editor's
/// container, says `spellcheck="false"` is not checked either.
#[derive(Debug, Default, Clone)]
pub struct SpellcheckPlugin {
    skip: Skip,
}

impl SpellcheckPlugin {
    /// Everything checked.
    pub fn new() -> Self {
        Self::default()
    }

    /// Never check text inside nodes of these types (a textblock or any
    /// ancestor of it), such as `"code_block"`.
    pub fn skip_nodes<I, S>(mut self, types: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.skip.nodes = types.into_iter().map(Into::into).collect();
        self
    }

    /// Never mark text that carries one of these marks, such as `"code"`.
    pub fn skip_marks<I, S>(mut self, marks: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.skip.marks = marks.into_iter().map(Into::into).collect();
        self
    }
}

impl Plugin for SpellcheckPlugin {
    fn key(&self) -> PluginKey {
        SPELLCHECK_KEY
    }

    fn init_state(&self, _doc: &Node) -> Option<Rc<dyn Any>> {
        Some(Rc::new(SpellState {
            generation: fresh_generation(),
            skip: Rc::new(self.skip.clone()),
            ..SpellState::default()
        }))
    }

    fn apply(
        &self,
        tr: &Transaction,
        _old: &EditorState,
        new_doc: &Node,
        prev: Option<&dyn Any>,
    ) -> Option<Rc<dyn Any>> {
        let prev = prev.and_then(|p| p.downcast_ref::<SpellState>());
        let meta = tr
            .get_meta(META)
            .and_then(|m| m.downcast_ref::<SpellMeta>());
        if !tr.doc_changed() && meta.is_none() {
            // Nothing for the spellchecker: keep the same state.
            return Some(Rc::new(prev.cloned().unwrap_or_default()));
        }
        let mut st = prev.cloned().unwrap_or_default();
        let whole = (0, new_doc.content_size());
        if tr.doc_changed() {
            st.generation = fresh_generation();
            let mapping = tr.mapping();
            let changed = changed_ranges(mapping);
            st.marks = st
                .marks
                .iter()
                .filter_map(|&(a, b)| {
                    let (a, b) = (mapping.map(a, 1), mapping.map(b, -1));
                    (a < b && !changed.iter().any(|&c| touches(c, (a, b), new_doc)))
                        .then_some((a, b))
                })
                .collect();
            if st.activated {
                let mut dirty: Vec<(usize, usize)> = st
                    .dirty
                    .iter()
                    .map(|&(a, b)| (mapping.map(a, -1), mapping.map(b, 1)))
                    .collect();
                dirty.extend(changed);
                st.dirty = merge(dirty);
            }
        }
        match meta {
            Some(SpellMeta::Activate) if !st.activated => {
                st.activated = true;
                st.generation = fresh_generation();
                st.dirty = vec![whole];
            }
            Some(SpellMeta::Clear) => {
                st.marks.clear();
                st.generation = fresh_generation();
                st.dirty.clear();
            }
            Some(SpellMeta::Reset) => {
                st.marks.clear();
                st.generation = fresh_generation();
                st.dirty = if st.activated {
                    vec![whole]
                } else {
                    Vec::new()
                };
            }
            Some(SpellMeta::Drop(gone)) => {
                st.marks.retain(|m| !gone.contains(m));
            }
            Some(SpellMeta::Result {
                generation,
                checked,
                found,
                upto,
            }) if st.activated && *generation == st.generation => {
                st.marks
                    .retain(|&(a, b)| !checked.iter().any(|&(c, d)| a < d && b > c));
                st.marks.extend(found.iter().copied());
                st.marks.sort_unstable();
                match *upto {
                    None => st.dirty.clear(),
                    Some(p) => {
                        st.dirty = st
                            .dirty
                            .iter()
                            .filter(|&&(_, b)| b > p)
                            .map(|&(a, b)| (a.max(p), b))
                            .collect();
                    }
                }
            }
            _ => {}
        }
        Some(Rc::new(st))
    }

    fn decorations(&self, state: &EditorState) -> DecorationSet {
        let Some(st) = state.plugin_state::<SpellState>(SPELLCHECK_KEY) else {
            return DecorationSet::empty();
        };
        if st.marks.is_empty() {
            return DecorationSet::empty();
        }
        let attrs = Attrs::new().with("class", SPELL_ERROR_CLASS);
        DecorationSet::new(
            st.marks
                .iter()
                .map(|&(a, b)| Decoration::inline(Pos(a), Pos(b), attrs.clone()))
                .collect(),
        )
    }
}

/// The ranges of the new document a transaction changed: each step's
/// replaced range, mapped through the steps after it.
fn changed_ranges(mapping: &Mapping) -> Vec<(usize, usize)> {
    let maps = mapping.maps();
    let mut out = Vec::new();
    for (i, map) in maps.iter().enumerate() {
        let rest = mapping.slice(i + 1, maps.len());
        for r in map.ranges().as_chunks::<3>().0 {
            let new_size = if map.is_inverted() { r[1] } else { r[2] };
            out.push((rest.map(r[0], -1), rest.map(r[0] + new_size, 1)));
        }
    }
    out
}

/// Whether change `c` (new-document range) touches mark `m`: overlaps it, or
/// abuts it with anything but inserted white space (a space typed after a
/// word leaves the word as it was).
fn touches(c: (usize, usize), m: (usize, usize), doc: &Node) -> bool {
    if c.0 < m.1 && c.1 > m.0 {
        return true;
    }
    if c.1 == m.0 {
        return c.0 == c.1 || !char_at(doc, c.1 - 1).is_some_and(char::is_whitespace);
    }
    if c.0 == m.1 {
        return c.0 == c.1 || !char_at(doc, c.0).is_some_and(char::is_whitespace);
    }
    false
}

/// The character of a text node at document position `pos`.
fn char_at(doc: &Node, pos: usize) -> Option<char> {
    let mut found = None;
    doc.nodes_between(pos, pos + 1, &mut |node, at, _| {
        if let Some(text) = node.text()
            && at <= pos
            && pos < at + node.text_len()
        {
            found = text.chars().nth(pos - at);
        }
        found.is_none()
    });
    found
}

/// The text of document range `a..b` (an inline leaf contributes nothing).
pub(super) fn text_of(doc: &Node, a: usize, b: usize) -> String {
    let mut out = String::new();
    doc.nodes_between(a, b, &mut |node, at, _| {
        if let Some(t) = node.text() {
            let from = a.max(at) - at;
            let to = b.min(at + node.text_len()).saturating_sub(at);
            out.extend(t.chars().skip(from).take(to.saturating_sub(from)));
        }
        true
    });
    out
}

/// Sorted, merged ranges.
fn merge(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

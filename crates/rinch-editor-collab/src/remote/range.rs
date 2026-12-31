//! Where a selection goes that is not a caret.

use std::ops::Range;

use rinch_editor_core::{Node, Pos, Selection};

use super::atoms::AtomIds;
use super::held::HeldEnds;
use super::middle::Edit;
use super::{cell_of, kept, touches};
use crate::projection::CollabDoc;

/// The CRDT an update was just applied to, with what is known of the selection before it.
#[derive(Clone, Copy)]
pub(crate) struct Applied<'a> {
    pub(crate) cdoc: &'a CollabDoc,
    /// The model was the CRDT's read before the update.
    pub(crate) in_step: bool,
    /// The selection held before the update: `None` when it is no text selection, or the
    /// model was not the CRDT's read, so that no position of it names a character.
    pub(crate) held: Option<&'a HeldEnds>,
}

/// An update to the model: the document before it and after it, and what is known of where
/// it came from.
#[derive(Clone, Copy)]
pub(super) struct Change<'a> {
    pub(super) old: &'a Node,
    pub(super) target: &'a Node,
    pub(super) ids: Option<&'a AtomIds<'a>>,
    pub(super) applied: Option<Applied<'a>>,
}

impl Change<'_> {
    /// What the update left where it was ([`kept::kept`]), if that can be told. `edits` is
    /// what turns the one document into the other, if they were compared node by node.
    pub(super) fn kept(&self, edits: Option<&[Edit]>) -> Option<Vec<kept::Kept>> {
        let applied = self.applied.filter(|applied| applied.in_step)?;
        kept::kept(applied.cdoc, (self.old, self.target), edits)
    }

    /// Where the range from `anchor` to `head` is now, or `None` if it is to be a caret.
    ///
    /// It stays a range only if both ends are told by the ids of the CRDT, are in the same
    /// order as before, and in one table cell or both in none, and the update did nothing
    /// between them ([`touches::touches`]): what is typed next deletes all of it.
    ///
    /// Without a CRDT to ask nothing tells who wrote what: then `by_text` says where the ends
    /// are, and the range must hold exactly what it held.
    pub(super) fn range(
        &self,
        anchor: usize,
        head: usize,
        by_text: impl Fn(usize) -> Option<usize>,
    ) -> Option<(usize, usize)> {
        let now = match self.applied {
            Some(applied) => self.ends(applied, anchor, head)?,
            None => (by_text(anchor)?, by_text(head)?),
        };
        let in_order = now.0 != now.1 && (now.0 < now.1) == (anchor < head);
        let one_cell = cell_of(self.target, now.0) == cell_of(self.target, now.1);
        let was = anchor.min(head)..anchor.max(head);
        let is = now.0.min(now.1)..now.0.max(now.1);
        (in_order && one_cell && !self.reaches_into(&was, &is)).then_some(now)
    }

    /// Where the held caret, or the head of a held range, is by the ids of the CRDT
    /// ([`HeldEnds::caret`]). It was at `head`, and the text puts it at `paired`.
    pub(super) fn held_caret(&self, head: usize, paired: Option<usize>) -> Option<usize> {
        let applied = self.applied?;
        let held = applied.held?;
        // An update that adds and removes no top-level block leaves those it does not touch
        // the very same nodes (`CollabDoc::read_changed`).
        let index = self.old.resolve(Pos(head)).ok()?.index(0);
        let (was, is) = (self.old.content(), self.target.content());
        if paired.is_some()
            && let Some((was, is)) = was.maybe_child(index).zip(is.maybe_child(index))
            && was.same_ref(is)
        {
            return paired;
        }
        let docs = (self.old, self.target);
        held.caret((head, paired), applied.cdoc, docs)
    }

    /// Both ends, each in a top-level block the update left alone, or beside its character.
    fn ends(&self, applied: Applied, anchor: usize, head: usize) -> Option<(usize, usize)> {
        let held = applied.held?;
        if let Some(ends) = self
            .unmoved(applied.cdoc, anchor)
            .zip(self.unmoved(applied.cdoc, head))
        {
            return Some(ends);
        }
        let (a, h) = held.range((anchor, head), applied.cdoc, (self.old, self.target));
        a.zip(h)
    }

    /// Where `pos` is if the update inserted and deleted no top-level block and did not touch
    /// the one `pos` is in, which is then the one at the same index.
    fn unmoved(&self, cdoc: &CollabDoc, pos: usize) -> Option<usize> {
        let touched = cdoc.last_apply.as_ref()?.top_level_blocks()?;
        // With a block the model does not show, an index in the CRDT is not one in the model.
        if cdoc.top_void || self.old.child_count() != self.target.child_count() {
            return None;
        }
        let index = self.old.resolve(Pos(pos)).ok()?.index(0);
        if touched.binary_search(&(index as u32)).is_ok()
            || self.old.content().maybe_child(index)? != self.target.content().maybe_child(index)?
        {
            return None;
        }
        let start = |doc: &Node| -> usize {
            let before = &doc.content().children()[..index];
            before.iter().map(Node::node_size).sum()
        };
        Some(start(self.target) + (pos - start(self.old)))
    }

    /// Whether the update may have done anything in the range `is`, which was `was`.
    fn reaches_into(&self, was: &Range<usize>, is: &Range<usize>) -> bool {
        match self.applied {
            Some(applied) => touches::touches(applied.cdoc, self.target, self.ids, is),
            None => {
                let held =
                    |doc: &Node, range: &Range<usize>| doc.slice(range.start, range.end).ok();
                held(self.old, was) != held(self.target, is)
            }
        }
    }

    /// What becomes of `selection` when no position moves (nothing changed by value, or
    /// only attributes of atoms did): `None` if it stands as it is. A caret can move all the
    /// same: with one of two equal words deleted and written again on its other side.
    ///
    /// A selected **node** always does, also one with another attribute now: the user chose
    /// that object, whatever it says, and its node view stays in use.
    pub(super) fn where_nothing_moves(&self, selection: &Selection) -> Option<Selection> {
        let (anchor, head) = (selection.anchor().0, selection.head().0);
        let caret = || self.held_caret(head, Some(head)).unwrap_or(head);
        match selection {
            Selection::Text(_) if anchor != head => match self.range(anchor, head, Some) {
                Some(now) if now == (anchor, head) => None,
                Some((anchor, head)) => Some(Selection::text(Pos(anchor), Pos(head))),
                None => Some(Selection::cursor(Pos(caret()))),
            },
            Selection::Text(_) => Some(caret())
                .filter(|now| *now != head)
                .map(|now| Selection::cursor(Pos(now))),
            Selection::Node(_) => None,
            Selection::Cell(_) => {
                // Any cell of the table may be among the selected ones.
                let row = self.old.resolve(Pos(head)).ok()?;
                let table = row.depth().checked_sub(1)?;
                let size = row.node(table).content_size();
                let table = row.start(table)..row.start(table) + size;
                self.reaches_into(&table, &table).then(|| {
                    Selection::near_text(self.target, Pos(head), 1)
                        .unwrap_or_else(|| Selection::cursor(Pos(head)))
                })
            }
        }
    }

    /// The caret for a selection that ends as one where nothing else says: in the text
    /// nearest to `at` of the new document. With no text there is only an atom to select,
    /// and not one the update put there.
    pub(super) fn near(&self, at: Pos) -> Selection {
        Selection::near_text(self.target, at, 1).unwrap_or_else(|| {
            let near = Selection::near(self.target, at, 1);
            let range = near.from().0..near.to().0;
            match self.applied {
                Some(_) if !range.is_empty() && self.reaches_into(&range, &range) => {
                    Selection::cursor(Pos(range.start))
                }
                _ => near,
            }
        })
    }
}

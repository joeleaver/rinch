//! Whether a peer's update reached into a range that is to stay selected.

use std::collections::HashMap;
use std::ops::Range;

use yrs::branch::{Branch, BranchID};
use yrs::types::PathSegment;
use yrs::{Array, ArrayRef, MapRef, Out, ReadTxn, Transact};

use rinch_editor_core::Node;

use super::atoms::{AtomIds, inline_atoms, is_inline_atom};
use crate::projection::{
    ATTRS, CONTENT, CollabDoc, TEXT, block_text, child_map, map_is_void, model_view, node_content,
};
use crate::sticky::char_offset;
use crate::sync::{Edited, TypeEdit, UpdateEdits};
use crate::table::{cell_on_path, is_table_map, same_map};

/// Whether what was applied to `cdoc` since the model was last read from it (one update, or
/// several of which all but the last could not be read) did anything in `range` of `target`, the
/// document `cdoc` reads as now: put in or took out text, a block or an atom, or changed a
/// format, a type or an attribute of what is in there. Typing over the range would delete
/// what a peer did.
///
/// Told by the ids of what the update inserted and deleted ([`UpdateEdits`]), not by what
/// the document says: what a peer deletes and writes again the same is an edit. **A deletion
/// counts too**: an editor writes the least that makes the text what it is to be, so the `T`
/// a peer typed over "The plan" is the old `T` with the rest deleted, and nothing tells it
/// from a deletion.
///
/// A node's type and attributes are at its start, so those of a block the range only begins
/// or lies in are not in the range. **Any doubt is a yes**: a lost selection costs less than
/// a peer's work.
///
/// Costs what the update changed, whatever the length of the range.
pub(super) fn touches(
    cdoc: &CollabDoc,
    target: &Node,
    ids: Option<&AtomIds>,
    range: &Range<usize>,
) -> bool {
    let Some(edits) = cdoc.last_apply.as_ref().map(|c| &c.edits) else {
        return true;
    };
    if edits.unknown || changes_an_atom(edits, target, ids, range) {
        return true;
    }
    let mut starts = Vec::with_capacity(target.child_count());
    let mut at = 0;
    for child in target.content().children() {
        starts.push(at);
        at += child.node_size();
    }
    let txn = cdoc.doc.transact();
    let mut search = Search {
        cdoc,
        txn: &txn,
        range,
        starts,
        cells: HashMap::new(),
        shown: HashMap::new(),
    };
    let mut edits = edits.in_types.iter();
    edits.any(|edit| search.reaches(edit, &cdoc.content, target) != Some(false))
}

/// Whether an inline atom in `range` got another attribute: those are not kept with the
/// atom but by its identity (`crate::atoms`).
fn changes_an_atom(
    edits: &UpdateEdits,
    target: &Node,
    ids: Option<&AtomIds>,
    range: &Range<usize>,
) -> bool {
    if edits.atoms.is_empty() || ids.is_some_and(|ids| ids.none) {
        return false;
    }
    let known = ids
        .and_then(|ids| ids.inline)
        .map(|inline| inline.new)
        .filter(|new| new.len() == inline_atoms(target));
    let mut passed = 0;
    let mut found = false;
    target.nodes_between(0, target.content_size(), &mut |node, at, _| {
        if is_inline_atom(node) {
            let id = known.and_then(|known| known[passed].as_ref());
            found |= range.contains(&at) && id.is_none_or(|id| edits.atoms.contains(id));
            passed += 1;
        }
        true
    });
    found
}

/// Looks for one range in the document and in the CRDT side by side.
struct Search<'a, T: ReadTxn> {
    cdoc: &'a CollabDoc,
    txn: &'a T,
    range: &'a Range<usize>,
    /// Where each top-level block starts.
    starts: Vec<usize>,
    /// For each table met that the range is in or around, the cell that has all of the range
    /// in its content, if one has.
    cells: HashMap<BranchID, Option<Cell>>,
    /// For each list met that holds a container the model does not show, which child each
    /// of its items is.
    shown: HashMap<BranchID, Vec<Option<usize>>>,
}

#[derive(Clone)]
struct Cell {
    map: MapRef,
    node: Node,
    /// Where its content starts.
    content: usize,
}

impl<T: ReadTxn> Search<'_, T> {
    /// Whether `edit` is in the range. `None` when it cannot be told where it is.
    fn reaches(&mut self, edit: &TypeEdit, content: &ArrayRef, target: &Node) -> Option<bool> {
        let path: Vec<PathSegment> = edit.path.iter().cloned().collect();
        let mut path = path.as_slice();
        let (mut list, mut parent, mut start) = (content.clone(), target.clone(), 0);
        loop {
            let [PathSegment::Index(raw), rest @ ..] = path else {
                return match (&edit.what, path) {
                    (Edited::Items(items), []) => self.has_item(items, &list, &parent, start),
                    _ => None,
                };
            };
            let Some(index) = self.shown(&list, &parent, *raw)? else {
                // Nothing is left in it: to the model it was taken out.
                let at = self.gap(&list, &parent, start, *raw)?;
                return Some(self.overlaps(at, at));
            };
            let node = parent.content().maybe_child(index)?.clone();
            let at = self.child_start(&parent, start, index);
            if !self.overlaps(at, at + node.node_size()) {
                return Some(false);
            }
            let map = child_map(self.txn, &list, *raw)?;
            let (key, rest) = match rest {
                // Its kind is what it is at its start; its content is what it holds.
                [] => match &edit.what {
                    Edited::Keys(keys) => {
                        let replaced = |key: &std::sync::Arc<str>| matches!(&**key, TEXT | CONTENT);
                        return Some(self.range.contains(&at) || keys.iter().any(replaced));
                    }
                    _ => return None,
                },
                [PathSegment::Key(key), rest @ ..] => (&**key, rest),
                [PathSegment::Index(_), ..] => return None,
            };
            if key == ATTRS {
                return Some(self.range.contains(&at));
            }
            if is_table_map(self.txn, &map) {
                // Around the range, only the cell it is in matters; else all of it does.
                let Some(cell) = self.cell(&map, &node, at)? else {
                    return Some(true);
                };
                let tail = &path[1..];
                let Some((changed, rest)) = cell_on_path(self.txn, &map, tail) else {
                    return Some(false);
                };
                if !same_map(&changed, &cell.map) {
                    return Some(false);
                }
                path = match rest {
                    [] => match &edit.what {
                        Edited::Keys(keys) => {
                            return Some(keys.iter().any(|key| &**key == CONTENT));
                        }
                        _ => return None,
                    },
                    [PathSegment::Key(key), rest @ ..] if &**key == CONTENT => rest,
                    // The cell's own attributes: the range is inside it.
                    _ => return Some(false),
                };
                list = node_content(self.txn, &cell.map)?;
                (parent, start) = (cell.node, cell.content);
                continue;
            }
            match (key, rest, &edit.what) {
                (TEXT, [], Edited::Text(stretches)) => {
                    return self.has_text(stretches, &map, &node, at + 1);
                }
                (CONTENT, ..) => {
                    list = node_content(self.txn, &map)?;
                    (parent, start, path) = (node, at + 1, rest);
                }
                _ => return None,
            }
        }
    }

    /// Whether the range has any of `from..to` in it, or an empty one between its ends.
    fn overlaps(&self, from: usize, to: usize) -> bool {
        from < self.range.end && to > self.range.start
    }

    /// Where child `index` of `parent`, whose content is at `start`, is.
    fn child_start(&self, parent: &Node, start: usize, index: usize) -> usize {
        if start == 0 {
            return self.starts[index];
        }
        let before = &parent.content().children()[..index];
        start + before.iter().map(Node::node_size).sum::<usize>()
    }

    /// Which child of `parent` the item `raw` of its `list` is: `Some(None)` for one the
    /// model does not show (a container with nothing in it).
    fn shown(&mut self, list: &ArrayRef, parent: &Node, raw: u32) -> Option<Option<usize>> {
        if list.len(self.txn) as usize == parent.child_count() {
            return Some(Some(raw as usize));
        }
        let txn = self.txn;
        let shown = self
            .shown
            .entry(AsRef::<Branch>::as_ref(list).id())
            .or_insert_with(|| {
                let mut next = 0..;
                let child = |item| match item {
                    Out::YMap(map) if !map_is_void(txn, &map) => next.next(),
                    _ => None,
                };
                list.iter(txn).map(child).collect()
            });
        shown.get(raw as usize).copied()
    }

    /// Where something that stood right before the item `raw` of `list`, or that item if
    /// the model does not show it, was: before the next one the model shows.
    fn gap(&mut self, list: &ArrayRef, parent: &Node, start: usize, raw: u32) -> Option<usize> {
        for raw in raw..list.len(self.txn) {
            if let Some(index) = self.shown(list, parent, raw)? {
                return Some(self.child_start(parent, start, index));
            }
        }
        Some(start + parent.content_size())
    }

    fn has_item(
        &mut self,
        items: &[Range<u32>],
        list: &ArrayRef,
        parent: &Node,
        start: usize,
    ) -> Option<bool> {
        for gap in items.iter().filter(|items| items.is_empty()) {
            let at = self.gap(list, parent, start, gap.start)?;
            if self.overlaps(at, at) {
                return Some(true);
            }
        }
        for raw in items.iter().cloned().flatten() {
            if let Some(index) = self.shown(list, parent, raw)? {
                let node = parent.content().maybe_child(index)?;
                let at = self.child_start(parent, start, index);
                if self.overlaps(at, at + node.node_size()) {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    /// Whether the range has any of `stretches` of the text of `map` in it, which `node`
    /// shows from `start` on.
    fn has_text(
        &self,
        stretches: &[Range<u32>],
        map: &MapRef,
        node: &Node,
        start: usize,
    ) -> Option<bool> {
        let text = block_text(self.txn, map)?;
        let (stored, view) = model_view(self.txn, &text, node)?;
        let place = |offset: u32| start + view.before[char_offset(&stored, offset)];
        let mut stretches = stretches.iter();
        Some(stretches.any(|s| self.overlaps(place(s.start), place(s.end))))
    }

    /// The cell of the table `node` at `at` that has all of the range in its content, if one
    /// has. `None` when the table does not read as `node`.
    fn cell(&mut self, map: &MapRef, node: &Node, at: usize) -> Option<Option<Cell>> {
        let id = AsRef::<Branch>::as_ref(map).id();
        if let Some(known) = self.cells.get(&id) {
            return Some(known.clone());
        }
        let mut found = None;
        let mut row_at = at + 1;
        for (i, row) in node.content().children().iter().enumerate() {
            let mut cell_at = row_at + 1;
            for (k, cell) in row.content().children().iter().enumerate() {
                let end = cell_at + cell.node_size();
                if self.range.start > cell_at && self.range.end < end {
                    found = Some((i, k, cell.clone(), cell_at + 1));
                }
                cell_at = end;
            }
            row_at += row.node_size();
        }
        let cell = match found {
            None => None,
            Some((i, k, node, content)) => Some(Cell {
                map: self
                    .cdoc
                    .grid(self.txn, map)
                    .ok()?
                    .get(i)?
                    .get(k)?
                    .clone()?,
                node,
                content,
            }),
        };
        self.cells.insert(id, cell.clone());
        Some(cell)
    }
}

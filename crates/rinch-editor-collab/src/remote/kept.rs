//! What an update left where it was, by the ids of the CRDT.

use std::ops::Range;

use yrs::types::PathSegment;
use yrs::{Array, ArrayRef, MapRef, ReadTxn, Transact};

use rinch_editor_core::Node;

use super::carry::flat_units;
use super::middle;
use crate::projection::{ATTRS, CONTENT, CollabDoc, TEXT, child_maps, node_content};
use crate::sync::{Edited, Replaced, TypeEdit, UpdateEdits};
use crate::table::{cell_on_path, is_table_map, same_map};

/// A stretch of a document an update left as it was: where it starts in the document before
/// the update, where in the one after it, and how long it is.
pub(super) type Kept = (usize, usize, usize);

/// Everything the update last applied to `cdoc` left of `old`, the document `cdoc` read as
/// before it, in `target`, the one it reads as now: each character, and each start and end of
/// a node, that is the same item of the CRDT before and after. In order, and apart.
///
/// This is what the undo history follows a peer's change by. The two documents compared as
/// text cannot tell which of two equal words a peer deleted, or which of three equal letters
/// is the one it typed (#4007).
///
/// Where the documents do not read as they are stored (a container the model does not show, a
/// line break shown as text in a code block, a table that got another grid), nothing in there
/// is said to be kept. Nor is anything in two blocks or more that hold another text now, most
/// of it: a paragraph moved past others is written as each of them given the text of the next,
/// and only the texts tell which went where.
///
/// `None` when it is not known all the update did.
///
/// `replaced` is what turns `old` into `target`, if they were compared node by node. An update
/// that did something to one text and nothing else, as a key does, costs what is in that text
/// ([`around_one_text`]); another costs one step per child of each node it changed something
/// in.
pub(super) fn kept(
    cdoc: &CollabDoc,
    (old, target): (&Node, &Node),
    replaced: Option<&[middle::Edit]>,
) -> Option<Vec<Kept>> {
    let edits = &cdoc.last_apply.as_ref()?.edits;
    if edits.unknown {
        return None;
    }
    if let Some(kept) = replaced.and_then(|by| around_one_text(edits, old, by)) {
        return Some(kept);
    }
    let paths: Vec<Vec<PathSegment>> = (edits.in_types.iter())
        .map(|edit| edit.path.iter().cloned().collect())
        .collect();
    let edits: Vec<Edit> = (edits.in_types.iter().zip(&paths))
        .map(|(edit, path)| Edit { path, edit })
        .collect();
    let mut walk = Walk {
        cdoc,
        txn: &cdoc.doc.transact(),
        notes: Notes::default(),
    };
    walk.children(&cdoc.content, (old, target), (0, 0), edits);
    let Notes { kept, rewritten } = walk.notes;
    Some(match &rewritten[..] {
        [] | [_] => kept,
        blocks => without(kept, blocks),
    })
}

/// [`kept`] for an update that did something to one text and to nothing else, and so to one
/// textblock at most: the one the documents differ in, wherever it is. All around it stayed,
/// and nothing there has to be looked at, however long the document or the table.
fn around_one_text(
    edits: &UpdateEdits,
    old: &Node,
    replaced: &[middle::Edit],
) -> Option<Vec<Kept>> {
    let ([edit], [middle::Edit::Replace { from, was, node }]) = (&edits.in_types[..], replaced)
    else {
        return None;
    };
    let is_text = matches!(edit.what, Edited::Text(_));
    if !is_text || !edits.atoms.is_empty() || !was.is_textblock() || !node.is_textblock() {
        return None;
    }
    let mut notes = Notes::default();
    let inside = from + 1;
    notes.keep((0, 0), inside);
    notes.text((was, node), (inside, inside), Some(edit));
    let ends = (inside + was.content_size(), inside + node.content_size());
    notes.keep(ends, old.content_size() - ends.0);
    Some(notes.kept)
}

/// `kept` without what is in `blocks` of the document before, both in order.
fn without(kept: Vec<Kept>, blocks: &[Range<usize>]) -> Vec<Kept> {
    let mut out = Vec::with_capacity(kept.len());
    let mut blocks = blocks.iter().peekable();
    for (mut old, mut new, mut len) in kept {
        while blocks.next_if(|block| block.end <= old).is_some() {}
        let mut inside = blocks.clone();
        while let Some(block) = inside.next_if(|block| block.start < old + len) {
            if block.start > old {
                out.push((old, new, block.start - old));
            }
            let gone = (block.end - old).min(len);
            (old, new, len) = (old + gone, new + gone, len - gone);
        }
        if len > 0 {
            out.push((old, new, len));
        }
    }
    out
}

/// An edit, and the path to it from the node the walk is at.
#[derive(Clone, Copy)]
struct Edit<'e> {
    path: &'e [PathSegment],
    edit: &'e TypeEdit,
}

impl<'e> Edit<'e> {
    fn at(self, path: &'e [PathSegment]) -> Self {
        Self { path, ..self }
    }
}

/// Walks the two documents and the CRDT side by side. Every pair is a node, or a position,
/// before the update and after it.
struct Walk<'a, T: ReadTxn> {
    cdoc: &'a CollabDoc,
    txn: &'a T,
    notes: Notes,
}

/// What was found to be kept.
#[derive(Default)]
struct Notes {
    kept: Vec<Kept>,
    /// The blocks, in the document before, that have less than half of their text left and
    /// another text.
    rewritten: Vec<Range<usize>>,
}

impl Notes {
    /// Note `len` positions as kept.
    fn keep(&mut self, (old, new): (usize, usize), len: usize) {
        match self.kept.last_mut() {
            Some((o, n, l)) if *o + *l == old && *n + *l == new => *l += len,
            _ if len > 0 => self.kept.push((old, new, len)),
            _ => {}
        }
    }

    /// The text of a block, which starts at `at`.
    fn text(&mut self, (old, new): (&Node, &Node), at: (usize, usize), edit: Option<&TypeEdit>) {
        let Some(edit) = edit else {
            if old.content_size() == new.content_size() {
                self.keep(at, old.content_size());
            }
            return;
        };
        // Offsets in the CRDT are in UTF-16 units, those of the model in characters. Where the
        // lengths agree as they are, each character is one unit.
        let fits = |old: usize, new: usize| {
            edit.text_len as usize == new && lengths_fit(old, new, &edit.replaced)
        };
        let (old_size, new_size) = (old.content_size(), new.content_size());
        let texts = match fits(old_size, new_size) {
            true => None,
            false => match flat_units(old).zip(flat_units(new)) {
                Some((old, new)) if fits(utf16(&old), utf16(&new)) => Some((old, new)),
                _ => return,
            },
        };
        let mut o = Units::of(texts.as_ref().map(|(old, _)| &old[..]));
        let mut n = Units::of(texts.as_ref().map(|(_, new)| &new[..]));
        let mut left = 0;
        let end = Replaced {
            at: edit.text_len,
            deleted: 0,
            inserted: 0,
        };
        for r in edit.replaced.iter().chain([&end]) {
            let from = (o.chars, n.chars);
            let len = (r.at as usize).saturating_sub(n.units);
            o.skip(len);
            n.skip(len);
            let len = n.chars - from.1;
            if o.chars - from.0 == len {
                self.keep((at.0 + from.0, at.1 + from.1), len);
                left += len;
            }
            o.skip(r.deleted as usize);
            n.skip(r.inserted as usize);
        }
        if left * 2 < old_size.min(new_size) {
            self.rewritten.push(at.0 - 1..at.0 + old_size + 1);
        }
    }
}

impl<T: ReadTxn> Walk<'_, T> {
    /// The children of two containers, whose content starts at `at`, stored in `list`.
    fn children(
        &mut self,
        list: &ArrayRef,
        (old, new): (&Node, &Node),
        mut at: (usize, usize),
        edits: Vec<Edit>,
    ) {
        let mut replaced: &[Replaced] = &[];
        let mut inside: Vec<(u32, Edit)> = Vec::with_capacity(edits.len());
        for edit in edits {
            match (edit.path, &edit.edit.what) {
                ([], Edited::Items(_)) => replaced = &edit.edit.replaced,
                ([PathSegment::Index(raw), rest @ ..], _) => inside.push((*raw, edit.at(rest))),
                _ => return,
            }
        }
        inside.sort_by_key(|(raw, _)| *raw);
        let mut changed: Vec<u32> = inside.iter().map(|(raw, _)| *raw).collect();
        changed.dedup();
        // A child the model does not show would put every index after it off.
        let (olds, news) = (old.content().children(), new.content().children());
        if news.len() != list.len(self.txn) as usize
            || !lengths_fit(olds.len(), news.len(), replaced)
        {
            return;
        }
        // Finding a child in the CRDT reads the list. A textblock is not asked for.
        let is_block = |raw: &u32| (news.get(*raw as usize)).is_some_and(|b| !b.is_textblock());
        let looked_up: Vec<u32> = changed.iter().copied().filter(is_block).collect();
        let maps = child_maps(self.txn, list, &looked_up);
        let mut maps = looked_up.into_iter().zip(maps).peekable();
        let mut changed = changed.into_iter().peekable();
        let mut inside = inside.into_iter().peekable();
        let size = |nodes: &[Node]| nodes.iter().map(Node::node_size).sum::<usize>();
        let mut replaced = replaced.iter().peekable();
        let (mut i, mut k) = (0, 0);
        loop {
            while let Some(r) = replaced.next_if(|r| r.at as usize == k) {
                let (deleted, inserted) = (r.deleted as usize, r.inserted as usize);
                at.0 += size(&olds[i..i + deleted]);
                at.1 += size(&news[k..k + inserted]);
                (i, k) = (i + deleted, k + inserted);
            }
            // What the update did to a child it put in.
            while changed.next_if(|raw| (*raw as usize) < k).is_some() {}
            while maps.next_if(|(raw, _)| (*raw as usize) < k).is_some() {}
            while inside.next_if(|(raw, _)| (*raw as usize) < k).is_some() {}
            // The children up to the next one the update did something to.
            let next = [
                replaced.peek().map(|r| r.at as usize),
                changed.peek().map(|raw| *raw as usize),
            ];
            let next = next.into_iter().flatten().min().unwrap_or(news.len());
            for (a, b) in olds[i..].iter().zip(&news[k..next.max(k)]) {
                let len = a.node_size();
                let new_len = if a.same_ref(b) { len } else { b.node_size() };
                if len == new_len {
                    self.notes.keep(at, len);
                }
                at = (at.0 + len, at.1 + new_len);
                (i, k) = (i + 1, k + 1);
            }
            if replaced.peek().is_some_and(|r| r.at as usize == k) {
                continue;
            }
            let (Some(a), Some(b)) = (olds.get(i), news.get(k)) else {
                return;
            };
            if changed.next_if(|raw| *raw as usize == k).is_some() {
                let edits = std::iter::from_fn(|| inside.next_if(|(raw, _)| *raw as usize == k));
                let edits = edits.map(|(_, edit)| edit).collect();
                let map = maps.next_if(|(raw, _)| *raw as usize == k);
                self.node(map.and_then(|(_, map)| map), (a, b), at, edits);
            } else if a.node_size() == b.node_size() {
                self.notes.keep(at, a.node_size());
            }
            at = (at.0 + a.node_size(), at.1 + b.node_size());
            (i, k) = (i + 1, k + 1);
        }
    }

    /// One node, at `at`, with `edits` in it. `map` is what it is stored as, unless it is a
    /// textblock.
    fn node(
        &mut self,
        map: Option<MapRef>,
        (old, new): (&Node, &Node),
        at: (usize, usize),
        edits: Vec<Edit>,
    ) {
        if old.is_leaf() || new.is_leaf() || old.is_textblock() != new.is_textblock() {
            return;
        }
        if map.is_none() && !new.is_textblock() {
            return;
        }
        let is_table = (map.as_ref()).is_some_and(|map| is_table_map(self.txn, map));
        let mut text = None;
        let mut content = Vec::new();
        for edit in edits {
            match (edit.path, &edit.edit.what) {
                // Its type and attributes move nothing, but it may hold another content now.
                ([], Edited::Keys(keys)) if !is_table => {
                    if keys.iter().any(|key| matches!(&**key, TEXT | CONTENT)) {
                        return;
                    }
                }
                ([PathSegment::Key(key), ..], _) if &**key == ATTRS => {}
                ([PathSegment::Key(_), ..], _) if is_table => content.push(edit),
                ([PathSegment::Key(key)], Edited::Text(_)) if &**key == TEXT => {
                    text = Some(edit.edit)
                }
                ([PathSegment::Key(key), rest @ ..], _) if &**key == CONTENT => {
                    content.push(edit.at(rest))
                }
                _ => return,
            }
        }
        let inside = (at.0 + 1, at.1 + 1);
        self.notes.keep(at, 1);
        match map {
            None => self.notes.text((old, new), inside, text),
            Some(map) if is_table => self.cells(&map, (old, new), inside, content),
            Some(map) => {
                if let Some(list) = node_content(self.txn, &map) {
                    self.children(&list, (old, new), inside, content);
                }
            }
        }
        self.notes
            .keep((at.0 + old.node_size() - 1, at.1 + new.node_size() - 1), 1);
    }

    /// The rows of a table, which start at `at`. Only of one with the cells it had.
    fn cells(
        &mut self,
        map: &MapRef,
        (old, new): (&Node, &Node),
        mut at: (usize, usize),
        edits: Vec<Edit>,
    ) {
        let mut changed: Vec<(MapRef, Vec<Edit>)> = Vec::new();
        for edit in edits {
            let Some((cell, rest)) = cell_on_path(self.txn, map, edit.path) else {
                return;
            };
            let edit = match (rest, &edit.edit.what) {
                ([], Edited::Keys(keys)) if keys.iter().all(|key| &**key != CONTENT) => continue,
                ([PathSegment::Key(key), ..], _) if &**key == ATTRS => continue,
                ([PathSegment::Key(key), rest @ ..], _) if &**key == CONTENT => edit.at(rest),
                _ => return,
            };
            match changed.iter_mut().find(|(known, _)| same_map(known, &cell)) {
                Some((_, edits)) => edits.push(edit),
                None => changed.push((cell, vec![edit])),
            }
        }
        // A row, or a cell, the update left alone is mostly the same node, and a table is
        // long: only the rows from the first to the last other one are looked into.
        let (olds, news) = (old.content().children(), new.content().children());
        if olds.len() != news.len() {
            return;
        }
        let same = |(a, b): &(&Node, &Node)| a.same_ref(b);
        let head = olds.iter().zip(news).take_while(same).count();
        let tail = (olds[head..].iter().rev())
            .zip(news[head..].iter().rev())
            .take_while(same)
            .count();
        let middle = head..olds.len() - tail;
        let rows = || olds[middle.clone()].iter().zip(&news[middle.clone()]);
        if rows().any(|(a, b)| a.child_count() != b.child_count()) {
            return;
        }
        let other_cells = rows().flat_map(|(a, b)| {
            (a.content().children().iter())
                .zip(b.content().children())
                .filter(|(a, b)| !a.same_ref(b))
        });
        // One cell edited and one that reads otherwise: the same. Else the grid tells.
        let one = changed.len() == 1 && other_cells.take(2).count() == 1;
        let grid = match one || changed.is_empty() {
            true => None,
            false => match self.cdoc.grid(self.txn, map) {
                Ok(grid) => Some(grid),
                Err(_) => return,
            },
        };
        let end = at.0 + old.content_size();
        let before: usize = olds[..head].iter().map(Node::node_size).sum();
        self.notes.keep(at, before);
        at = (at.0 + before, at.1 + before);
        for (i, (old_row, new_row)) in middle.clone().zip(rows()) {
            let sizes = (old_row.node_size(), new_row.node_size());
            if old_row.same_ref(new_row) {
                self.notes.keep(at, sizes.0);
                at = (at.0 + sizes.0, at.1 + sizes.1);
                continue;
            }
            self.notes.keep(at, 1);
            let mut cell_at = (at.0 + 1, at.1 + 1);
            let cells = (old_row.content().children().iter()).zip(new_row.content().children());
            for (k, (a, b)) in cells.enumerate() {
                let edited = match &grid {
                    _ if a.same_ref(b) => None,
                    None => (!changed.is_empty()).then_some(0),
                    Some(grid) => (grid.get(i).and_then(|row| row.get(k)?.as_ref()))
                        .and_then(|cell| changed.iter().position(|(c, _)| same_map(c, cell))),
                };
                if let Some(edited) = edited {
                    let (cell, edits) = changed.swap_remove(edited);
                    self.notes.keep(cell_at, 1);
                    if let Some(list) = node_content(self.txn, &cell) {
                        self.children(&list, (a, b), (cell_at.0 + 1, cell_at.1 + 1), edits);
                    }
                    let ends = (a.node_size() - 1, b.node_size() - 1);
                    self.notes.keep((cell_at.0 + ends.0, cell_at.1 + ends.1), 1);
                } else if a.node_size() == b.node_size() {
                    self.notes.keep(cell_at, a.node_size());
                }
                cell_at = (cell_at.0 + a.node_size(), cell_at.1 + b.node_size());
            }
            self.notes.keep(cell_at, 1);
            at = (at.0 + sizes.0, at.1 + sizes.1);
        }
        self.notes.keep(at, end - at.0);
    }
}

/// Whether something `old` long is `new` long with `replaced` done to it, each of which is
/// inside it and after the one before.
fn lengths_fit(old: usize, new: usize, replaced: &[Replaced]) -> bool {
    let mut end = 0;
    let mut was = new;
    for r in replaced {
        let (at, deleted, inserted) = (r.at as usize, r.deleted as usize, r.inserted as usize);
        if at < end || at + inserted > new {
            return false;
        }
        end = at + inserted;
        was = was + deleted - inserted;
    }
    was == old
}

fn utf16(units: &[char]) -> usize {
    units.iter().map(|c| c.len_utf16()).sum()
}

/// A place in a text, in characters and in UTF-16 units.
struct Units<'a> {
    /// `None` when every character is one unit.
    text: Option<&'a [char]>,
    chars: usize,
    units: usize,
}

impl<'a> Units<'a> {
    fn of(text: Option<&'a [char]>) -> Self {
        Self {
            text,
            chars: 0,
            units: 0,
        }
    }

    fn skip(&mut self, units: usize) {
        let to = self.units + units;
        let Some(text) = self.text else {
            (self.chars, self.units) = (to, to);
            return;
        };
        while self.units < to && self.chars < text.len() {
            self.units += text[self.chars].len_utf16();
            self.chars += 1;
        }
    }
}

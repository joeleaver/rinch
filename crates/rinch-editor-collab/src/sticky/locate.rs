//! Locating indexes against the live CRDT: [`LiveIndex`], the CRDT's textblock texts
//! and content arrays read once for a batch, and the walk from an index to its
//! [`StickyLocation`].

use crate::table::{all_cell_maps, cell_maps, is_table_map};
use std::collections::{HashMap, HashSet};

use yrs::branch::{Branch, BranchID, BranchPtr};
use yrs::{Array, ArrayRef, ID, MapRef, Out, ReadTxn, StickyIndex, TextRef};

use rinch_editor_core::{Node, Pos};

use crate::projection::{block_text, map_is_void, model_view, node_content, node_type};

use super::StickyLocation;
use super::format::parse_anchor;
use super::walk::{char_offset, model_node_at, snap_to_textblock, textblock_ranges};

/// The location of `pos`, a position inside a textblock of `doc`.
pub(super) fn location(doc: &Node, pos: Pos, displaced: bool) -> StickyLocation {
    let path = doc
        .resolve(pos)
        .map(|rp| (0..rp.depth()).map(|d| rp.index(d)).collect())
        .unwrap_or_default();
    StickyLocation {
        pos,
        path,
        displaced,
    }
}

/// Locate one index against the live index of the CRDT. `textblocks` is the model's
/// textblock ranges, built on first need and shared by a batch. With a displaced location
/// comes the position between nodes where the index's block stood.
pub(super) fn locate_one<T: ReadTxn>(
    txn: &T,
    index: &LiveIndex,
    doc: &Node,
    textblocks: &mut Option<Vec<(usize, usize)>>,
    bytes: &[u8],
) -> Option<(StickyLocation, Option<usize>)> {
    let (primary, entries) = parse_anchor(bytes)?;
    let state = txn.state_vector();
    // An item this replica has not merged yet is not a deleted one: wait for it.
    let known = |s: &StickyIndex| s.id().is_none_or(|id| state.get(&id.client) > id.clock);
    if !known(&primary) {
        return None;
    }
    let entry_id = |k: usize| entries.get(k).and_then(|e| e.id()).copied();

    if let Some(offset) = primary.get_offset(txn) {
        if index.gone_texts.contains(&offset.branch) {
            // In a table cell the read no longer shows (its row or column deleted):
            // gone from the model, so the trailer says where it stood.
            if entries.is_empty() {
                return None;
            }
        } else {
            // The character's text is in the CRDT: its live answer or nothing. A text
            // the walk cannot reach (inside a table too large to read) is not a
            // deleted one, so it is never reported displaced.
            let found = index.texts.get(&offset.branch)?;
            if !entries.is_empty() && entry_id(0) != Some(found.owner) {
                return None;
            }
            let Some(ArrayInfo::Live { path, .. }) = index.arrays.get(&found.parent) else {
                return None;
            };
            let (parent, start) = model_node_at(doc, path)?;
            let (node, start) = model_node_at(parent, std::slice::from_ref(&found.step))
                .map(|(n, s)| (n, start + s))?;
            let (crdt_text, view) = model_view(txn, &found.text, node)?;
            let pos = Pos(start + view.before[char_offset(&crdt_text, offset.index)]);
            return Some((location(doc, pos, false), None));
        }
    }

    // The character's block is gone from the model: yrs garbage-collected both, or it
    // is in a hidden table cell. The trailer's entries say where the block stood.
    //
    // A level whose entry is still *alive* is only possible above a level whose array
    // the model does not show (a hidden cell inside a live table): a live container
    // holds its children's entries until they are deleted, and a deleted entry is a
    // tombstone in it, not collected. So an alive entry right above a collected one
    // (or as the first level, under a collected text) is a chain that does not hold.
    let mut below_gone = false;
    for (k, entry) in entries.iter().enumerate() {
        if !known(entry) {
            return None;
        }
        let Some(offset) = entry.get_offset(txn) else {
            // Collected with a deleted container: the next level out.
            below_gone = false;
            continue;
        };
        // The array this entry is in must belong to the next entry's node (the root
        // `content` for the outermost one): a chain from the block up to the root.
        match index.arrays.get(&offset.branch)? {
            ArrayInfo::Gone { owner } => {
                // A container emptied by concurrent deletions, or a hidden table cell:
                // absent from the model, so the place is a level further out.
                if Some(*owner) != entry_id(k + 1) {
                    return None;
                }
                below_gone = true;
            }
            ArrayInfo::Live { path, owner, items } => {
                if *owner != entry_id(k + 1) {
                    return None;
                }
                let at = (offset.index as usize).min(items.len());
                let alive = items
                    .get(at)
                    .is_some_and(|(id, _)| id.is_some() && id.as_ref() == entry.id());
                if alive && !below_gone {
                    return None;
                }
                // The raw index counts void containers too, which the model does not.
                let visible = items[..at].iter().filter(|(_, void)| !void).count();
                let (owner_node, start) = model_node_at(doc, path)?;
                let boundary = start
                    + (0..visible.min(owner_node.child_count()))
                        .map(|i| owner_node.child(i).node_size())
                        .sum::<usize>();
                let blocks = textblocks.get_or_insert_with(|| textblock_ranges(doc));
                let pos = snap_to_textblock(blocks, boundary, alive)?;
                return Some((location(doc, pos, true), Some(boundary)));
            }
        }
    }
    None
}

/// The live part of the CRDT, read once for a batch of indexes: every textblock text
/// and every content array the model shows, by branch, with their model paths.
pub(super) struct LiveIndex {
    texts: HashMap<BranchPtr, TextInfo>,
    /// The texts of blocks in [`ArrayInfo::Gone`] arrays (a hidden table cell's): in the
    /// CRDT, not in the model, so gone as far as the model can tell.
    gone_texts: HashSet<BranchPtr>,
    arrays: HashMap<BranchPtr, ArrayInfo>,
}

struct TextInfo {
    text: TextRef,
    /// The content array the textblock is in, and its `(child index, node type)` there:
    /// its path is that array's path and this step.
    parent: BranchPtr,
    step: (usize, String),
    /// The textblock's map.
    owner: ID,
}

enum ArrayInfo {
    /// An array the model shows: `path` leads to the node owning it, `owner` is that
    /// node's map (`None` for the root `content`; the table's map for a cell's
    /// content), and `items` its entries in order, with whether each is void.
    Live {
        path: Vec<(usize, String)>,
        owner: Option<ID>,
        items: Vec<(Option<ID>, bool)>,
    },
    /// A content array the model does not show and that holds no block it could:
    /// a void container's (or one inside it), a hidden table cell's. `owner` is the
    /// container's map, or the table's for a cell.
    Gone { owner: ID },
}

fn branch_of(r: &impl AsRef<Branch>) -> BranchPtr {
    BranchPtr::from(r.as_ref())
}

pub(super) fn map_id(map: &MapRef) -> Option<ID> {
    match AsRef::<Branch>::as_ref(map).id() {
        BranchID::Nested(id) => Some(id),
        BranchID::Root(_) => None,
    }
}

impl LiveIndex {
    pub(super) fn build<T: ReadTxn>(txn: &T, content: &ArrayRef) -> LiveIndex {
        let mut index = LiveIndex {
            texts: HashMap::new(),
            gone_texts: HashSet::new(),
            arrays: HashMap::new(),
        };
        index.walk(txn, content, None, &mut Vec::new());
        index
    }

    /// Index `list` (owned by the node at `path`, whose map is `owner`) and everything
    /// under it. Child indices are *visible* indices, the model's.
    fn walk<T: ReadTxn>(
        &mut self,
        txn: &T,
        list: &ArrayRef,
        owner: Option<ID>,
        path: &mut Vec<(usize, String)>,
    ) {
        let mut items = Vec::new();
        let mut visible = 0usize;
        for child in list.iter(txn) {
            let Out::YMap(map) = child else {
                items.push((None, false));
                continue;
            };
            let id = map_id(&map);
            if map_is_void(txn, &map) {
                items.push((id, true));
                if let (Some(id), Some(children)) = (id, node_content(txn, &map)) {
                    self.mark_gone(txn, &children, id);
                }
                continue;
            }
            items.push((id, false));
            let index = visible;
            visible += 1;
            let (Some(id), Some(type_name)) = (id, node_type(txn, &map)) else {
                continue;
            };
            path.push((index, type_name));
            if let Some(text) = block_text(txn, &map) {
                self.texts.insert(
                    branch_of(&text),
                    TextInfo {
                        text,
                        parent: branch_of(list),
                        step: path.last().cloned().unwrap_or_default(),
                        owner: id,
                    },
                );
            } else if is_table_map(txn, &map) {
                // A table's rows and cells are its grid's, in model order; a filler has
                // no text and is skipped. A table too large to read is not indexed at
                // all: the model shows its placeholder, so nothing in it can be shown,
                // and nothing in it is gone either.
                let Ok(rows) = cell_maps(txn, &map) else {
                    path.pop();
                    continue;
                };
                for (i, row) in rows.into_iter().enumerate() {
                    path.push((i, "table_row".to_string()));
                    for (k, cell) in row.into_iter().enumerate() {
                        let Some(cell) = cell else { continue };
                        let (Some(cell_type), Some(children)) =
                            (node_type(txn, &cell), node_content(txn, &cell))
                        else {
                            continue;
                        };
                        path.push((k, cell_type));
                        self.walk(txn, &children, Some(id), path);
                        path.pop();
                    }
                    path.pop();
                }
                // The cells the read does not show (a deleted row or column, a cell a span
                // covers) hold no block the model has: like a void container's.
                for cell in all_cell_maps(txn, &map) {
                    if let Some(children) = node_content(txn, &cell)
                        && !self.arrays.contains_key(&branch_of(&children))
                    {
                        self.mark_gone(txn, &children, id);
                    }
                }
            } else if let Some(children) = node_content(txn, &map) {
                self.walk(txn, &children, Some(id), path);
            }
            path.pop();
        }
        self.arrays.insert(
            branch_of(list),
            ArrayInfo::Live {
                path: path.clone(),
                owner,
                items,
            },
        );
    }

    /// Record the content array of a void container (`owner`), or of a table cell the
    /// read does not show (`owner` the table), and every container's under it: the
    /// model shows none of them, and none holds a block it could show.
    fn mark_gone<T: ReadTxn>(&mut self, txn: &T, list: &ArrayRef, owner: ID) {
        self.arrays
            .insert(branch_of(list), ArrayInfo::Gone { owner });
        for child in list.iter(txn) {
            let Out::YMap(child) = child else { continue };
            if let Some(text) = block_text(txn, &child) {
                self.gone_texts.insert(branch_of(&text));
            } else if is_table_map(txn, &child) {
                // A table in a gone place: every cell it stores is gone too.
                if let Some(id) = map_id(&child) {
                    for cell in all_cell_maps(txn, &child) {
                        if let Some(children) = node_content(txn, &cell) {
                            self.mark_gone(txn, &children, id);
                        }
                    }
                }
            } else if let (Some(id), Some(children)) = (map_id(&child), node_content(txn, &child)) {
                self.mark_gone(txn, &children, id);
            }
        }
    }
}

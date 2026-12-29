//! The model side of the mapping: from a CRDT text to the model textblock it mirrors,
//! and the textblock ranges a displaced index snaps to.

use crate::table::is_table_map;

use yrs::branch::{Branch, BranchPtr};
use yrs::{Array, ArrayRef, ID, MapRef, Out, ReadTxn, StickyIndex, TextRef};

use rinch_editor_core::{Node, Pos};

use crate::projection::{CollabDoc, block_text, map_is_void, model_view, node_content, node_type};

use super::locate::map_id;

/// The model position the text index `sticky` names, if it is in the text of a live
/// textblock that `doc` mirrors.
pub(super) fn resolve_text_index<T: ReadTxn>(
    txn: &T,
    cdoc: &CollabDoc,
    doc: &Node,
    sticky: &StickyIndex,
) -> Option<(Pos, Option<ID>)> {
    let offset = sticky.get_offset(txn)?;
    let mut path: Vec<(usize, String)> = Vec::new();
    let (text, owner) = find_text(txn, cdoc, &cdoc.content, offset.branch, &mut path)?;
    let (node, start) = model_node_at(doc, &path)?;
    let (crdt_text, view) = model_view(txn, &text, node)?;
    let chars = view.before[char_offset(&crdt_text, offset.index)];
    Some((Pos(start + chars), owner))
}

/// The node of `doc` at `path` (child index and node type at each step) and the
/// position its content starts at: `None` when `doc` does not have that path.
pub(super) fn model_node_at<'a>(
    doc: &'a Node,
    path: &[(usize, String)],
) -> Option<(&'a Node, usize)> {
    let mut node = doc;
    let mut start = 0usize;
    for (index, type_name) in path {
        if *index >= node.child_count() {
            return None;
        }
        start += (0..*index)
            .map(|i| node.child(i).node_size())
            .sum::<usize>();
        node = node.child(*index);
        if node.type_name() != type_name {
            return None;
        }
        // A node's content starts one past its open token.
        start += 1;
    }
    Some((node, start))
}

/// The content ranges of every textblock of `doc`, in document order.
pub(crate) fn textblock_ranges(doc: &Node) -> Vec<(usize, usize)> {
    fn collect(node: &Node, start: usize, out: &mut Vec<(usize, usize)>) {
        let mut pos = start;
        for i in 0..node.child_count() {
            let child = node.child(i);
            if child.is_textblock() {
                out.push((pos + 1, pos + 1 + child.content_size()));
            } else if !child.is_leaf() {
                collect(child, pos + 1, out);
            }
            pos += child.node_size();
        }
    }
    let mut blocks = Vec::new();
    collect(doc, 0, &mut blocks);
    blocks
}

/// The textblock position nearest `boundary`, a position between nodes, among
/// `blocks` ([`textblock_ranges`]): the start of the first textblock at or after it
/// when `forward`, otherwise the end of the last one before it; the other side when
/// there is none on the side asked for.
pub(super) fn snap_to_textblock(
    blocks: &[(usize, usize)],
    boundary: usize,
    forward: bool,
) -> Option<Pos> {
    // Textblocks do not overlap, so both their starts and their ends ascend.
    let first_after = blocks.partition_point(|(start, _)| *start < boundary);
    let after = blocks.get(first_after).map(|(start, _)| *start);
    let ends_before = blocks.partition_point(|(_, end)| *end <= boundary);
    let before = ends_before
        .checked_sub(1)
        .and_then(|i| blocks.get(i))
        .map(|(_, end)| *end);
    let pos = if forward {
        after.or(before)
    } else {
        before.or(after)
    };
    pos.map(Pos)
}

/// The map of **visible** child `index` of `list` and its raw index in the yrs array
/// (which counts void containers).
pub(super) fn visible_child_at<T: ReadTxn>(
    txn: &T,
    list: &ArrayRef,
    index: usize,
) -> Option<(MapRef, u32)> {
    // One sequential pass: `ArrayRef::get` walks the array from its start, so asking it
    // for each child in turn would cost O(index²). Void containers are skipped, as
    // `projection::read_children` skips them.
    list.iter(txn)
        .enumerate()
        .filter_map(|(raw, child)| match child {
            Out::YMap(m) => Some((m, raw as u32)),
            _ => None,
        })
        .filter(|(m, _)| !map_is_void(txn, m))
        .nth(index)
}

/// The live textblock `text` whose branch is `target`, searched depth-first under
/// `list`, recording the `(child index, node
/// type)` of every node on the way to it.
fn find_text<T: ReadTxn>(
    txn: &T,
    cdoc: &CollabDoc,
    list: &ArrayRef,
    target: BranchPtr,
    path: &mut Vec<(usize, String)>,
) -> Option<(TextRef, Option<ID>)> {
    // The index recorded is the child's *visible* index, the one the model uses: a
    // void container is not in the model (see `projection::is_void`), and holds no
    // text to find.
    // One sequential pass: `ArrayRef::get` walks the array from its start, so reading
    // each child by index would cost O(len²) per level.
    let mut visible = 0usize;
    for child in list.iter(txn) {
        let Out::YMap(map) = child else {
            continue;
        };
        if map_is_void(txn, &map) {
            continue;
        }
        let index = visible;
        visible += 1;
        let Some(type_name) = node_type(txn, &map) else {
            continue;
        };
        path.push((index, type_name));
        if let Some(text) = block_text(txn, &map) {
            if BranchPtr::from(AsRef::<Branch>::as_ref(&text)) == target {
                return Some((text, map_id(&map)));
            }
        } else if is_table_map(txn, &map) {
            // A table's rows and cells are its grid's, in model order; a filler has
            // no text and is skipped.
            // A table too large to read holds no text a model position can name (the
            // model sees its placeholder), so the walk steps over it.
            let rows = cdoc.grid(txn, &map).unwrap_or_default();
            for (i, row) in rows.iter().enumerate() {
                path.push((i, "table_row".to_string()));
                for (k, cell) in row.iter().enumerate() {
                    let Some(cell) = cell else { continue };
                    let (Some(cell_type), Some(children)) =
                        (node_type(txn, cell), node_content(txn, cell))
                    else {
                        continue;
                    };
                    path.push((k, cell_type));
                    if let Some(hit) = find_text(txn, cdoc, &children, target, path) {
                        return Some(hit);
                    }
                    path.pop();
                }
                path.pop();
            }
        } else if let Some(children) = node_content(txn, &map)
            && let Some(hit) = find_text(txn, cdoc, &children, target, path)
        {
            return Some(hit);
        }
        path.pop();
    }
    None
}

/// The char offset of UTF-16 offset `u16` inside `s`: the inverse of `u16_offset`.
/// An offset inside a surrogate pair (which yrs does not produce for an item boundary)
/// rounds up to the next char; one past the end clamps to the end.
pub(crate) fn char_offset(s: &str, u16: u32) -> usize {
    let mut units = 0u32;
    for (i, c) in s.chars().enumerate() {
        if units >= u16 {
            return i;
        }
        units += c.len_utf16() as u32;
    }
    s.chars().count()
}

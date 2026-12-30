//! Carrying a selection other than the live one across a remote change.

use rinch_editor_core::{EditorState, Node, Pos, Selection};

use super::block_diff::{BlockDiff, block_diff, replace_changed_blocks};
use super::middle::{AtomMatch, Edit, changed_middle};

/// Carries selections **other than the live one** across a remote change: a
/// selection captured for work that finishes later (an editor's
/// `SelectionAnchor`: an asynchronous paste, a picture being uploaded) must
/// still name the content it was taken at after a peer's edit arrives.
///
/// The live selection is carried by
/// [`build_remote_transaction`](super::build_remote_transaction) itself; this
/// is the same rule for any other selection of the same old document, with one
/// difference. The live selection must always land somewhere, so an end the
/// change cannot be followed through is re-anchored to the nearest valid
/// place. A captured selection is a promise about *content*, so there the
/// answer is `None`: the block it was in was deleted, split, joined or changed
/// kind by the peer, and inserting "nearby" would be a guess.
pub struct RemoteCarry {
    /// Only atoms' attributes changed ([`changed_middle`]): no position
    /// moved, and every selection stands as it is.
    attrs_only: bool,
    old: Node,
    new_doc: Node,
    diff: BlockDiff,
    mapping: rinch_editor_core::Mapping,
}

impl RemoteCarry {
    /// Prepare to carry selections of `state`'s document over to `target`, the
    /// converged document. `None` when the two are the same document (every
    /// selection stands as it is) or the replace cannot be built.
    pub fn new(state: &EditorState, target: &Node) -> Option<RemoteCarry> {
        let diff = block_diff(&state.doc, target)?;
        // Positional is enough here: whichever atom stands where, no position
        // moved.
        let attrs_only = changed_middle(&state.doc, target, &diff, AtomMatch::Positional)
            .is_some_and(|edits| edits.iter().all(|e| matches!(e, Edit::Attrs(_))));
        let tr = replace_changed_blocks(state, target, &diff).ok()?;
        Some(RemoteCarry {
            attrs_only,
            old: state.doc.clone(),
            new_doc: tr.doc().clone(),
            mapping: tr.mapping().clone(),
            diff,
        })
    }

    /// Where `pos` of the old document is now: unmoved or shifted when it lies
    /// outside the changed blocks, followed through the text when it lies in
    /// one that is still there, `None` when it lay in one that is not.
    fn position(&self, pos: usize) -> Option<usize> {
        let d = &self.diff;
        if pos > d.start && pos < d.end {
            return carried_position(&self.old, &self.new_doc, d.prefix, d.suffix, d.start, pos);
        }
        Some(self.mapping.map(pos, 1))
    }

    /// `selection`, taken in the old document, in the converged one; `None`
    /// when the content it named is gone.
    pub fn selection(&self, selection: &Selection) -> Option<Selection> {
        if self.attrs_only {
            return Some(selection.clone());
        }
        let d = &self.diff;
        let inside = |pos: usize| pos > d.start && pos < d.end;
        let (anchor, head) = (selection.anchor().0, selection.head().0);
        if !inside(anchor) && !inside(head) {
            // Wholly outside the change: the block-level step map is exact.
            return Some(selection.map(&self.new_doc, &self.mapping));
        }
        let (anchor, head) = (self.position(anchor)?, self.position(head)?);
        let in_text = |pos: usize| {
            self.new_doc
                .resolve(Pos(pos))
                .is_ok_and(|r| r.parent().is_textblock())
        };
        match selection {
            Selection::Text(_) if in_text(anchor) && in_text(head) => {
                Some(Selection::text(Pos(anchor), Pos(head)))
            }
            Selection::Text(_) => None,
            // A selected node (an image in a paragraph a peer typed in) is
            // still selected if a node is still there.
            Selection::Node(_) => Selection::node_at(&self.new_doc, Pos(anchor)),
            // A cell selection inside a table the peer changed: not followed.
            Selection::Cell(_) => None,
        }
    }
}

/// Where model position `pos` of the old document belongs in the new one, when
/// it sits inside one of the changed blocks; `None` when it does not, or when
/// the change is not one this can follow, and the step mapping decides.
///
/// A remote change arrives as a block-level replace, and a position inside a
/// replaced range maps to the *end* of the replacement. For a caret in the very
/// paragraph a peer is typing in, that is the start of the next paragraph: every
/// keystroke of theirs threw it out of the line it was on, so two people could
/// not write in one paragraph. The text says where the caret belongs. With the
/// same number of changed blocks before and after, each old block corresponds
/// to the new block at the same index; inside a textblock the caret keeps its
/// place relative to the text the two versions share (before the change:
/// unmoved; after it: shifted by the difference in length; inside it: just
/// after what replaced it).
pub(super) fn carried_position(
    old: &Node,
    target: &Node,
    prefix: usize,
    suffix: usize,
    start: usize,
    pos: usize,
) -> Option<usize> {
    let old_changed = old.child_count() - prefix - suffix;
    let new_changed = target.child_count() - prefix - suffix;
    if old_changed == 0 || old_changed != new_changed {
        return None; // blocks were added, removed, split or joined
    }
    // Both walks start at `start`: the blocks before it are identical.
    let (mut old_at, mut new_at) = (start, start);
    for index in prefix..prefix + old_changed {
        let (old_block, new_block) = (old.child(index), target.child(index));
        // Content positions of a block at `at`: `at + 1 ..= at + 1 + content_size`.
        let inside = pos > old_at && pos < old_at + old_block.node_size();
        if inside {
            return carried_into(old_block, new_block, old_at, new_at, pos);
        }
        old_at += old_block.node_size();
        new_at += new_block.node_size();
    }
    None
}

/// Where `pos`, inside `old_block` (which starts at `old_at`), belongs inside
/// `new_block` (which starts at `new_at`), the block that replaced it at the same
/// index.
///
/// Two textblocks: by the text they share ([`carried_offset`]). Two containers of the
/// same type (a quote, a list, a list item, a table, a row, a cell) whose content a
/// peer changed: recurse into
/// their children ([`carried_in_children`]), so a caret in a paragraph inside a quote
/// keeps its place when a peer types in that paragraph — the remote change replaces
/// the whole top-level quote, and the step mapping alone would carry the caret to its
/// end. Anything else (a block that changed kind) is `None`.
pub(super) fn carried_into(
    old_block: &Node,
    new_block: &Node,
    old_at: usize,
    new_at: usize,
    pos: usize,
) -> Option<usize> {
    if old_block.is_textblock() && new_block.is_textblock() {
        let (old_units, new_units) = (flat_units(old_block)?, flat_units(new_block)?);
        let offset = carried_offset(&old_units, &new_units, pos - old_at - 1);
        return Some(new_at + 1 + offset);
    }
    // A **block atom** (`horizontal_rule`) is where the two can differ in kind: a peer
    // replacing a paragraph with a scene break, or a scene break with a paragraph,
    // and there is no text offset to carry across. `None` hands the caret to the step
    // mapping, which re-anchors it from the block-level replace the caller already
    // emits — an atom is never spliced as text. (An atom on the *old* side cannot even
    // reach here: a leaf is one position wide, so nothing sits `inside` it.)
    if old_block.is_textblock()
        || new_block.is_textblock()
        || old_block.is_leaf()
        || new_block.is_leaf()
        || old_block.type_name() != new_block.type_name()
    {
        return None;
    }
    carried_in_children(old_block, new_block, old_at + 1, new_at + 1, pos)
}

/// `pos`, inside the content of `old` (which begins at `old_start`), carried into the
/// content of `new` (which begins at `new_start`). The children the two share at
/// their start and at their end are the same nodes, so a position in one of those
/// keeps its offset from that end; a position in a changed child is followed into the
/// child that replaced it when the changed runs have the same length, as at the top
/// level ([`carried_position`]). `None` when the position sits between children or the
/// change is not one this can follow.
fn carried_in_children(
    old: &Node,
    new: &Node,
    old_start: usize,
    new_start: usize,
    pos: usize,
) -> Option<usize> {
    let (on, nn) = (old.child_count(), new.child_count());
    let mut prefix = 0;
    while prefix < on && prefix < nn && old.child(prefix) == new.child(prefix) {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < on - prefix
        && suffix < nn - prefix
        && old.child(on - 1 - suffix) == new.child(nn - 1 - suffix)
    {
        suffix += 1;
    }
    let mut old_at = old_start;
    let mut new_at = new_start;
    // The children before the change are identical, so their positions are too.
    for index in 0..prefix {
        let size = old.child(index).node_size();
        if pos > old_at && pos < old_at + size {
            return Some(new_at + (pos - old_at));
        }
        old_at += size;
        new_at += size;
    }
    let old_end = old_start + old.content_size();
    let new_end = new_start + new.content_size();
    // The children after it are identical too, measured from the end.
    let suffix_start = old_end
        - (on - suffix..on)
            .map(|i| old.child(i).node_size())
            .sum::<usize>();
    if pos > suffix_start && pos < old_end {
        return Some(new_end - (old_end - pos));
    }
    let (old_changed, new_changed) = (on - prefix - suffix, nn - prefix - suffix);
    if old_changed == 0 || old_changed != new_changed {
        return None;
    }
    for index in prefix..prefix + old_changed {
        let (old_child, new_child) = (old.child(index), new.child(index));
        if pos > old_at && pos < old_at + old_child.node_size() {
            return carried_into(old_child, new_child, old_at, new_at, pos);
        }
        old_at += old_child.node_size();
        new_at += new_child.node_size();
    }
    None
}

/// A textblock's inline content, one entry per model position: a text node's
/// characters, and a placeholder for an inline leaf (which is one position
/// wide). `None` for inline content with positions inside it.
pub(super) fn flat_units(block: &Node) -> Option<Vec<char>> {
    let mut units = Vec::with_capacity(block.content_size());
    for i in 0..block.child_count() {
        let child = block.child(i);
        match child.text() {
            Some(text) => units.extend(text.chars()),
            None if child.node_size() == 1 => units.push('\u{FFFC}'),
            None => return None,
        }
    }
    Some(units)
}

/// How many units `old` and `new` share at their start, and at their end past those.
fn shared_ends(old: &[char], new: &[char]) -> (usize, usize) {
    let shortest = old.len().min(new.len());
    let mut shared_start = 0;
    while shared_start < shortest && old[shared_start] == new[shared_start] {
        shared_start += 1;
    }
    let mut shared_end = 0;
    while shared_end < shortest - shared_start
        && old[old.len() - 1 - shared_end] == new[new.len() - 1 - shared_end]
    {
        shared_end += 1;
    }
    (shared_start, shared_end)
}

/// `offset` into `old` carried over to `new`, by the text the two share at
/// their start and at their end.
fn carried_offset(old: &[char], new: &[char], offset: usize) -> usize {
    let (shared_start, shared_end) = shared_ends(old, new);
    if offset <= shared_start {
        offset
    } else if offset >= old.len() - shared_end {
        new.len() - (old.len() - offset)
    } else {
        new.len() - shared_end
    }
}

/// Whether [`carried_position`]'s answer for `at`, an offset into the content of `old`,
/// is where the text itself says it is in `new`: after a character the two share, in a block that
/// is the only one changed among its siblings, at every level. Otherwise it is a guess
/// (blocks paired by index, or the end of a changed stretch).
pub(super) fn text_tells(old: &Node, new: &Node, at: usize) -> bool {
    if old.is_textblock() && new.is_textblock() {
        let (Some(old), Some(new)) = (flat_units(old), flat_units(new)) else {
            return false;
        };
        let (shared_start, shared_end) = shared_ends(&old, &new);
        return at <= shared_start || at > old.len() - shared_end;
    }
    if old.is_textblock()
        || new.is_textblock()
        || old.is_leaf()
        || old.type_name() != new.type_name()
    {
        return false;
    }
    let (on, nn) = (old.child_count(), new.child_count());
    let shortest = on.min(nn);
    let prefix = (0..shortest)
        .take_while(|&i| old.child(i) == new.child(i))
        .count();
    let suffix = (0..shortest - prefix)
        .take_while(|&i| old.child(on - 1 - i) == new.child(nn - 1 - i))
        .count();
    let size = |children: std::ops::Range<usize>| -> usize {
        children.map(|i| old.child(i).node_size()).sum()
    };
    let start = size(0..prefix);
    if at <= start || at >= start + size(prefix..on - suffix) {
        return true;
    }
    (on - prefix - suffix, nn - prefix - suffix) == (1, 1)
        && text_tells(old.child(prefix), new.child(prefix), at - start - 1)
}

//! The hidden-and-bounds walk (design 3.2, step 2): which emitted nodes'
//! `hidden` or `bounds` no longer match what was sent, visiting only the
//! boxes that may have moved (#3672).
//!
//! An element's painted border box is read from its own layout and from what
//! each box-tree ancestor hands its children: an origin, a composed transform
//! and a scroll offset ([`Frame`]). Its `hidden` is read from its own style
//! and attributes. So an element's bounds or `hidden` can change only when
//!
//! - it was laid out, restyled, animated or had an attribute written, which
//!   pushes it onto the damage
//!   path's paint-dirty list for the paint (`NodeTree::take_a11y_moves`);
//! - an ancestor's [`Frame`] changed (a move, a scroll, a transform). That
//!   ancestor was pushed, or moved by one of its own, so the walk reaches it,
//!   finds its frame differs from the one it last recorded, and goes on into
//!   its children;
//! - it is inline content its inline formatting context places by its lines
//!   (an inline element's fragments, an inline-block's offset in its root's
//!   content box): a visited box's inline children are visited too, since
//!   the root that re-laid them out is what was pushed;
//! - or an ancestor showed again, after moves under it that no walk
//!   compared (a root under a hidden node is not walked), or its
//!   `visibility` flipped, which its descendants inherit: its whole subtree
//!   is.
//!
//! An attribute write pushes its node too (`set_attribute` and
//! `remove_attribute` mark it for style, layout and paint), so a subtree
//! shown or hidden by `hidden` or `aria-hidden` alone is reached as well.
//!
//! A whole-document restyle (a theme or stylesheet change) marks no node, and
//! walks the whole tree. A scroll visits the scroller's content, a hover's
//! restyle the hovered box, and a box that grows the boxes laid out again
//! below it, but not the content of the ancestors it made grow: a box's
//! children are placed from its origin, which growing does not move.

use rinch_dom::NodeTree;
use rinch_dom::node::RawNodeId;
use rinch_dom::perf::Counter;

use super::{A11yTree, Changes};
use crate::derive::{bounds, under_hidden};
use crate::text::{is_hidden, is_invisible};

/// What an element hands its children's painted boxes: its own painted
/// origin and composed transform, and its scroll offset. Equal frames mean
/// nothing above a child moved it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Frame {
    x: f64,
    y: f64,
    transform: [f64; 6],
    scroll: (f64, f64),
}

/// `raw`'s frame now; `None` for a node that is not a live element.
pub(super) fn frame_of(tree: &NodeTree, raw: RawNodeId) -> Option<Frame> {
    let node = tree.get(raw).filter(|n| n.is_element())?;
    let (x, y, t) = rinch_dom::paint::compute_absolute_position_and_transform(tree, raw, 1.0);
    Some(Frame {
        x,
        y,
        transform: t.as_coeffs(),
        scroll: node.scroll_offset,
    })
}

impl A11yTree {
    /// Add the nodes whose `hidden` or bounds no longer match what was sent
    /// to `changes`, walking from the roots in `moved` (emptied), or from the
    /// root when `everything`. A hidden node's subtree is not visited: it
    /// carries no bounds (`derive::under_hidden`), and when it shows again
    /// the walk goes on below it.
    pub(super) fn restyled(
        &mut self,
        tree: &NodeTree,
        moved: &mut Vec<RawNodeId>,
        everything: bool,
        changes: &mut Changes,
    ) {
        // Each entry: a node, and whether everything below it is walked (an
        // ancestor showed again, or the whole document restyled).
        let mut stack: Vec<(RawNodeId, bool)> = Vec::new();
        if everything {
            stack.push((self.root, true));
        } else {
            for raw in moved.drain(..) {
                self.push_root(tree, raw, &mut stack);
            }
        }
        moved.clear();
        if stack.is_empty() {
            return;
        }
        // A root under a hidden ancestor has nothing to compare, and nothing
        // below it either.
        stack.retain(|&(raw, _)| raw == self.root || !under_hidden(tree, raw));
        // Whether each node was visited with its whole subtree: a node first
        // reached without is reached again with.
        let mut visited = std::mem::take(&mut self.visited);
        visited.clear();
        let mut visits = 0u64;
        while let Some((raw, all)) = stack.pop() {
            match visited.get(&raw) {
                Some(&done) if done || !all => continue,
                _ => {
                    visited.insert(raw, all);
                }
            }
            let Some(node) = tree.get(raw) else { continue };
            let Some(sent) = self.nodes.get_mut(&raw) else {
                continue;
            };
            visits += 1;
            let (mut every_child, mut all_below) = (all, all);
            if raw != self.root && node.is_element() {
                let hidden = is_hidden(node);
                let was_hidden = sent.node.is_hidden();
                let flipped_visibility = is_invisible(node) != sent.invisible;
                if hidden != was_hidden {
                    changes.attrs.insert(raw);
                    changes.hidden_flips.insert(raw);
                } else if !flipped_visibility && bounds(tree, raw) != sent.node.bounds() {
                    // A hidden node keeps its own bounds; only its subtree
                    // has none.
                    changes.attrs.insert(raw);
                }
                if flipped_visibility {
                    // Its own text shows or hides with it (whether or not
                    // `hidden` flipped in the same turn), and so does every
                    // descendant that inherits it: walked whole.
                    changes.attrs.insert(raw);
                    changes.hidden_flips.insert(raw);
                    changes.attrs.extend(
                        sent.children
                            .iter()
                            .copied()
                            .filter(|&c| tree.get(c).is_some_and(|n| n.is_text())),
                    );
                }
                let frame = frame_of(tree, raw);
                let frame_moved = frame != sent.frame;
                sent.frame = frame;
                if hidden {
                    continue;
                }
                all_below |= was_hidden || flipped_visibility;
                every_child |= was_hidden || flipped_visibility || frame_moved;
            }
            for &c in &sent.children {
                // Text carries no bounds of its own.
                let Some(child) = tree.get(c).filter(|n| n.is_element()) else {
                    continue;
                };
                // A block child of a box that did not move keeps its box,
                // unless it was pushed itself; inline content may have been
                // placed anew.
                if every_child || child.ifc_root.is_some() {
                    stack.push((c, all_below));
                }
            }
        }
        visited.clear();
        self.visited = visited;
        tree.perf.add(Counter::A11yBoundsVisits, visits);
    }

    /// Push the emitted nodes a paint-dirty `raw` stands for: itself, or,
    /// for an anonymous block box (which is in no node's `children`, #566),
    /// the members of its run, which it positions. Anything else this tree
    /// does not emit (a node since removed, one under `<head>`, an editor's
    /// or a textarea's content, a list marker) moves no emitted node's box:
    /// a box that holds it and moved is pushed for itself.
    fn push_root(&self, tree: &NodeTree, raw: RawNodeId, stack: &mut Vec<(RawNodeId, bool)>) {
        if self.nodes.contains_key(&raw) {
            stack.push((raw, false));
        } else if let Some(n) = tree.get(raw)
            && n.is_anonymous_block_box
        {
            stack.extend(
                n.run_members
                    .iter()
                    .copied()
                    .filter(|m| self.nodes.contains_key(m))
                    .map(|m| (m, false)),
            );
        }
    }
}

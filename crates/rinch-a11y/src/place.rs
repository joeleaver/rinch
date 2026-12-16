//! Where emitted elements are, and whether they are under a hidden ancestor,
//! for one turn (#3693).
//!
//! Both answers come from the node's ancestors: its painted box from every
//! box-tree ancestor's origin, transform and scroll, and `hidden` from every
//! element ancestor's. Asked node by node, each walks to the root, so a turn
//! that derives or walks N nodes of a tree D deep took N·D ancestor steps.
//! [`Placement`] keeps each ancestor's answer for the turn instead (boxes in
//! `rinch_dom::paint::PositionCache`), so each node costs one step from its
//! parent's: a turn costs a step per distinct node it reaches, counted by
//! `a11y_ancestor_steps`.
//!
//! Every box the tree sends or compares comes from here, the full build's
//! too: the cache sums a box's chain top-down, and only boxes summed the
//! same way compare equal to the last bit (`PositionCache`'s docs).

use std::collections::HashMap;

use accesskit::Rect;
use rinch_dom::NodeTree;
use rinch_dom::node::RawNodeId;
use rinch_dom::paint::PositionCache;
use rinch_dom::perf::Counter;

use crate::text::is_hidden;

/// What an element hands its children's painted boxes: its own painted
/// origin and composed transform, and its scroll offset. Equal frames mean
/// nothing above a child moved it (`tree/moved.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    x: f64,
    y: f64,
    transform: [f64; 6],
    scroll: (f64, f64),
}

/// One turn's places and hidden ancestors. The tree must not change while
/// it is used: [`Self::finish`] it at the end of the turn.
#[derive(Debug)]
pub(crate) struct Placement {
    positions: PositionCache,
    /// Whether each node, or an element ancestor of it, is hidden.
    hidden: HashMap<RawNodeId, bool>,
    /// Hidden answers computed this turn, one per node.
    hidden_steps: u64,
    /// The ancestors being answered, kept for its room.
    chain: Vec<RawNodeId>,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            positions: PositionCache::new(1.0),
            hidden: HashMap::new(),
            hidden_steps: 0,
            chain: Vec::new(),
        }
    }
}

impl Placement {
    /// Count the turn's steps on `tree` and forget its answers.
    pub(crate) fn finish(&mut self, tree: &NodeTree) {
        let steps = self.positions.take_steps() + std::mem::take(&mut self.hidden_steps);
        tree.perf.add(Counter::A11yAncestorSteps, steps);
        self.positions.clear();
        self.hidden.clear();
    }

    /// Whether nothing is kept: true between turns, which every update path
    /// ends with [`Self::finish`].
    pub(crate) fn is_empty(&self) -> bool {
        self.hidden.is_empty() && self.positions.is_empty()
    }

    /// `raw`'s frame; `None` for a node that is not a live element.
    pub(crate) fn frame(&mut self, tree: &NodeTree, raw: RawNodeId) -> Option<Frame> {
        let node = tree.get(raw).filter(|n| n.is_element())?;
        let (x, y, t) = self.positions.position_and_transform(tree, raw);
        Some(Frame {
            x,
            y,
            transform: t.as_coeffs(),
            scroll: node.scroll_offset,
        })
    }

    /// An element's painted border box, in logical pixels in window space;
    /// `None` for an empty one.
    pub(crate) fn bounds(&mut self, tree: &NodeTree, raw: RawNodeId) -> Option<Rect> {
        let r = self.positions.painted_border_box(tree, raw);
        (r.width() > 0.0 || r.height() > 0.0).then(|| Rect::new(r.x0, r.y0, r.x1, r.y1))
    }

    /// Whether an ancestor of `raw` is hidden. A hidden subtree is out of the
    /// tree a screen reader sees, so its nodes carry no bounds, and hiding or
    /// moving it re-sends nothing inside it (design 3.2).
    pub(crate) fn under_hidden(&mut self, tree: &NodeTree, raw: RawNodeId) -> bool {
        tree.get(raw)
            .and_then(|n| n.parent)
            .is_some_and(|p| self.hidden_within(tree, p))
    }

    /// Whether `raw` or an element ancestor of it is hidden: from the nearest
    /// ancestor answered this turn, or from the root.
    fn hidden_within(&mut self, tree: &NodeTree, raw: RawNodeId) -> bool {
        let mut chain = std::mem::take(&mut self.chain);
        chain.clear();
        let mut above = false;
        let mut cur = Some(raw);
        while let Some(id) = cur {
            if let Some(&h) = self.hidden.get(&id) {
                above = h;
                break;
            }
            let Some(n) = tree.get(id) else { break };
            chain.push(id);
            cur = n.parent;
        }
        for &id in chain.iter().rev() {
            let n = tree.get(id).expect("pushed live");
            above |= n.is_element() && is_hidden(n);
            self.hidden.insert(id, above);
            self.hidden_steps += 1;
        }
        self.chain = chain;
        above
    }
}

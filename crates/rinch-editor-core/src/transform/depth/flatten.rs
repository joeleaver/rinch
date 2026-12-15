//! Fitting a slice into the levels left where it lands (#3484), the way the
//! HTML and Markdown readers flatten what is nested past
//! [`MAX_DEPTH`] (#3435, #3476).
//!
//! A container that has no level left is not kept: its children take its
//! place. So no text is lost, and every block is still its own block. A
//! container whose children changed is kept only if they are still valid
//! content for it; otherwise it goes too, and its children take its place in
//! its parent. A list with no level left for its items therefore goes with
//! them, and its paragraphs land in the innermost container kept, as the
//! Markdown reader's reserved levels place them. A container's own marks go
//! with it.
//!
//! The slice's open sides are kept: an open textblock at either end is still
//! open, so it still joins the textblock around the insertion point; an open
//! container that is not kept is no longer counted.
//!
//! [`fit_paste`] decides how far to flatten. The levels the slice's own
//! containers count are an upper bound on what it adds where it lands, not
//! the exact figure: its open containers merge into the ones around the
//! insertion point when their types agree, and the fit may place it higher up
//! than the insertion point. So a slice that fits by that bound is pasted as
//! it is, one that does not is first tried as it is, and only if that fails
//! is it flattened, as little as still fits.

use super::{depth_at, is_container, subtree_depth};
use crate::Slice;
use crate::model::{Fragment, Node};
use crate::schema::Schema;
use crate::serialize::MAX_DEPTH;
use crate::transform::Transform;

/// `slice` to paste over `from..to` in `doc`: itself if it fits within
/// [`MAX_DEPTH`] there, else flattened as little as needed to fit. Fitting is
/// tried on a scratch [`Transform`] (the paste's own fit, with the depth
/// check every step has), so only a paste near the limit pays for it.
pub(crate) fn fit_paste(
    schema: &Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: Slice,
) -> Slice {
    let (Some(at_from), Some(at_to)) = (depth_at(doc, from), depth_at(doc, to)) else {
        return slice;
    };
    let deepest = slice.content.iter().map(subtree_depth).max().unwrap_or(0);
    // Content never lands deeper than the selection's ends: the fit only
    // places it in the nodes around them (the end of an open slice joins the
    // nodes around `to`), and never wraps it (`fit`).
    let used = at_from.max(at_to);
    let room = MAX_DEPTH.saturating_sub(used);
    if deepest <= room {
        return slice;
    }
    let fits = |candidate: &Slice| {
        Transform::new(schema, doc.clone())
            .replace_range(from, to, candidate.clone())
            .is_ok()
    };
    if fits(&slice) {
        return slice;
    }
    // Flattened to `room` it lands within the limit; find the most levels
    // that still fit (fewer containers never fit worse).
    let (mut lo, mut hi) = (room, deepest - 1);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if fits(&flatten_slice(&slice, mid)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    flatten_slice(&slice, lo)
}

/// How many open levels are left at the start and end of a run of nodes.
#[derive(Clone, Copy, Default)]
struct Open {
    start: usize,
    end: usize,
}

/// `slice` with no container nested more than `room` levels deep (its
/// top-level containers count 1), or `slice` itself if it already fits.
pub(crate) fn flatten_slice(slice: &Slice, room: usize) -> Slice {
    if slice.content.iter().map(subtree_depth).max().unwrap_or(0) <= room {
        return slice.clone();
    }
    let mut stack = vec![Frame::new(
        None,
        &slice.content,
        room,
        Open {
            start: slice.open_start,
            end: slice.open_end,
        },
    )];
    // A loop over an explicit stack, not a recursion: an app's slice may be
    // nested any depth, and this runs before anything else walks it.
    loop {
        let top = stack.last_mut().expect("the root frame is popped last");
        if let Some(child) = top.frag.maybe_child(top.next) {
            let at = top.child_open(top.next);
            top.next += 1;
            if is_container(child) {
                let room = top.room.saturating_sub(1);
                stack.push(Frame::new(Some(child), child.content(), room, at));
            } else {
                top.add(vec![child.clone()], at);
            }
            continue;
        }
        let done = stack.pop().expect("checked above");
        let (nodes, open) = done.finish();
        match stack.last_mut() {
            Some(parent) => parent.add(nodes, open),
            None => return Slice::new(Fragment::from_children(nodes), open.start, open.end),
        }
    }
}

/// A container being flattened, or the slice itself (`node` is `None`).
struct Frame<'a> {
    node: Option<&'a Node>,
    frag: &'a Fragment,
    /// The levels left for the node itself; its children have one fewer.
    room: usize,
    /// The node's own open levels (the slice's open levels for the root).
    open: Open,
    /// Its children flattened so far.
    kids: Vec<Node>,
    /// The open levels at the two ends of `kids`.
    kids_open: Open,
    /// The next child to flatten.
    next: usize,
}

impl<'a> Frame<'a> {
    fn new(node: Option<&'a Node>, frag: &'a Fragment, room: usize, open: Open) -> Frame<'a> {
        // The root costs no level: its children have the slice's room.
        let room = match node {
            Some(_) => room,
            None => room.saturating_add(1),
        };
        Frame {
            node,
            frag,
            room,
            open,
            kids: Vec::with_capacity(frag.child_count()),
            kids_open: Open::default(),
            next: 0,
        }
    }

    /// The open levels of child `i` (open only at the two ends).
    fn child_open(&self, i: usize) -> Open {
        let last = i + 1 == self.frag.child_count();
        let below = |levels: usize| match self.node {
            Some(_) => levels.saturating_sub(1),
            None => levels,
        };
        Open {
            start: if i == 0 { below(self.open.start) } else { 0 },
            end: if last { below(self.open.end) } else { 0 },
        }
    }

    /// Record the flattened form of the child just taken.
    fn add(&mut self, nodes: Vec<Node>, open: Open) {
        let i = self.next - 1;
        if i == 0 {
            self.kids_open.start = open.start;
        }
        if i + 1 == self.frag.child_count() {
            self.kids_open.end = open.end;
        }
        self.kids.extend(nodes);
    }

    /// What the node becomes: itself (rebuilt if its children changed), or its
    /// children if it is not kept; and the open levels at the two ends.
    fn finish(self) -> (Vec<Node>, Open) {
        let Some(node) = self.node else {
            return (self.kids, self.kids_open);
        };
        let kids = self.kids;
        let unchanged = kids.len() == node.child_count()
            && kids
                .iter()
                .zip(node.content().iter())
                .all(|(a, b)| a.same_ref(b));
        let valid = || {
            let names: Vec<&str> = kids.iter().map(Node::type_name).collect();
            node.node_type().content_match().matches(&names)
        };
        let carry = |own: usize, inner: usize, kept: bool| match (own, kept) {
            (0, _) => 0,
            (_, true) => 1 + inner,
            (_, false) => inner,
        };
        let kept = self.room > 0 && (unchanged || valid());
        let open = Open {
            start: carry(self.open.start, self.kids_open.start, kept),
            end: carry(self.open.end, self.kids_open.end, kept),
        };
        if !kept {
            return (kids, open);
        }
        let node = if unchanged {
            node.clone()
        } else {
            node.copy_with_content(Fragment::from_children(kids))
        };
        (vec![node], open)
    }
}

//! Lifting the textblocks at a paste's edges out of the wrappers around them
//! that line up with no node around the paste (#3639, #3650).
//!
//! The fitter lines a slice up with the document by its open depths: a slice
//! open three deep at a caret two deep has its top level one level above the
//! document's, which has no node there. ProseMirror then pours the pasted
//! quotes' content into whatever takes it, so a nested quote pasted in a quote
//! closed the user's quote (`<blockquote><h2>ab|cd</h2></blockquote>` +
//! `<blockquote><blockquote><p>1</p><p>2</p></blockquote><p>3</p></blockquote>`
//! left `3` and `cd` outside it) and one pasted in a top-level heading lost
//! every quote. Chrome's `insertHTML` keeps the pasted structure and takes
//! only the first paragraph out of it, to continue the text before the caret,
//! and the last, to join the text after it. So here the wrappers that line up
//! with nothing give up their first textblock (at the start) and their last
//! (at the end), and stay around the rest.

use super::*;

/// One edge of a slice.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

impl Edge {
    fn other(self) -> Edge {
        match self {
            Edge::Start => Edge::End,
            Edge::End => Edge::Start,
        }
    }

    /// The index of the child at this edge of `fragment` (not empty).
    fn index(self, fragment: &Fragment) -> usize {
        match self {
            Edge::Start => 0,
            Edge::End => fragment.child_count() - 1,
        }
    }

    fn child(self, fragment: &Fragment) -> Option<&Node> {
        (fragment.child_count() > 0).then(|| fragment.child(self.index(fragment)))
    }

    fn open(self, slice: &Slice) -> usize {
        match self {
            Edge::Start => slice.open_start,
            Edge::End => slice.open_end,
        }
    }

    /// `fragment` with `node` added at this edge.
    fn attach(self, fragment: &Fragment, node: &Node) -> Fragment {
        let node = Fragment::from_node(node.clone());
        match self {
            Edge::Start => node.append(fragment),
            Edge::End => fragment.append(&node),
        }
    }
}

/// `slice` with the textblock open at its start taken out of the wrappers
/// around it that line up with no node around `from`, when text of the
/// textblock `from` is in comes before `from` (which that textblock
/// continues). `None` when nothing is lifted.
///
/// The slice's top level goes into the node `open_start` levels above
/// `from`; past the innermost isolating node (a table cell), or past the
/// document, there is none, and the wrappers that many levels deep keep
/// their place around what follows the textblock. `<p>ab|cd</p>` +
/// `<blockquote><p>1</p><p>2</p><p>3</p></blockquote>` is `<p>ab1</p>`, a
/// quote of `2`, `<p>3cd</p>` (with [`lift_end_textblock`]), as in Chrome,
/// where the quote was lost.
pub(crate) fn lift_start_textblock(doc: &Node, from: usize, slice: &Slice) -> Option<Slice> {
    let r_from = doc.resolve(Pos(from)).ok()?;
    let depth = r_from.depth();
    if depth == 0 || !r_from.parent().is_textblock() || r_from.parent_offset() == 0 {
        return None;
    }
    let floor = (1..depth)
        .rev()
        .find(|d| r_from.node(*d).node_type().is_isolating())
        .unwrap_or(0);
    let surplus = slice.open_start.checked_sub(depth - floor)?;
    lift_edge(slice, Edge::Start, surplus, r_from.node(floor).node_type())
}

/// `slice` with the textblock open at its end taken out of the wrappers
/// around it that line up with no node around `to`, when the paste's last
/// textblock is to join the textblock `to` is in: text of it follows `to`,
/// or it is [defining](crate::schema::NodeSpec::defining) and the range
/// starts at its start (so all of it is replaced, and the last textblock
/// takes its place). `None` when nothing is lifted.
///
/// Chrome's `insertHTML` moves the paste's last paragraph out of a quote
/// into the block it joins: `<blockquote><p>X</p><p>Y</p></blockquote>`
/// pasted at the start of `<h2>ab</h2>` is `<blockquote><p>X</p></blockquote>`
/// then `<h2>Yab</h2>`; the last item of a list stays in the list. A
/// wrapper left with nothing goes, so `<blockquote><p>X</p></blockquote>`
/// is `<p>X</p>`. A quote that lines up with the user's (a quote pasted into
/// a heading in a quote) is the user's quote, and the paragraph stays in it.
pub(crate) fn lift_end_textblock(
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Slice> {
    let r_to = doc.resolve(Pos(to)).ok()?;
    let target = r_to.parent();
    if r_to.depth() == 0 || !target.is_textblock() {
        return None;
    }
    let text_after = r_to.parent_offset() < target.content_size();
    let replaced = target.node_type().spec().defining && r_to.start(r_to.depth()) == from;
    if !text_after && !replaced {
        return None;
    }
    let top = top_level_depth(&doc.resolve(Pos(from)).ok()?, slice)?;
    if top >= r_to.depth() {
        return None;
    }
    // The slice's last textblock lands `top + open_end` deep; what is past
    // `to`'s textblock lines up with nothing.
    let surplus = (top + slice.open_end).checked_sub(r_to.depth())?;
    lift_edge(slice, Edge::End, surplus, r_to.node(top).node_type())
}

/// `slice` moved down into the wrappers around the paste that its end would
/// otherwise close, when its end lands shallower than `to`'s textblock. A
/// slice open into a quote and a paragraph, ending in a paragraph outside the
/// quote (`<blockquote><p>1</p></blockquote><p>3</p>`), lines its quote up
/// with the user's at `<blockquote><p>ab|cd</p></blockquote>`; its last
/// paragraph is then outside the user's quote, which the fit splits around
/// it. Chrome's `insertHTML` keeps the paste in the user's quote
/// (`<blockquote><p>ab1</p><p>3cd</p></blockquote>`): the first paragraph
/// continues the text before the caret, out of its own quote, and what
/// follows it stays in the user's. So the first textblock is lifted out of
/// the wrappers that lined up with the user's ones; with no text before the
/// caret the whole start is closed instead, as in Chrome, which nests the
/// pasted quote in the user's (`<blockquote><p>1</p></blockquote>` and then
/// `<p>3abcd</p>`, both inside it). `None` when the end already lands in `to`'s textblock,
/// the wrappers it would leave are not around both ends of the range, or
/// the slice's own wrappers do not line up with them.
pub(crate) fn sink_short_end(doc: &Node, from: usize, to: usize, slice: &Slice) -> Option<Slice> {
    let r_from = doc.resolve(Pos(from)).ok()?;
    let r_to = doc.resolve(Pos(to)).ok()?;
    if slice.open_end == 0 || !r_to.parent().is_textblock() {
        return None;
    }
    let top = top_level_depth(&r_from, slice)?;
    let short = r_to.depth().checked_sub(top + slice.open_end)?;
    if short == 0 || r_from.shared_depth(Pos(to)) < top + short {
        return None;
    }
    // The wrappers the end would leave, and the slice's own wrappers at its
    // start that line up with them.
    let mut fragment = &slice.content;
    for d in top + 1..=top + short {
        let node = fragment.children().first()?;
        let wrapper = r_from.node(d);
        if node.is_textblock()
            || wrapper.node_type().is_isolating()
            || node.type_name() != wrapper.type_name()
        {
            return None;
        }
        fragment = node.content();
    }
    if r_from.parent_offset() > 0 {
        return lift_edge(slice, Edge::Start, short, r_from.node(top).node_type());
    }
    // Closed, the slice goes beside `from`'s textblock, and its end lands
    // `open_end` below that.
    (r_from.depth() - 1 + slice.open_end == r_to.depth())
        .then(|| Slice::new(slice.content.clone(), 0, slice.open_end))
}

/// `slice` with the textblock open at its `edge` taken out of the `surplus`
/// innermost wrappers around it, to stand beside the outermost of them.
/// `outer` is the type of the node the slice's top level goes into. `None`
/// when there is nothing to lift, or the textblock is
/// [defining](crate::schema::NodeSpec::defining) (a heading pasted keeps
/// its quote), or a wrapper's parent does not take the textblock (a list
/// takes only items, so the last item of a list stays in it), or a wrapper
/// is not valid without it.
fn lift_edge(slice: &Slice, edge: Edge, surplus: usize, outer: &NodeType) -> Option<Slice> {
    let levels = edge.open(slice);
    if surplus == 0 || surplus >= levels {
        return None;
    }
    // The nodes open at the edge, outermost first.
    let mut path: Vec<&Node> = Vec::with_capacity(levels);
    let mut fragment = &slice.content;
    for _ in 0..levels {
        let node = edge.child(fragment)?;
        path.push(node);
        fragment = node.content();
    }
    let textblock = path[levels - 1];
    if !textblock.is_textblock() || textblock.node_type().spec().defining {
        return None;
    }
    // The textblock lands `landing` deep in the slice, beside the outermost
    // wrapper it leaves.
    let landing = levels - 1 - surplus;
    for i in landing..levels - 1 {
        let parent = if i == 0 {
            outer
        } else {
            path[i - 1].node_type()
        };
        if !parent.content_match().accepts(textblock.type_name()) {
            return None;
        }
    }
    let content = lift_into(&slice.content, edge, landing, levels - landing, textblock)?;
    // The other edge moves only where its path runs through the textblock:
    // the wrappers held nothing else, so they went, and the textblock is
    // open there as it was (closed, below the levels still open).
    let on_both_edges = {
        let mut fragment = &slice.content;
        (0..levels).all(|_| {
            let (Some(a), Some(b)) = (edge.child(fragment), edge.other().child(fragment)) else {
                return false;
            };
            let same = std::ptr::eq(a, b);
            fragment = a.content();
            same
        })
    };
    let other = edge.other().open(slice);
    let other = if !on_both_edges || other <= landing {
        other
    } else if other >= levels {
        other - surplus
    } else {
        landing
    };
    let this = landing + 1;
    Some(match edge {
        Edge::Start => Slice::new(content, this, other),
        Edge::End => Slice::new(content, other, this),
    })
}

/// `fragment` with the node `below` levels under the `edge` child `at`
/// levels down taken out to the `edge` of that level.
fn lift_into(
    fragment: &Fragment,
    edge: Edge,
    at: usize,
    below: usize,
    textblock: &Node,
) -> Option<Fragment> {
    if at == 0 {
        let rest = without_edge(fragment, edge, below)?;
        return Some(edge.attach(&rest, textblock));
    }
    let index = edge.index(fragment);
    let node = fragment.child(index);
    let inner = lift_into(node.content(), edge, at - 1, below, textblock)?;
    Some(fragment.replace_child(index, node.copy_with_content(inner)))
}

/// The depth of the node whose children the slice's top level becomes, for
/// a fit at `from` in a textblock: beside that textblock for a closed slice;
/// for one open down to a textblock, the node that many levels above `from`
/// (the document, past its top). `None` for any other: one open into a node
/// that is not a textblock (built in code; a read paste never is) lines up
/// by that node's type, which is not known here.
fn top_level_depth(r_from: &ResolvedPos, slice: &Slice) -> Option<usize> {
    let depth = r_from.depth();
    if depth == 0 || !r_from.parent().is_textblock() {
        return None;
    }
    if slice.open_start == 0 {
        return Some(depth - 1);
    }
    let mut fragment = &slice.content;
    let mut node = None;
    for _ in 0..slice.open_start {
        let first = fragment.children().first()?;
        fragment = first.content();
        node = Some(first);
    }
    node?
        .is_textblock()
        .then(|| depth.saturating_sub(slice.open_start))
}

/// `fragment` without the node `levels` children down along its `edge`, and
/// without any node around it that is left empty. `None` when a node it is
/// taken from is not valid without it.
fn without_edge(fragment: &Fragment, edge: Edge, levels: usize) -> Option<Fragment> {
    let index = edge.index(fragment);
    let mut children = fragment.children().to_vec();
    if levels == 1 {
        children.remove(index);
        return Some(Fragment::from_children(children));
    }
    let node = &children[index];
    let inner = without_edge(node.content(), edge, levels - 1)?;
    if inner.child_count() == 0 {
        children.remove(index);
        return Some(Fragment::from_children(children));
    }
    let node = node.copy_with_content(inner);
    if !content_valid(&node) {
        return None;
    }
    Some(fragment.replace_child(index, node))
}

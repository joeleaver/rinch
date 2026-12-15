//! A paste whose last textblock is in a quote, ending in a heading's text:
//! that textblock comes out of the quote to take the heading's text
//! (#3639).

use super::*;

/// The textblock `to` is in, when it is
/// [defining](crate::schema::NodeSpec::defining) and the paste's last
/// textblock is to take its place: text of it follows `to`, or the range
/// starts at its start (so all of it is replaced). `None` otherwise.
pub(crate) fn defining_tail(doc: &Node, from: usize, to: usize) -> Option<ResolvedPos> {
    let r_to = doc.resolve(Pos(to)).ok()?;
    let target = r_to.parent();
    if r_to.depth() == 0 || !target.is_textblock() || !target.node_type().spec().defining {
        return None;
    }
    let text_after = r_to.parent_offset() < target.content_size();
    let starts_at_its_start = r_to.start(r_to.depth()) == from;
    (text_after || starts_at_its_start).then_some(r_to)
}

/// `slice` with the textblock open at its end taken out of the nodes around
/// it, when `to` is in a defining textblock that the paste's last textblock
/// joins ([`defining_tail`]) and that textblock is a plain one (not
/// defining) inside nodes it could stand in place of: a quote, not a list
/// item (a list takes only items). `None` when nothing is lifted.
///
/// Chrome's `insertHTML` moves the paste's last paragraph out of a quote
/// into the block it joins: `<blockquote><p>X</p><p>Y</p></blockquote>`
/// pasted at the start of `<h2>ab</h2>` is `<blockquote><p>X</p></blockquote>`
/// then `<h2>Yab</h2>`; the last item of a list stays in the list. A
/// wrapper left with nothing goes, so `<blockquote><p>X</p></blockquote>`
/// is `<p>X</p>`.
pub(crate) fn lift_end_textblock(
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Slice> {
    let r_to = defining_tail(doc, from, to)?;
    let levels = slice.open_end;
    if levels < 2 {
        return None;
    }
    // The nodes open at the slice's end, outermost first.
    let mut path: Vec<&Node> = Vec::with_capacity(levels);
    let mut fragment = &slice.content;
    for _ in 0..levels {
        let node = fragment.children().last()?;
        path.push(node);
        fragment = node.content();
    }
    let textblock = *path.last()?;
    if !textblock.is_textblock() || textblock.node_type().spec().defining {
        return None;
    }
    // The lifted textblock goes to the slice's top level, so that must land
    // in the defining textblock's parent: where it lands in an ancestor
    // above it (a quote pasted into a heading in a quote, the slice's quote
    // lining up with the user's), the textblock would leave the user's
    // quote, and it is not lifted.
    if top_level_depth(&doc.resolve(Pos(from)).ok()?, slice)? != r_to.depth() - 1 {
        return None;
    }
    let outer = r_to.node(r_to.depth() - 1).node_type();
    // Each wrapper's parent must take the textblock where the wrapper is.
    let parents = std::iter::once(outer).chain(path.iter().map(|n| n.node_type()));
    for parent in parents.take(levels - 1) {
        if !parent.content_match().accepts(textblock.type_name()) {
            return None;
        }
    }
    let rest = without_last(&slice.content, levels)?;
    let open_start = if rest.child_count() == 0 {
        // The wrappers held only the textblock: it is the whole slice now,
        // open at its start where it was.
        usize::from(slice.open_start >= levels)
    } else {
        slice.open_start
    };
    let content = rest.append(&Fragment::from_node(textblock.clone()));
    Some(Slice::new(content, open_start, 1))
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

/// `fragment` without the node `levels` last-children down, and without any
/// node around it that is left empty. `None` when a node it is taken from is
/// not valid without it.
fn without_last(fragment: &Fragment, levels: usize) -> Option<Fragment> {
    let children = fragment.children();
    let (last, before) = children.split_last()?;
    if levels == 1 {
        return Some(Fragment::from_children(before.to_vec()));
    }
    let inner = without_last(last.content(), levels - 1)?;
    if inner.child_count() == 0 {
        return Some(Fragment::from_children(before.to_vec()));
    }
    let node = last.copy_with_content(inner);
    if !content_valid(&node) {
        return None;
    }
    Some(fragment.replace_child(children.len() - 1, node))
}

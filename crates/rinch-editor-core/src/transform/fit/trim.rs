//! Dropping what a slice holds nothing in: the nodes open at its edges with
//! no content (#3966).

use super::*;

/// Whether `node`, open at its start `levels` deep, holds nothing but those
/// open nodes.
pub(super) fn holds_nothing(node: &Node, levels: usize) -> bool {
    match node.content().children() {
        [] => true,
        [only] => levels > 1 && holds_nothing(only, levels - 1),
        _ => false,
    }
}

/// Whether there is something in `fragment` to paste: a textblock (an empty
/// one is a line), or a node that holds no blocks (text, a rule).
fn holds_something(fragment: &Fragment) -> bool {
    fragment.children().iter().any(|node| {
        node.is_textblock() || node.is_leaf() || node.is_atom() || holds_something(node.content())
    })
}

/// `slice` without the nodes open at its edges that hold nothing, textblocks
/// aside: a slice cut right inside a list, a row or a cell ends in an empty
/// one. Such a node is not valid closed, so the fit refused the whole paste
/// or put the empty node in. ProseMirror fills it with an empty paragraph.
/// The rest stays open as deep as it was. A slice of such nodes alone is
/// empty, and pasting it deletes the range. A read paste has none.
pub(crate) fn trim_empty_edges(mut slice: Slice) -> Slice {
    if !holds_something(&slice.content) {
        return Slice::empty();
    }
    while let Some(trimmed) = trim(&slice, true).or_else(|| trim(&slice, false)) {
        slice = trimmed;
    }
    slice
}

/// `slice` without the innermost node open at its start (`at_start`) or its
/// end, when that node holds nothing and is not a textblock.
fn trim(slice: &Slice, at_start: bool) -> Option<Slice> {
    let (levels, other) = if at_start {
        (slice.open_start, slice.open_end)
    } else {
        (slice.open_end, slice.open_start)
    };
    let mut fragment = &slice.content;
    // Whether the other edge runs through the node too.
    let mut shared = true;
    let mut node = None;
    for _ in 0..levels {
        let children = fragment.children();
        shared &= children.len() == 1;
        let child = if at_start {
            children.first()
        } else {
            children.last()
        }?;
        fragment = child.content();
        node = Some(child);
    }
    let node = node?;
    if node.child_count() > 0 || node.is_textblock() || node.is_leaf() || node.is_atom() {
        return None;
    }
    let content = without_node(&slice.content, levels, at_start);
    let this = levels - 1;
    let other = if shared { other.min(this) } else { other };
    Some(if at_start {
        Slice::new(content, this, other)
    } else {
        Slice::new(content, other, this)
    })
}

/// `fragment` without the node `levels` children down along its start or end.
fn without_node(fragment: &Fragment, levels: usize, at_start: bool) -> Fragment {
    let edge = if at_start {
        0
    } else {
        fragment.child_count() - 1
    };
    if levels == 1 {
        let mut children = fragment.children().to_vec();
        children.remove(edge);
        return Fragment::from_children(children);
    }
    let node = fragment.child(edge);
    let inner = without_node(node.content(), levels - 1, at_start);
    fragment.replace_child(edge, node.copy_with_content(inner))
}

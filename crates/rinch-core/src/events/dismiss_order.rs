//! The questions the dismiss stack (`dismiss.rs`) asks of the DOM: whether the
//! focus is inside an entry's owner, and which entry's overlay is inside
//! which's (#803).

use crate::dom::NodeHandle;

/// Whether the focused element of `owner`'s document is `owner` or inside it.
/// An unknown focus (`None`) is inside nothing.
pub(super) fn focus_within(owner: &NodeHandle) -> bool {
    owner.active_element().is_some_and(|f| at_or_in(&f, owner))
}

/// Whether the user is still in the popup `owner`: the focus is inside it, or
/// nothing has the focus and the press that left it so was inside `owner` (its
/// padding, a label, a disabled control; #3996).
pub(super) fn keyboard_within(owner: &NodeHandle) -> bool {
    focus_within(owner)
        || owner
            .unfocused_press()
            .is_some_and(|pressed| at_or_in(&pressed, owner))
}

/// Whether `node` is `owner` or inside it (nodes of one document).
fn at_or_in(node: &NodeHandle, owner: &NodeHandle) -> bool {
    std::iter::successors(Some(node.clone()), |n| n.parent_node())
        .any(|n| n.node_id() == owner.node_id())
}

/// Whether `node` is a strict descendant of `ancestor` (same document).
fn strictly_inside(node: &NodeHandle, ancestor: &NodeHandle) -> bool {
    if node.doc_key() != ancestor.doc_key() || node.node_id() == ancestor.node_id() {
        return false;
    }
    let mut cur = node.parent_node();
    while let Some(n) = cur {
        if n.node_id() == ancestor.node_id() {
            return true;
        }
        cur = n.parent_node();
    }
    false
}

/// Reorder a topmost-first list of anchors so that every entry comes after
/// the entries whose anchors lie inside its own (#803), keeping the LIFO order
/// otherwise. Returns indices into `anchors`.
pub(super) fn dom_order(anchors: &[Option<NodeHandle>]) -> Vec<usize> {
    fn visit(i: usize, anchors: &[Option<NodeHandle>], seen: &mut [bool], out: &mut Vec<usize>) {
        seen[i] = true;
        if let Some(outer) = &anchors[i] {
            for j in 0..anchors.len() {
                if !seen[j]
                    && anchors[j]
                        .as_ref()
                        .is_some_and(|a| strictly_inside(a, outer))
                {
                    visit(j, anchors, seen, out);
                }
            }
        }
        out.push(i);
    }
    let mut seen = vec![false; anchors.len()];
    let mut out = Vec::with_capacity(anchors.len());
    for i in 0..anchors.len() {
        if !seen[i] {
            visit(i, anchors, &mut seen, &mut out);
        }
    }
    out
}

//! Where selectable roots stand: the roots that hold a root, the floats
//! inside one, the node a root stands at, and the document order of two
//! selection ends ([`before`]), a root inside another standing where its
//! box stands.

use super::text_selection_copy::work;

/// The roots whose lines hold root `id` (the paragraph an `inline-block`
/// stands in, and so on out), innermost first.
pub(crate) fn outer_roots(tree: &rinch_dom::NodeTree, id: u64) -> Vec<u64> {
    let node = root_node(tree, id);
    let mut out = Vec::new();
    let mut at = Some(node);
    while let Some(i) = at {
        let Some(n) = tree.get(i) else {
            break;
        };
        if let Some(b) = n.run_box
            && b != id
        {
            out.push(b);
        }
        at = n.parent;
        if let Some(p) = at
            && tree.get(p).is_some_and(|p| p.text_layout.is_some())
        {
            out.push(p);
        }
    }
    out
}

/// Whether root `inner` stands in root `outer`'s lines inside a float or
/// positioned box (on no line: an end takes it only when it says so).
pub(crate) fn floats_in(tree: &rinch_dom::NodeTree, outer: u64, inner: u64) -> bool {
    let mut at = Some(root_node(tree, inner));
    while let Some(i) = at {
        if i == outer {
            return false;
        }
        let Some(n) = tree.get(i) else {
            return false;
        };
        if is_float(n) {
            return true;
        }
        at = n.parent;
    }
    false
}

/// A float or an absolutely positioned box.
pub(super) fn is_float(n: &rinch_dom::Node) -> bool {
    use rinch_dom::computed_style::PositionValue;
    n.computed_style.float != Default::default()
        || matches!(
            n.computed_style.position,
            PositionValue::Absolute | PositionValue::Fixed
        )
}

// ── Document order ─────────────────────────────────────────────────────────

/// The node root `id` stands at in the element tree: an anonymous box at
/// its run's first member.
pub(crate) fn root_node(tree: &rinch_dom::NodeTree, id: u64) -> u64 {
    tree.get(id)
        .filter(|n| n.is_anonymous_block_box)
        .and_then(|n| n.run_members.first().copied())
        .unwrap_or(id)
}

/// The elements (and anonymous boxes) that hold root `id`: its ancestors,
/// and the box of each run one of them (or it) is in.
pub(crate) fn holders(tree: &rinch_dom::NodeTree, id: u64) -> std::collections::HashSet<u64> {
    let mut out = std::collections::HashSet::new();
    let node = root_node(tree, id);
    let mut at = Some(node);
    while let Some(i) = at {
        let Some(n) = tree.get(i) else {
            break;
        };
        if i != node {
            out.insert(i);
        }
        if let Some(b) = n.run_box
            && b != id
        {
            out.insert(b);
        }
        at = n.parent;
    }
    out
}

/// The path from the document down to node `id`.
fn path_to(tree: &rinch_dom::NodeTree, id: u64) -> Vec<u64> {
    let mut path = vec![id];
    while let Some(p) = path
        .last()
        .and_then(|&i| tree.get(i))
        .and_then(|n| n.parent)
    {
        path.push(p);
    }
    path.reverse();
    path
}

/// Whether node `a` comes before node `b` in the document (an ancestor
/// before what it holds).
pub(crate) fn node_before(tree: &rinch_dom::NodeTree, a: u64, b: u64) -> bool {
    let (pa, pb) = (path_to(tree, a), path_to(tree, b));
    work((pa.len() + pb.len()) as u64);
    let common = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
    match (pa.get(common), pb.get(common)) {
        (None, Some(_)) => true,
        (_, None) => false,
        (Some(&x), Some(&y)) => {
            let siblings = common
                .checked_sub(1)
                .and_then(|i| tree.get(pa[i]))
                .map_or(&[][..], |p| &p.children[..]);
            let at = |c: u64| {
                let i = siblings.iter().position(|&s| s == c);
                work(i.map_or(siblings.len(), |i| i + 1) as u64);
                i
            };
            at(x) < at(y)
        }
    }
}

/// Whether root `inner` stands inside root `outer`'s lines (an
/// `inline-block` in a paragraph, at any depth).
pub(crate) fn holds(tree: &rinch_dom::NodeTree, outer: u64, inner: u64) -> bool {
    outer != inner && holders(tree, inner).contains(&outer)
}

/// Where the box holding root `inner` stands in root `outer`'s text: after
/// the last of `outer`'s text before it.
pub(crate) fn box_offset(tree: &rinch_dom::NodeTree, outer: u64, inner: u64) -> usize {
    let at = root_node(tree, inner);
    tree.get(outer)
        .and_then(|n| n.text_layout.as_ref())
        .map_or(0, |l| {
            l.text_ranges
                .iter()
                .take_while(|r| node_before(tree, r.node_id, at))
                .last()
                .map_or(0, |r| r.flat_end)
        })
}

/// Whether selection end `a` comes before end `b` in the document. A root
/// inside another stands where its box stands in that root's text, not
/// where the root order puts it (after the root holding it); an offset where
/// the box stands is before it.
pub(crate) fn before(tree: &rinch_dom::NodeTree, a: (u64, usize), b: (u64, usize)) -> bool {
    if a.0 == b.0 {
        a.1 < b.1
    } else if holds(tree, a.0, b.0) {
        a.1 <= box_offset(tree, a.0, b.0)
    } else if holds(tree, b.0, a.0) {
        box_offset(tree, b.0, a.0) < b.1
    } else {
        node_before(tree, root_node(tree, a.0), root_node(tree, b.0))
    }
}

/// The outermost root that holds root `id` in its lines (`id` itself when
/// none does), not looking above `host`: a paragraph for an inline-block
/// in it.
pub(crate) fn outermost_root(tree: &rinch_dom::NodeTree, id: u64, host: u64) -> u64 {
    let is_root = |i: u64| tree.get(i).is_some_and(|n| n.text_layout.is_some());
    let mut out = id;
    let node = root_node(tree, id);
    let mut at = Some(node);
    while let Some(i) = at {
        let Some(n) = tree.get(i) else {
            break;
        };
        if i != node && is_root(i) {
            out = i;
        }
        if i == host {
            break;
        }
        if let Some(b) = n.run_box
            && b != id
            && is_root(b)
        {
            out = b;
        }
        at = n.parent;
    }
    out
}

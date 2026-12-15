//! Which text is selectable and what it says: a root's text and length, the
//! text leaf under a point, the resolved `user-select` of a node, the
//! selectable roots under a node, and the element a selection is held in.

use std::borrow::Cow;

use rinch_dom::computed_style::UserSelectValue;

/// The text of selection root `id`, which its offsets index: an IFC root's
/// laid-out text, or a text leaf's ([`rinch_dom::text_query::text_leaf_text`]).
pub(crate) fn root_text(tree: &rinch_dom::NodeTree, id: u64) -> Option<Cow<'_, str>> {
    let n = tree.get(id)?;
    match &n.text_layout {
        Some(l) => Some(Cow::Borrowed(l.text_content.as_str())),
        None => rinch_dom::text_query::text_leaf_text(tree, id).map(Cow::Owned),
    }
}

/// The length of selection root `id`'s text ([`root_text`]).
pub(crate) fn root_len(tree: &rinch_dom::NodeTree, id: u64) -> usize {
    match tree.get(id).and_then(|n| n.text_layout.as_ref()) {
        Some(l) => l.text_content.len(),
        None => root_text(tree, id).map_or(0, |t| t.len()),
    }
}

/// The text leaf under, or else nearest, the window point `(x, y)` among
/// `hit`'s children, when `hit` is a flex or grid container holding text
/// of its own: a press on the container beside its text is in it, as a
/// press beside a paragraph's last line is in the paragraph. `None` when
/// `hit` holds no text leaf.
pub(crate) fn leaf_at(tree: &rinch_dom::NodeTree, hit: u64, x: f32, y: f32) -> Option<u64> {
    let n = tree.get(hit)?;
    if n.text_layout.is_some() {
        return None;
    }
    let gap = |lo: f32, len: f32, v: f32| (lo - v).max(v - (lo + len)).max(0.0);
    n.children
        .iter()
        .filter(|&&c| root_text_leaf(tree, c))
        .map(|&c| {
            let (bx, by, bw, bh) = super::hit_testing::painted_element_box(tree, c);
            ((gap(by, bh, y), gap(bx, bw, x)), c)
        })
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)))
        .map(|(_, c)| c)
}

/// A text leaf with text ([`rinch_dom::text_query::is_text_leaf`]).
pub(super) fn root_text_leaf(tree: &rinch_dom::NodeTree, id: u64) -> bool {
    rinch_dom::text_query::is_text_leaf(tree, id)
}

/// `node`'s `user-select` as `auto` resolves it: its own value, else its
/// nearest ancestor's that is not `auto` (see the module docs).
pub(crate) fn resolved_user_select(tree: &rinch_dom::NodeTree, node: u64) -> UserSelectValue {
    let mut id = Some(node);
    while let Some(n) = id.and_then(|i| tree.get(i)) {
        if n.computed_style.user_select != UserSelectValue::Auto {
            return n.computed_style.user_select;
        }
        id = n.parent;
    }
    UserSelectValue::Auto
}

/// The selectable roots (IFC roots and text leaves) at or under `top`, in
/// document order. A run of
/// inline content beside blocks lays out in an anonymous box, which stands
/// in the order where its first member is. A root in another's lines comes
/// after the root holding it.
pub(crate) fn selectable_roots(tree: &rinch_dom::NodeTree, top: u64) -> Vec<u64> {
    let above = tree
        .get(top)
        .and_then(|n| n.parent)
        .map_or(UserSelectValue::Auto, |p| resolved_user_select(tree, p));
    let mut out = Vec::new();
    let mut seen_boxes = std::collections::HashSet::new();
    let mut stack = vec![(top, above)];
    while let Some((id, inherited)) = stack.pop() {
        let Some(n) = tree.get(id) else {
            continue;
        };
        let own = match n.computed_style.user_select {
            UserSelectValue::Auto => inherited,
            v => v,
        };
        // A run's box stands where its first member is; the roots inside
        // its members (an `inline-block` in a span of the run) follow it
        // (#2245).
        if let Some(b) = n.run_box
            && seen_boxes.insert(b)
            && let Some(anon) = tree.get(b)
            && anon.text_layout.is_some()
            && own.is_selectable()
        {
            out.push(b);
        }
        if (n.text_layout.is_some() || root_text_leaf(tree, id)) && own.is_selectable() {
            out.push(id);
        }
        stack.extend(n.children.iter().rev().map(|&c| (c, own)));
    }
    out
}

/// The element that makes `node` selectable: its nearest ancestor-or-self
/// with a `user-select` of its own.
pub(super) fn selection_host(tree: &rinch_dom::NodeTree, node: u64) -> u64 {
    let mut host = node;
    while let Some(n) = tree.get(host) {
        if n.computed_style.user_select != UserSelectValue::Auto {
            break;
        }
        match n.parent {
            Some(p) => host = p,
            None => break,
        }
    }
    host
}

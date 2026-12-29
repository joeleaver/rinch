//! What the far-end fit ([`super::far_end`]) asks of a slice: which
//! textblocks are open at its edges, and the slice without them.

use super::*;

/// Whether `slice` is open at its start down into a textblock.
pub(super) fn open_start_is_textblock(slice: &Slice) -> bool {
    let mut fragment = &slice.content;
    let mut node = None;
    for _ in 0..slice.open_start {
        let Some(first) = fragment.children().first() else {
            return false;
        };
        fragment = first.content();
        node = Some(first);
    }
    node.is_some_and(Node::is_textblock)
}

/// Whether the textblock open at `slice`'s start is also the one open at its
/// end: the slice is one textblock's content.
pub(super) fn one_textblock(slice: &Slice) -> bool {
    if slice.open_start != slice.open_end {
        return false;
    }
    let mut fragment = &slice.content;
    for _ in 0..slice.open_start {
        if fragment.child_count() != 1 {
            return false;
        }
        fragment = fragment.child(0).content();
    }
    true
}

/// The slice's content without the textblock open at its end, and that
/// textblock, when it can join `target` in `target`'s containers: it is not
/// [defining](crate::schema::NodeSpec::defining) (a pasted heading keeps
/// its place, as in Chrome), and the parent of each pasted wrapper it
/// leaves takes it (the last item of a list stays in it; `outer` is the
/// type of the node the slice's top level goes into). Wrappers left with
/// nothing go. Into a defining `target` of other markup (a heading, a code
/// block) the textblock is retyped as `target`, which keeps its type and
/// attributes, as Chrome's `<h2>3d</h2>` does, when `target` allows its
/// marks.
pub(super) fn last_textblock(
    slice: &Slice,
    outer: &NodeType,
    target: &Node,
) -> Option<(Fragment, Node)> {
    let path = end_path(slice)?;
    if !joinable(&path, outer) {
        return None;
    }
    let last = *path.last()?;
    let last = if target.node_type().spec().defining && !same_markup_but_data(last, target) {
        let marks = &target.node_type().spec().marks;
        let allowed = last
            .content()
            .children()
            .iter()
            .all(|n| n.marks().iter().all(|m| marks.allows(m.type_name())));
        let retyped = target.copy_with_content(last.content().clone());
        if !allowed || !content_valid(&retyped) {
            return None;
        }
        retyped
    } else {
        last.clone()
    };
    let rest = without_edge(&slice.content, slice.open_end, false)?;
    Some((rest, last))
}

/// Whether the textblock open at `slice`'s end can join text after it in
/// the node of type `outer` that the slice's node `skip` levels down along
/// its end goes into (`last_textblock`'s rule, without a target).
pub(super) fn joins_end(slice: &Slice, outer: &NodeType, skip: usize) -> bool {
    end_path(slice).is_some_and(|path| path.len() > skip && joinable(&path[skip..], outer))
}

/// How many levels of wrappers `slice`'s start and end are both in: the
/// nodes open at both its edges, above the textblock open at its start.
pub(super) fn shared_levels(slice: &Slice) -> usize {
    let mut fragment = &slice.content;
    let mut levels = 0;
    while levels + 1 < slice.open_start && levels < slice.open_end && fragment.child_count() == 1 {
        fragment = fragment.child(0).content();
        levels += 1;
    }
    levels
}

/// Whether everything `slice` puts beside a table cell or a list item it
/// lines up with is another of those. Its open nodes line up with the ones
/// around the range's start by the content they take, so a pasted quote can
/// stand for a cell, or for an item: it joins that cell, and a block after
/// the quote would go into the row, where only cells go. So such a stand-in
/// must hold the whole slice, and where the text after the range follows the
/// paste (`text_follows`), be open at the slice's end too, to take it.
/// `around(k)` is the node `k` levels below the slice's top level around the
/// range's start, after its parent; `block` is a block's type.
pub(super) fn stand_ins_hold<'a>(
    slice: &Slice,
    around: impl Fn(usize) -> (&'a Node, &'a Node),
    block: &NodeType,
    text_follows: bool,
) -> bool {
    let mut fragment = &slice.content;
    let mut alone = true;
    for k in 1..slice.open_start {
        let Some(open) = fragment.children().first() else {
            return false;
        };
        alone &= fragment.child_count() == 1;
        let (parent, node) = around(k);
        let stands_in = node.node_type().is_isolating()
            || (open.node_type() != node.node_type()
                && !parent.node_type().content_match().accepts(block.name()));
        if stands_in && !(alone && (slice.open_end >= k || !text_follows)) {
            return false;
        }
        fragment = open.content();
    }
    true
}

/// The position in `fragment` at the end of the text of its last textblock,
/// down along its end: where a caret goes after it. `None` when that end is
/// a node that holds no text (a rule, an image), or `fragment` is empty.
pub(super) fn end_text(fragment: &Fragment) -> Option<usize> {
    let last = fragment.children().last()?;
    let before = fragment.size() - last.node_size();
    if last.is_textblock() {
        return Some(before + 1 + last.content_size());
    }
    if last.is_leaf() {
        return None;
    }
    Some(before + 1 + end_text(last.content())?)
}

/// Whether `slice` is open at its end in a textblock, an empty one included.
pub(super) fn ends_in_textblock(slice: &Slice) -> bool {
    end_path(slice)
        .and_then(|path| path.last().copied())
        .is_some_and(Node::is_textblock)
}

/// `fragment` with `node` appended `levels` children down along its end,
/// and the position in the result `inner` tokens into `node`.
pub(super) fn append_at(
    fragment: &Fragment,
    levels: usize,
    node: Node,
    inner: usize,
) -> Option<(Fragment, usize)> {
    if levels == 0 {
        let slot = fragment.size() + inner;
        return Some((fragment.append(&Fragment::from_node(node)), slot));
    }
    let mut children = fragment.children().to_vec();
    let last = children.pop()?;
    let (content, slot) = append_at(last.content(), levels - 1, node, inner)?;
    let before = fragment.size() - last.node_size();
    children.push(last.copy_with_content(content));
    Some((Fragment::from_children(children), before + 1 + slot))
}

/// `fragment`, which ends in a node that holds no text (a rule), with the
/// textblock `block` right after that node: in the innermost container it
/// ends that takes `block` there (the item or quote a pasted rule is last
/// in, #3726). And the position in the result inside `block`.
pub(super) fn after_rule(fragment: &Fragment, block: Node) -> Option<(Fragment, usize)> {
    let mut levels = 0;
    let mut deepest = 0;
    let mut content = fragment;
    while let Some(last) = content.children().last() {
        if last.is_leaf() || last.is_atom() || last.is_textblock() {
            break;
        }
        levels += 1;
        content = last.content();
        let with = content.append(&Fragment::from_node(block.clone()));
        if content_valid(&last.copy_with_content(with)) {
            deepest = levels;
        }
    }
    append_at(fragment, deepest, block, 1)
}

/// `slice` with the textblock open at its start, whose content continues
/// `block`, made one of `block`'s type and attributes: without the marks
/// `block` does not take, and in code with its hard breaks as line ends, as
/// other pastes into a code block leave it (#3726). `None` when `block` does
/// not take that content even so (a picture in code).
pub(super) fn continuing(
    schema: &crate::schema::Schema,
    block: &Node,
    slice: &Slice,
) -> Option<Slice> {
    fn retyped(
        schema: &crate::schema::Schema,
        block: &Node,
        fragment: &Fragment,
        levels: usize,
    ) -> Option<Fragment> {
        let first = fragment.children().first()?;
        let node = if levels > 1 {
            first.copy_with_content(retyped(schema, block, first.content(), levels - 1)?)
        } else {
            let mut inline = Vec::with_capacity(first.content().child_count());
            for child in first.content().children() {
                let child = if block.node_type().spec().code && child.type_name() == "hard_break" {
                    schema.text("\n").ok()?
                } else {
                    child.with_marks(allowed_marks(block.node_type(), child.marks()))
                };
                inline.push(child);
            }
            let node = block.copy_with_content(Fragment::from_array(inline));
            if !content_valid(&node) {
                return None;
            }
            node
        };
        Some(fragment.replace_child(0, node))
    }
    let content = retyped(schema, block, &slice.content, slice.open_start)?;
    Some(Slice::new(content, slice.open_start, slice.open_end))
}

/// The nodes open at `slice`'s end, outermost first.
fn end_path(slice: &Slice) -> Option<Vec<&Node>> {
    let mut path: Vec<&Node> = Vec::with_capacity(slice.open_end);
    let mut fragment = &slice.content;
    for _ in 0..slice.open_end {
        let node = fragment.children().last()?;
        path.push(node);
        fragment = node.content();
    }
    Some(path)
}

/// Whether the last of `path` is a textblock that is not defining, and the
/// parent of each wrapper it is in takes it (`outer` is the first's).
fn joinable(path: &[&Node], outer: &NodeType) -> bool {
    let Some((last, wrappers)) = path.split_last() else {
        return false;
    };
    last.is_textblock()
        && !last.node_type().spec().defining
        && wrappers.iter().enumerate().all(|(i, w)| {
            let parent = if i == 0 {
                outer
            } else {
                wrappers[i - 1].node_type()
            };
            !w.node_type().is_isolating() && parent.content_match().accepts(last.type_name())
        })
}

/// `fragment` without the node `levels` children down along its end (or
/// its start, `at_start`), and without any node around it left empty; each
/// node it is taken from closed on that side. `None` when one is not valid
/// without it.
fn without_edge(fragment: &Fragment, levels: usize, at_start: bool) -> Option<Fragment> {
    let mut children = fragment.children().to_vec();
    let edge = if at_start {
        0
    } else {
        children.len().checked_sub(1)?
    };
    if children.is_empty() {
        return None;
    }
    if levels == 1 {
        children.remove(edge);
        return Some(Fragment::from_children(children));
    }
    let inner = without_edge(children[edge].content(), levels - 1, at_start)?;
    if inner.child_count() == 0 {
        children.remove(edge);
    } else {
        let node = children[edge].copy_with_content(inner);
        if !content_valid(&node) {
            return None;
        }
        children[edge] = node;
    }
    Some(Fragment::from_children(children))
}

/// Whether the nodes open at the end of `fragment`, `levels` deep, are valid
/// closed as they are.
pub(super) fn end_closes(fragment: &Fragment, levels: usize) -> bool {
    let mut fragment = fragment;
    for _ in 0..levels {
        let Some(node) = fragment.children().last() else {
            return false;
        };
        if !content_valid(node) {
            return false;
        }
        fragment = node.content();
    }
    true
}

/// `slice` with the textblock open at its start taken out of the wrappers
/// around it, to stand at the slice's top level before them, open: what a
/// slice open deeper than the range's start does there (#3708). The
/// fitter's rule, that content open at the slice's start continues the
/// textblock the range starts in, made one level deep: a pasted list's
/// first item's paragraph continues the text before the range
/// (`<p>a1</p>`), and the items after it stay in their list. Only lifts
/// that the content match refuses come here (a list takes items, not
/// paragraphs); `lift_start_textblock` lifts the rest. `None` when the
/// slice is one textblock or does not start in one.
pub(super) fn start_alone(slice: &Slice) -> Option<Slice> {
    if slice.open_start < 2 || one_textblock(slice) || !open_start_is_textblock(slice) {
        return None;
    }
    let mut first = slice.content.children().first()?;
    for _ in 1..slice.open_start {
        first = first.content().children().first()?;
    }
    let rest = without_edge(&slice.content, slice.open_start, true)?;
    // The end's path ran through the start's only where the two share
    // nodes, and a node left with nothing is one that held only the first
    // textblock: then the slice was that textblock (excluded above), so the
    // end is open as deep as it was.
    let content = Fragment::from_node(first.clone()).append(&rest);
    Some(Slice::new(content, 1, slice.open_end))
}

/// `slice`, which is one textblock's content, without the wrappers around
/// that textblock: what [`start_alone`] is for a longer slice. `None` for
/// any other slice.
pub(super) fn textblock_alone(slice: &Slice) -> Option<Slice> {
    if slice.open_start == 0 || !one_textblock(slice) || !open_start_is_textblock(slice) {
        return None;
    }
    let content = content_at(&slice.content, slice.open_start - 1);
    Some(Slice::new(content, 1, 1))
}

/// `slice` as blocks after the textblock `block`, whose text before the
/// range none of them continues: a rule, or a picture where `block` is
/// code. It starts with an empty `block`, open, to close that text.
pub(super) fn apart_from(block: &Node, slice: &Slice) -> Slice {
    let content =
        Fragment::from_node(block.copy_with_content(Fragment::empty())).append(&slice.content);
    Slice::new(content, 1, slice.open_end)
}

/// The slice's content with `remainder`, the text after the range in its
/// textblock, joined to the textblock open at the slice's end, and that end
/// closed: the paste (or nothing, for a deletion) carrying the text after
/// the range into the containers the range starts in (`far_end`'s
/// `carry`). `None` when the slice does not end in a textblock that takes
/// `remainder` (its marks included), or a node at its end is not valid
/// closed.
pub(super) fn carried(slice: &Slice, remainder: &Fragment) -> Option<Fragment> {
    let mut fragment = &slice.content;
    let mut last = None;
    for _ in 0..slice.open_end {
        let node = fragment.children().last()?;
        fragment = node.content();
        last = Some(node);
    }
    let last = last?;
    if remainder.size() > 0 {
        let marks = &last.node_type().spec().marks;
        if !last.is_textblock()
            || !remainder
                .children()
                .iter()
                .all(|n| n.marks().iter().all(|m| marks.allows(m.type_name())))
        {
            return None;
        }
    }
    let content = add_to_fragment(&slice.content, slice.open_end, remainder);
    end_closes(&content, slice.open_end).then_some(content)
}

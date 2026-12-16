//! A paste over a range that ends inside containers its start is not in: a
//! second quote, a list, a table cell (#3680).
//!
//! The fitter joins the text after such a range to the paste's last
//! textblock wherever that lands, and closes the containers it came out of.
//! A container left empty is not valid (a cell holds a block at least), and
//! nothing here creates nodes to fill one, so the container went: the
//! paste lost the user's second quote, or the whole table the range ended
//! in. Chrome's `insertHTML` keeps the text after the range where it is,
//! in every container around it, and takes out only what the range
//! selected (measured in Chrome 159):
//!
//! - in a quote, the paste's last paragraph joins that text in the quote:
//!   `<blockquote><p>1</p></blockquote><p>3</p>` pasted over
//!   `<blockquote><p>a[b</p></blockquote><blockquote><p>c]d</p></blockquote>` is
//!   `<blockquote><p>a1</p></blockquote><blockquote><p>3d</p></blockquote>`;
//! - in a list item or a table cell, nothing pasted joins it: the paste
//!   ends before the container, which keeps its place. Rows before the
//!   range's end go, the cells before it in its row are emptied, so the
//!   grid keeps its columns: `<p>x[ab</p>` and a table whose second row's
//!   second cell holds `c]d`, with `<p>1</p>` pasted, is `<p>x1</p>` and a table of
//!   one row, an empty cell and `<p>d</p>`.
//!
//! [`fit_far_end`] builds that step directly, one [`ReplaceStep`] whose
//! slice is open down to the range's end, and the caller takes it when it
//! applies.

use super::*;

/// The fit of `slice` over `from..to` that keeps the text after `to` in the
/// containers around it that are not around `from` (the module doc). `None`
/// when the range does not end in such a container, or the slice does not
/// line up with the text before `from`, or the step does not apply; the
/// other fits are tried then.
///
/// A slice of one textblock pasted over a range that ends in a quote joins
/// the text before and after the range in the first block and the quote
/// goes, as in Chrome (`None` here). Only a slice open at its start is
/// taken (a read paste always is), and only from a textblock in no table
/// cell the end is not also in. From a textblock's start into a list item
/// (no cell around the end) it is `None` too: Chrome deletes the range
/// first there, which joins the item, and pastes at the start, which is the
/// fit's own join.
pub(crate) fn fit_far_end(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Fit> {
    far_end(schema, doc, from, to, slice, Apart::Containers)
}

/// The deletion of `from..to` that keeps the text after `to` in the table
/// cells around it that are not around `from`, as Chrome's delete does:
/// rows before the range's end go, the cells before it in its row are
/// emptied, and the text after it stays in its cell
/// (`<p>x[</p>`, a table of `ab` `cd` / `e]f` `gh`, deletes to `<p>x</p>`
/// and a table of `f` `gh`). The fit took the text out of the cell and the
/// cell out of its row. Any other container (a quote, a list item) is
/// joined, as Chrome joins it. `None` when the range ends in no such cell.
pub(crate) fn delete_far_end(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
) -> Option<Fit> {
    // Nothing pasted: the textblock `from` is in, closed after `from`.
    let block = doc.resolve(Pos(from)).ok()?.parent().clone();
    let empty = Slice::new(
        Fragment::from_node(block.copy_with_content(Fragment::empty())),
        1,
        1,
    );
    far_end(schema, doc, from, to, &empty, Apart::Cells)
}

/// Which containers around a range's end keep the text after it apart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Apart {
    /// A cell, or a container whose parent takes only its own kind (a list
    /// item): what a paste keeps apart.
    Containers,
    /// A cell: what a deletion keeps apart.
    Cells,
}

fn far_end(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
    apart: Apart,
) -> Option<Fit> {
    let (r_from, r_to) = (doc.resolve(Pos(from)).ok()?, doc.resolve(Pos(to)).ok()?);
    let (depth_f, depth_t) = (r_from.depth(), r_to.depth());
    if depth_f == 0
        || depth_t == 0
        || slice.open_start == 0
        || slice.open_end == 0
        || !r_from.parent().is_textblock()
        || !r_to.parent().is_textblock()
    {
        return None;
    }
    let shared = r_from.shared_depth(Pos(to));
    // A container around `to`'s textblock that `from` is not in, which the
    // range does not run to the end of (a range to the end of a table,
    // select-all's, takes it whole).
    if depth_t < shared + 2
        || (shared + 1..=depth_f).any(|d| r_from.node(d).node_type().is_isolating())
        || (to == r_to.end(depth_t)
            && (shared + 1..depth_t).all(|d| r_to.index(d) + 1 == r_to.node(d).child_count()))
    {
        return None;
    }
    // The depth of the node the slice's top level goes into.
    let top = depth_f.checked_sub(slice.open_start)?;
    if top < shared || !open_start_is_textblock(slice) {
        return None;
    }
    let wrappers: Vec<&Node> = (shared + 1..depth_t).map(|d| r_to.node(d)).collect();
    // A container nothing pasted joins: a cell, or one whose parent takes
    // only its own kind (a list takes items).
    let target = r_to.parent();
    let cell = (shared + 1..depth_t).any(|d| r_to.node(d).node_type().is_isolating());
    let item = apart == Apart::Containers
        && (shared + 1..depth_t).any(|d| {
            !r_to
                .node(d - 1)
                .node_type()
                .content_match()
                .accepts(target.type_name())
        });
    // From a textblock's start, Chrome deletes the range first, which joins
    // the item to it, and pastes there: the fit's own join.
    if item && !cell && r_from.parent_offset() == 0 {
        return None;
    }
    let keeps_apart = cell || item;
    let single = one_textblock(slice);
    let joined = (!keeps_apart)
        .then(|| last_textblock(slice, r_from.node(top).node_type(), target))
        .flatten();
    let (rest, last) = match joined {
        Some((rest, last)) if !single => (rest, Some(last)),
        // One textblock continues the text before the range, which the
        // text after it joins: the quote goes, as in Chrome.
        _ if single && !keeps_apart => return None,
        // The slice ends before the containers, closed.
        _ => {
            if !end_closes(&slice.content, slice.open_end) {
                return None;
            }
            (slice.content.clone(), None)
        }
    };
    // Where the pasted content ends in the new document, before the
    // containers: the caret goes there (the content's opening tokens are
    // the ones `from` is past), or into `last`.
    let rest_end = from + rest.size() - slice.open_start;
    // The slice's top level wrapped up to the shared node in copies of the
    // nodes around `from` (open at their start, joined with them).
    let mut start = rest;
    for d in (shared + 1..=top).rev() {
        start = Fragment::from_node(r_from.node(d).copy_with_content(start));
    }
    let tail = chain(schema, &r_to, &wrappers, shared + 1, last.as_ref())?;
    let content = start.append(&Fragment::from_node(tail));
    let open_start = depth_f - shared;
    let open_end = depth_t - shared;
    let fitted = Slice::new(content, open_start, open_end);
    let end = match last {
        // Inside the joined textblock, after the pasted text: where the
        // slice's open end is.
        Some(_) => from + fitted.size(),
        None => rest_end,
    };
    let step: Box<dyn Step> = Box::new(ReplaceStep::new(from, to, fitted));
    let done = applied(doc, step.as_ref())?;
    // A deletion that empties a cell holding only a leaf (a rule) gives it
    // a paragraph; one that deletes nothing more is not this one.
    if apart == Apart::Cells && done.content_size() >= doc.content_size() {
        return None;
    }
    Some(Fit { step, end })
}

/// Whether `slice` is open at its start down into a textblock.
fn open_start_is_textblock(slice: &Slice) -> bool {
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
fn one_textblock(slice: &Slice) -> bool {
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
/// its place, as in Chrome), `target` is not a defining textblock of other
/// markup, and the parent of each pasted wrapper it leaves takes it (the
/// last item of a list stays in it; `outer` is the type of the node the
/// slice's top level goes into). Wrappers left with nothing go.
fn last_textblock(slice: &Slice, outer: &NodeType, target: &Node) -> Option<(Fragment, Node)> {
    let mut path: Vec<&Node> = Vec::with_capacity(slice.open_end);
    let mut fragment = &slice.content;
    for _ in 0..slice.open_end {
        let node = fragment.children().last()?;
        path.push(node);
        fragment = node.content();
    }
    let (last, wrappers) = path.split_last()?;
    if !last.is_textblock()
        || last.node_type().spec().defining
        || (target.node_type().spec().defining && !same_markup_but_data(last, target))
        || wrappers.iter().enumerate().any(|(i, w)| {
            let parent = if i == 0 {
                outer
            } else {
                wrappers[i - 1].node_type()
            };
            w.node_type().is_isolating() || !parent.content_match().accepts(last.type_name())
        })
    {
        return None;
    }
    let rest = without_end(&slice.content, slice.open_end)?;
    Some((rest, (*last).clone()))
}

/// `fragment` without the node `levels` children down along its end, and
/// without any node around it left empty; each node it is taken from closed.
/// `None` when one is not valid without it.
fn without_end(fragment: &Fragment, levels: usize) -> Option<Fragment> {
    let mut children = fragment.children().to_vec();
    let last = children.len().checked_sub(1)?;
    if levels == 1 {
        children.pop();
        return Some(Fragment::from_children(children));
    }
    let inner = without_end(children[last].content(), levels - 1)?;
    if inner.child_count() == 0 {
        children.pop();
    } else {
        let node = children[last].copy_with_content(inner);
        if !content_valid(&node) {
            return None;
        }
        children[last] = node;
    }
    Some(Fragment::from_children(children))
}

/// Whether the nodes open at the end of `fragment`, `levels` deep, are valid
/// closed as they are.
fn end_closes(fragment: &Fragment, levels: usize) -> bool {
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

/// The containers around `to` from depth `depth` down, each holding only
/// what the range leaves of it: the next container, after the cells before
/// it emptied (a row keeps its columns) and every other node before it
/// gone. The innermost holds `last`, the paste's textblock that joins the
/// text after `to`, or an empty copy of `to`'s textblock.
fn chain(
    schema: &crate::schema::Schema,
    r_to: &ResolvedPos,
    wrappers: &[&Node],
    depth: usize,
    last: Option<&Node>,
) -> Option<Node> {
    let Some((wrapper, inner)) = wrappers.split_first() else {
        return Some(match last {
            Some(last) => last.clone(),
            None => r_to.parent().copy_with_content(Fragment::empty()),
        });
    };
    let child = chain(schema, r_to, inner, depth + 1, last)?;
    let mut children = Vec::new();
    for before in &wrapper.content().children()[..r_to.index(depth)] {
        if before.node_type().is_isolating() {
            children.push(emptied(schema, before)?);
        }
    }
    children.push(child);
    Some(wrapper.copy_with_content(Fragment::from_children(children)))
}

/// `cell` holding one empty paragraph (Chrome's `<td></td>`): none of the
/// cell's text, and none of its blocks' app data attributes, which went
/// with the blocks.
fn emptied(schema: &crate::schema::Schema, cell: &Node) -> Option<Node> {
    let paragraph = schema.branch("paragraph", Fragment::empty()).ok()?;
    let cell = cell.copy_with_content(Fragment::from_node(paragraph));
    content_valid(&cell).then_some(cell)
}

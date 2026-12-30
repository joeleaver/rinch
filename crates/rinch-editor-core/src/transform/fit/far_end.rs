//! A paste over a range whose ends are in different containers: one ends in
//! a second quote, a list item or a table cell the other is not in (#3680
//! at the end, #3705 at the start).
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
//! The start is the mirror image (#3705). Out of a quote the range starts
//! in, the paste's last paragraph leaves the quote to join the text after
//! the range (`<blockquote><p>a[b</p></blockquote><p>c]d</p>` + `<p>1</p><p>3</p>`
//! is `<blockquote><p>a1</p></blockquote><p>3d</p>`), and a heading, rule or
//! list there stays in the quote; out of a list item or cell nothing
//! leaves, and the text after the range stays where it is. Cells after the
//! range's start in its row are emptied, and rows after its row go.
//!
//! [`fit_far_end`] builds that step directly, one [`ReplaceStep`] whose
//! slice is open down to both ends, and the caller takes it when it
//! applies.

use super::far_end_slice::{
    after_rule, apart_from, append_at, carried, continuing, end_closes, end_text, joins_end,
    last_textblock, one_textblock, open_start_is_textblock, shared_levels, stand_ins_hold,
    start_alone, textblock_alone,
};
use super::*;

/// The fit of `slice` over `from..to` that keeps the text after `to` in the
/// containers around it that are not around `from`, and the paste in those
/// around `from` that are not around `to` (the module doc). `None` when the
/// range's ends are in the same containers, or the slice does not line up
/// with the text before `from`, or the step does not apply; the other fits
/// are tried then.
///
/// A slice of one textblock pasted over a range that ends in a quote joins
/// the text before and after the range in the first block and the quote
/// goes, as in Chrome (`None` here), and so does one over a range out of a
/// quote. A slice closed at its start is taken only out of a cell, after
/// text in it. From a textblock's start into a list item (no cell around the
/// end), or out of a quote or list item to a paragraph after it, it is
/// `None` too: Chrome deletes the range first there, which joins the two,
/// and pastes at the start, which is the fit's own join. Out of a cell,
/// that deletion keeps the cells after the range's start (they are
/// emptied), and the text after the range joins the paste's last textblock
/// in the cell. A range from one cell into another is `None`.
pub(crate) fn fit_far_end(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Fit> {
    far_end(schema, doc, from, to, slice, Apart::Containers)
}

/// The deletion of `from..to` that keeps the table cells the range runs
/// into or out of, as Chrome's delete does. Into a cell its start is not
/// in, rows before the range's end go, the cells before it in its row are
/// emptied, and the text after it stays in its cell (`<p>x[</p>`, a table
/// of `ab` `cd` / `e]f` `gh`, deletes to `<p>x</p>` and a table of `f`
/// `gh`); a cell that held only a rule is emptied too (#3707). Out of a
/// cell to a block after its table, the cells after the range's start in
/// its row are emptied, rows after it go, and the text after the range
/// joins the cell's text (`<td><p>ad</p></td><td><p></p></td>`). The fit
/// took the text out of the cell and the cell out of its row. Any other
/// container (a quote, a list item) is joined, as Chrome joins it. `None`
/// when the range runs into or out of no such cell.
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
        || !r_from.parent().is_textblock()
        || !r_to.parent().is_textblock()
    {
        return None;
    }
    let shared = r_from.shared_depth(Pos(to));
    // Containers around one end's textblock that the other end is not in.
    let (start_side, end_side) = (depth_f >= shared + 2, depth_t >= shared + 2);
    if !start_side && !end_side {
        return None;
    }
    let cell = |r: &ResolvedPos, depth: usize| {
        (shared + 1..depth).any(|d| r.node(d).node_type().is_isolating())
    };
    let (cell_from, cell_to) = (cell(&r_from, depth_f), cell(&r_to, depth_t));
    let at_start = r_from.parent_offset() == 0;
    let text_after = to < r_to.end(depth_t);
    let target = r_to.parent();
    // Out of a cell into another cell is #1847's (or two tables').
    if cell_from && cell_to {
        return None;
    }
    // A slice closed at its start (a rule) goes after the text before the
    // range, in its cell. From the cell's text's start `fit_after_delete`
    // has it, and out of any other container it is the other fits'.
    let from_text = cell_from && !at_start;
    let closed_start = match slice.open_start {
        0 if from_text => Some(apart_from(r_from.parent(), slice)),
        0 => return None,
        _ => None,
    };
    let slice = closed_start.as_ref().unwrap_or(slice);
    // A range to the end of the containers around its end (select-all's)
    // takes them whole.
    let takes_end = !text_after
        && (shared + 1..depth_t).all(|d| r_to.index(d) + 1 == r_to.node(d).child_count());
    // Out of a cell, the text after the range goes into the cell, after the
    // paste: a deletion's join, a paste from the cell's text's start
    // (Chrome deletes first; into a quote or list it then pastes in the
    // quote, and here the paste stays in the cell), or a range to the end
    // of the block and of the containers around it (nothing is left of
    // them, #3725). The containers around that text go when the range
    // leaves them empty. Out of any other container these are the fit's own
    // join, as in Chrome.
    let carry = cell_from && (takes_end || at_start || apart == Apart::Cells);
    if end_side && !carry && takes_end {
        return None;
    }
    if !end_side && !carry && (at_start || !text_after || apart == Apart::Cells) {
        return None;
    }
    // The depth of the node the slice's top level goes into, when the nodes
    // open at the slice's start can join those around `from` there. One
    // that does not line up (open deeper than the range's start, or a list
    // open where `from` is in a quote or cell: a list pasted after a
    // paragraph's text) has its first textblock continue that text alone.
    let fits = |s: &Slice| {
        let top = depth_f.checked_sub(s.open_start).filter(|t| *t >= shared)?;
        let mut fragment = &s.content;
        let aligned = (1..s.open_start).all(|k| {
            let Some(open) = fragment.children().first() else {
                return false;
            };
            fragment = open.content();
            open.node_type()
                .compatible_content(r_from.node(top + k).node_type())
        });
        aligned.then_some(top)
    };
    let lined_up = fits(slice);
    // Out of a cell, a quote can line up with the cell itself or with a list
    // item in it, and what the slice has after that quote, or the text after
    // the range, would then get a cell or an item of its own (#3957).
    let lined_up = lined_up.filter(|top| {
        !cell_from
            || stand_ins_hold(
                slice,
                |k| (r_from.node(top + k - 1), r_from.node(top + k)),
                target.node_type(),
                carry && text_after,
            )
    });
    // From the start of the cell's text, the quote goes in whole before the
    // text after the range, which keeps its block, as outside a table.
    if lined_up.is_none() && at_start && fits(slice).is_some() {
        if !start_closes(slice.content.child(0), slice.open_start) {
            return None;
        }
        let whole = Slice::new(slice.content.clone(), 0, slice.open_end);
        let before = doc.resolve(Pos(r_from.before(depth_f)?)).ok()?;
        let depths = (shared, depth_f - 1);
        return carry_step(schema, doc, (&before, &r_to), depths, &whole, apart);
    }
    let slice = match lined_up {
        Some(_) => slice.clone(),
        None => start_alone(slice).or_else(|| cell_from.then(|| textblock_alone(slice))?)?,
    };
    let continued = cell_from.then(|| continuing(schema, r_from.parent(), &slice));
    let slice = match continued.flatten() {
        Some(slice) => slice,
        None if from_text => apart_from(r_from.parent(), &slice),
        None => slice,
    };
    let top = fits(&slice)?;
    // A cell around `from` below the slice's top level would leave its row
    // inside the slice, and the cells after it would go.
    if !open_start_is_textblock(&slice)
        || (top + 2..depth_f).any(|d| r_from.node(d).node_type().is_isolating())
    {
        return None;
    }
    let wrappers: Vec<&Node> = (shared + 1..depth_t).map(|d| r_to.node(d)).collect();
    let open_start = depth_f - shared;
    if carry {
        return carry_step(schema, doc, (&r_from, &r_to), (shared, top), &slice, apart);
    }
    // A container nothing pasted joins, or leaves: a cell, or one whose
    // parent takes only its own kind (a list takes items).
    let item = |r: &ResolvedPos, depth: usize| {
        apart == Apart::Containers
            && (shared + 1..depth).any(|d| {
                !r.node(d - 1)
                    .node_type()
                    .content_match()
                    .accepts(r.parent().type_name())
            })
    };
    let item_to = item(&r_to, depth_t);
    // From a textblock's start, Chrome deletes the range first, which joins
    // the item to it, and pastes there: the fit's own join.
    if item_to && !cell_to && at_start {
        return None;
    }
    let keeps_apart = cell_to || item_to || (!at_start && (cell_from || item(&r_from, depth_f)));
    let single = one_textblock(&slice);
    let joined = (!keeps_apart)
        .then(|| last_textblock(&slice, r_from.node(top).node_type(), target))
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
    // Out of a cell, the caret stays in it, at the end of the paste's last
    // textblock: past a rule there is no place for it there (Chrome's is
    // after the rule), so an empty paragraph follows the rule, in the item
    // or quote the rule is in (#3726), and the caret goes into it. Elsewhere
    // the caret finds its place from the end of the content.
    let rest = match end_text(&rest) {
        None if cell_from && last.is_none() => {
            after_rule(&rest, schema.branch("paragraph", Fragment::empty()).ok()?)?.0
        }
        _ => rest,
    };
    // Where the pasted content ends in the new document, before the
    // containers: the caret goes there (the content's opening tokens are
    // the ones `from` is past), or into `last`.
    let rest_end = match end_text(&rest) {
        Some(text) if cell_from => from + text - slice.open_start,
        _ => from + rest.size() - slice.open_start,
    };
    let start = wrap_start(schema, &r_from, shared, top, rest)?;
    let tail = chain(schema, &r_to, &wrappers, shared + 1, last.as_ref())?;
    let content = start.append(&Fragment::from_node(tail));
    let fitted = Slice::new(content, open_start, depth_t - shared);
    let end = match last {
        // Inside the joined textblock, after the pasted text: where the
        // slice's open end is.
        Some(_) => from + fitted.size(),
        None => rest_end,
    };
    changed(doc, Box::new(ReplaceStep::new(from, to, fitted)), end)
}

/// The step that carries the text after the range into the cell the range
/// starts in, after the paste (`far_end`'s `carry`). It joins the paste's
/// last textblock where that is a plain one (a paragraph, or one in a
/// quote: Chrome's `<p>3d</p>`), and a deletion's; after a heading, code
/// block, list, table or rule it stays a block of its own after them, as
/// in Chrome (`<h3>3</h3><p>d</p>`). The containers around the text after
/// the range that the range leaves empty go, and the rest stay
/// (`<blockquote><p>c]d</p><p>e</p></blockquote>` keeps `<p>e</p>` in its
/// quote). One `ReplaceAroundStep` whose gap is that text, so positions in
/// it map to where it goes.
/// `r_from` is in the textblock the range starts in, or, for a slice closed
/// at its start, right before it: the slice then takes its place.
fn carry_step(
    schema: &crate::schema::Schema,
    doc: &Node,
    (r_from, r_to): (&ResolvedPos, &ResolvedPos),
    (shared, top): (usize, usize),
    slice: &Slice,
    apart: Apart,
) -> Option<Fit> {
    let depth_f = r_from.depth();
    let target = r_to.parent();
    let remainder = target
        .content()
        .cut(r_to.parent_offset(), target.content_size());
    // The slice's nodes that both its ends are in join `from`'s containers:
    // the deepest, `container`, is where the text after the range goes when
    // it does not join the paste's last textblock.
    let levels = shared_levels(slice);
    let container = r_from.node(top + levels);
    let joins = slice.open_end > 0
        && (apart == Apart::Cells
            || one_textblock(slice)
            || joins_end(slice, container.node_type(), levels))
        && carried(slice, &remainder).is_some();
    // The closed content at the slice's top level, and where in it the text
    // after the range goes.
    let (closed, slot) = if joins {
        let closed = carried(slice, &Fragment::empty())?;
        let slot = closed.size() - slice.open_end;
        (closed, slot)
    } else {
        if !end_closes(&slice.content, slice.open_end) {
            return None;
        }
        // Nothing is after the range: the slice ends the cell's content, and
        // the caret goes to the end of its last textblock. After a rule there
        // is no place for the caret in the cell (Chrome's is after the rule),
        // so the empty block after the range stays, after the rule.
        if remainder.size() == 0 {
            let (closed, slot) = match end_text(&slice.content) {
                Some(slot) => (slice.content.clone(), slot),
                None => after_rule(&slice.content, target.copy_with_content(Fragment::empty()))?,
            };
            let at = (slot, slot);
            return carry_into(doc, (r_from, r_to), (shared, top), closed, at, schema);
        }
        // The text after the range keeps its block, last in `container`: in
        // the cell, or in an item of its own in `from`'s list (Chrome's
        // `<li>2</li><li><p>d</p></li>`), a new one (a task item's state is
        // not `d`'s).
        let own = target.copy_with_content(Fragment::empty());
        let (own, inner) = if container
            .node_type()
            .content_match()
            .accepts(own.type_name())
        {
            (own, 1)
        } else {
            let item = top + levels + 1;
            if item >= depth_f || r_from.node(item).node_type().is_isolating() {
                return None;
            }
            let wrapped = schema
                .branch(r_from.node(item).type_name(), Fragment::from_node(own))
                .ok()?;
            (wrapped, 2)
        };
        append_at(&slice.content, levels, own, inner)?
    };
    // In a block of its own the text after the range is not the paste's: a
    // paste that ends in text has the caret at the end of that text, as in
    // Chrome, and one that ends closed (a rule, a table) before what follows.
    let caret = match end_text(&slice.content) {
        Some(text) if !joins && slice.open_end > 0 => text,
        _ => slot,
    };
    let at = (slot, caret);
    carry_into(doc, (r_from, r_to), (shared, top), closed, at, schema)
}

/// `carry_step`'s step: `closed`, the content at the slice's top level, with
/// the text after the range at `slot` in it and the caret at `caret`.
fn carry_into(
    doc: &Node,
    (r_from, r_to): (&ResolvedPos, &ResolvedPos),
    (shared, top): (usize, usize),
    closed: Fragment,
    (slot, caret): (usize, usize),
    schema: &crate::schema::Schema,
) -> Option<Fit> {
    let (depth_f, depth_t) = (r_from.depth(), r_to.depth());
    // The deepest container around the text after the range that holds
    // something after it: it stays, open at the slice's end, and the ones
    // inside it go.
    let kept = (shared + 1..depth_t)
        .rev()
        .find(|&d| r_to.index(d) + 1 < r_to.node(d).child_count())
        .unwrap_or(shared);
    let mut tail = Fragment::empty();
    for d in (shared + 1..=kept).rev() {
        tail = Fragment::from_node(r_to.node(d).copy_with_content(tail));
    }
    let content = wrap_start(schema, r_from, shared, top, closed)?.append(&tail);
    // `slot` and `caret` are past the slice's `depth_f - top` opening tokens,
    // which `from` is past too.
    let insert = (slot + top).checked_sub(depth_f)?;
    let end = (r_from.pos().0 + caret + top).checked_sub(depth_f)?;
    let fitted = Slice::new(content, depth_f - shared, kept - shared);
    let step: Box<dyn Step> = Box::new(ReplaceAroundStep::new(
        r_from.pos().0,
        r_to.after(kept + 1)?,
        r_to.pos().0,
        r_to.end(depth_t),
        fitted,
        insert,
        false,
    ));
    changed(doc, step, end)
}

/// The fit of `step`, when it applies and changes the document: a step
/// that only closes and reopens the nodes between the range's ends deletes
/// nothing, and is not this fit. (A deletion that empties a cell holding
/// only a rule gives it a paragraph, so the document can grow: #3707.)
fn changed(doc: &Node, step: Box<dyn Step>, end: usize) -> Option<Fit> {
    let done = applied(doc, step.as_ref())?;
    (done != *doc).then_some(Fit { step, end })
}

/// `content`, the slice's top level, wrapped up to the shared node in
/// copies of the nodes around `from` from depth `top` up (open at their
/// start, joined with them). Each holds after it only the cells after the
/// range's start, emptied, so a row keeps its columns; every other node
/// after it is in the range, and goes.
fn wrap_start(
    schema: &crate::schema::Schema,
    r_from: &ResolvedPos,
    shared: usize,
    top: usize,
    content: Fragment,
) -> Option<Fragment> {
    let mut start = content;
    for d in (shared + 1..=top).rev() {
        let node = r_from.node(d);
        let mut children = start.children().to_vec();
        for after in &node.content().children()[r_from.index(d) + 1..] {
            if after.node_type().is_isolating() {
                children.push(emptied(schema, after)?);
            }
        }
        start = Fragment::from_node(node.copy_with_content(Fragment::from_children(children)));
    }
    Some(start)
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

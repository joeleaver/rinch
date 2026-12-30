//! Fitting a [`Slice`] into a document range it does not fit as it is.
//!
//! [`ReplaceStep`] is strict: the slice's open depths must line up with the
//! range's, and every node it rebuilds must be valid. Content that comes from
//! somewhere else — a paste — rarely lines up: a list has no place in the
//! paragraph the caret is in. This module finds the step that puts as much of
//! the slice as possible into the range **with its structure**, closing or
//! splitting the nodes around the range where the content needs it.
//!
//! It is ProseMirror's algorithm, in two layers (`prosemirror-transform`,
//! `replace.ts`):
//!
//! - [`fit_step`] is the `Fitter`. It walks the slice from its start and
//!   places each piece in the deepest open node around the range's start that
//!   takes it — the *frontier* — closing frontier nodes that do not. Content
//!   that is open at the slice's start therefore continues the textblock the
//!   range starts in; a closed block closes that textblock and goes in beside
//!   it. At the end it joins the frontier back to what follows the range, and
//!   when the placed content ends inside a textblock, the inline content after
//!   the range moves into that textblock.
//! - `replace_range` is `replaceRange`: before fitting, it looks at whether
//!   the range covers whole nodes (a caret in an empty textblock does) and
//!   whether the slice starts in a [defining](crate::schema::NodeSpec::defining)
//!   node. If so, the defining node is kept and replaces the covered node,
//!   rather than its content being poured into it: a list pasted on an empty
//!   line is a list, a heading pasted on an empty line is a heading.
//!
//! Two things ProseMirror does are not done here, because the content
//! matcher (`ContentMatch`) has no way to ask
//! for them: nodes are never *created* to make content valid (`fillBefore`),
//! and content is never *wrapped* in a node it was not in (`findWrapping`).
//! A fit that would need either fails. And one thing is added: the fit never
//! leaves an [isolating](crate::schema::NodeSpec::isolating) node (a table
//! cell) the range starts in.
//!
//! A paste at the start of a defining textblock (a heading, a code block)
//! keeps that block, as Chrome does, where ProseMirror empties it (#3102):
//! `replace_range` also tries the range widened to just before the
//! textblock, and the fitter joins the textblock the slice ends in to it,
//! retyped as it (`Fitter::join_into`), or leaves a defining one before it.
//! The same join keeps a defining block's tail its type wherever text of it
//! follows the range, in its middle or after a range from another block
//! (#3100), and over all of it when the fit starts before it (#3639). The
//! slice's last paragraph is lifted out of the quotes it ends in first
//! (`lift::lift_end_textblock`), as Chrome does, so it is the one joined.
//!
//! [`prepare`] reshapes the slice before any candidate, as Chrome's
//! `insertHTML` keeps a paste (#3650, #3651): wrappers that line up with no
//! node around the paste keep their place, with the first textblock lifted
//! out of them to continue the text before the caret
//! (`lift::lift_start_textblock`) and the last to join the text after it;
//! a slice whose end would close the user's quote moves into it
//! (`lift::sink_short_end`); paragraphs and headings in a code block's
//! middle are lines of its text, a heading a line of its own
//! (`code::textblocks_as_code_text`, #3679). A slice starting in a
//! defining node that does not line up with the heading the caret is in
//! goes after the heading's first half, closed (`range::starts_apart_from`),
//! and a range from a defining textblock's start into a later one is
//! deleted first and pasted at its start ([`fit_after_delete`]), still as
//! one step. A range that ends in a quote, list item or table cell its
//! start is not in keeps that container around the text after the range
//! ([`fit_far_end`], #3680), and one that starts in a container its end is
//! not in keeps the paste in it, the last paragraph out of a quote joining
//! the text after the range (#3705); a deletion into or out of a cell keeps
//! the cell's row ([`delete_far_end`], #3707). Where no such fit takes the
//! slice (one cut inside a table, open in its cells), a range that crosses
//! one cell's edge is deleted first too, and the slice pasted where it was
//! ([`fit_after_delete`], #3966).
//!
//! A slice cut with `Node::slice` can be open inside cells, where a read
//! paste never is. No text of it is lost: cells and rows have no place in
//! the cell the range starts in, which stays open, so their blocks go into
//! it one after the other (#3966). ProseMirror puts them in the row, which
//! then has more cells than the others. Nodes open at the slice's edges
//! that hold nothing are dropped ([`trim_empty_edges`]).
//!
//! Nothing here can produce an invalid document: the result is a step, and
//! applying it validates every node it rebuilds
//! ([`replace`](super::replace)).

use crate::model::{Fragment, Mark, Node, NodeType, Slice};
use crate::pos::{Pos, ResolvedPos};
use crate::schema::content_match::MatchState;
use crate::schema::data_attrs::same_markup_but_data;
use crate::transform::faults::check_node;
use crate::transform::step::Step;
use crate::transform::steps::{ReplaceAroundStep, ReplaceStep};

/// A fitted replacement: the step, and the position right after the content
/// it inserted (where a caret goes after a paste), in the document the step
/// produces.
pub(crate) struct Fit {
    pub step: Box<dyn Step>,
    pub end: usize,
}

thread_local! {
    /// Content-match steps taken by fits on this thread: the fitter's unit of
    /// work, counted so that a test can hold its growth to the size of the
    /// content without reading a clock.
    static MATCH_STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The number of content-match steps fits have taken on this thread. For
/// tests: a fit's cost is linear in what it places, and this is what says so.
#[doc(hidden)]
pub fn match_steps() -> u64 {
    MATCH_STEPS.with(std::cell::Cell::get)
}

/// The marks of `marks` that `typ` allows on its content.
fn allowed_marks(typ: &NodeType, marks: &[Mark]) -> Vec<Mark> {
    marks
        .iter()
        .filter(|m| typ.spec().marks.allows(m.type_name()))
        .cloned()
        .collect()
}

/// Whether `node`'s content is a whole valid content for its type.
fn content_valid(node: &Node) -> bool {
    // Noted on the node, for the step's own check of what it inserts. That one
    // asks of the marks too, so a mark it refuses says nothing about the content.
    if check_node(node).is_ok() {
        return true;
    }
    let names: Vec<&str> = node
        .content()
        .children()
        .iter()
        .map(Node::type_name)
        .collect();
    node.node_type().content_match().matches(&names)
}

/// Whether `node` and its first `levels - 1` first-descendants are valid as
/// they stand: what closing a node that was open at its start requires.
/// (A node cut at its very end is open and empty, and an empty list item is
/// not a list item. ProseMirror fills such a node; here it is not closed.)
fn start_closes(node: &Node, levels: usize) -> bool {
    let mut node = Some(node);
    for _ in 0..levels {
        let Some(n) = node else { break };
        if !content_valid(n) {
            return false;
        }
        node = n.content().children().first();
    }
    true
}

/// Whether every node of `slice` is valid, the nodes open at its edges
/// aside (their content is a part of a valid content, which the fit checks
/// where it closes or joins them).
pub(crate) fn slice_is_sound(slice: &Slice) -> bool {
    fn walk(nodes: &[Node], open_start: usize, open_end: usize) -> bool {
        let last = nodes.len().saturating_sub(1);
        nodes.iter().enumerate().all(|(i, node)| {
            let (s, e) = (
                if i == 0 { open_start } else { 0 },
                if i == last { open_end } else { 0 },
            );
            (s > 0 || e > 0 || content_valid(node))
                && walk(
                    node.content().children(),
                    s.saturating_sub(1),
                    e.saturating_sub(1),
                )
        })
    }
    walk(slice.content.children(), slice.open_start, slice.open_end)
}

/// The content `depth` first-children down.
fn content_at(fragment: &Fragment, depth: usize) -> Fragment {
    let mut fragment = fragment.clone();
    for _ in 0..depth {
        fragment = fragment.child(0).content().clone();
    }
    fragment
}

/// `fragment` without the first `count` children of the node `depth`
/// first-children down.
fn drop_from_fragment(fragment: &Fragment, depth: usize, count: usize) -> Fragment {
    if depth == 0 {
        return Fragment::from_children(fragment.children()[count..].to_vec());
    }
    let first = fragment.child(0);
    fragment.replace_child(
        0,
        first.copy_with_content(drop_from_fragment(first.content(), depth - 1, count)),
    )
}

/// `fragment` with `content` appended to the node `depth` last-children down.
fn add_to_fragment(fragment: &Fragment, depth: usize, content: &Fragment) -> Fragment {
    if depth == 0 {
        return fragment.append(content);
    }
    let last = fragment.child_count() - 1;
    let node = fragment.child(last);
    fragment.replace_child(
        last,
        node.copy_with_content(add_to_fragment(node.content(), depth - 1, content)),
    )
}

/// `slice` as the fit takes it over `from..to`: code unfolded into lines of
/// text, or text folded into lines of code, and the textblocks at its edges
/// lifted out of the wrappers that line up with nothing (`lift`).
pub(crate) fn prepare(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: Slice,
) -> Slice {
    let slice = code_lines_as_blocks(schema, doc, from, to, &slice).unwrap_or(slice);
    let slice = textblocks_as_code_text(schema, doc, from, to, &slice).unwrap_or(slice);
    let slice = lift_start_textblock(doc, from, &slice).unwrap_or(slice);
    let slice = sink_short_end(doc, from, to, &slice).unwrap_or(slice);
    lift_end_textblock(doc, from, to, &slice).unwrap_or(slice)
}

/// A range from the start of a [defining](crate::schema::NodeSpec::defining)
/// textblock (a heading) into a later textblock with text after it is
/// deleted first, and the slice then pasted at the heading's start, as
/// Chrome's `insertHTML` does (#3651): over `<h2>|abc</h2><p>c|d</p>`,
/// deleting leaves `<h2>d</h2>`, so `<p>1</p><p>2</p><p>3</p>` is
/// `<p>1</p><p>2</p><h2>3d</h2>` and `<p>1</p>` is `<h2>1d</h2>`. The fit
/// is still one step: the deletion and the paste's fit are found one after
/// the other, and the step replaces what the two changed, from before the
/// nodes it changed to after them, with what they made of it. Out of a table
/// cell it takes any textblock ([`deletes_first`] says when it is tried
/// first), and the deletion is the one that keeps the row's cells. Over a
/// range with one end in a cell the other is not in, `from` may be anywhere
/// in its textblock: it is what is left where [`fit_far_end`] has no place
/// for the slice, and the fits after it take cells out of the row (#3966).
/// `None` when either does not apply, or the deletion joins nothing to the
/// heading.
pub(crate) fn fit_after_delete(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Fit> {
    let (r_from, r_to) = (doc.resolve(Pos(from)).ok()?, doc.resolve(Pos(to)).ok()?);
    let (depth, block) = (r_from.depth(), r_from.parent());
    if depth == 0
        || !block.is_textblock()
        || r_to.depth() == 0
        || !r_to.parent().is_textblock()
        || r_to.start(r_to.depth()) == r_from.start(depth)
    {
        return None;
    }
    let text_after = r_to.parent_offset() < r_to.parent().content_size();
    let at_start = r_from.parent_offset() == 0;
    let (cell, into_cell) = (out_of_cell(&r_from, to), out_of_cell(&r_to, from));
    // Whether the range crosses one cell's edge: from one cell into another
    // is #1847's, but for a paste at the start of a textblock.
    let one_cell = cell != into_cell;
    let at_block_start = at_start && (cell || (block.node_type().spec().defining && text_after));
    if !one_cell && !at_block_start {
        return None;
    }
    let plain: Box<dyn Step> = Box::new(ReplaceStep::new(from, to, Slice::empty()));
    let delete = match plain.apply(doc) {
        Ok(_) => plain,
        // Out of a cell or into one, the deletion that keeps the row's cells.
        Err(_) if cell || into_cell => delete_far_end(schema, doc, from, to)?.step,
        Err(_) => fit_step(doc, from, to, &Slice::empty())?.step,
    };
    let deleted = applied(doc, delete.as_ref())?;
    // The heading is still there, holding what followed the range, or empty
    // before it (marked text a code block cannot take keeps its paragraph).
    let r = deleted.resolve(Pos(from)).ok()?;
    if r.depth() != depth
        || r.parent_offset() != r_from.parent_offset()
        || !same_markup_but_data(r.parent(), block)
    {
        return None;
    }
    // Whether code is lines of text is the range's to say, not the caret's
    // (which may be in a textblock the deletion left empty).
    let lines = cell.then(|| code_lines_as_blocks(schema, doc, from, to, slice));
    let slice = lines.flatten().unwrap_or_else(|| slice.clone());
    let mut slice = prepare(schema, &deleted, from, from, slice);
    // After a last rule the caret has no place in the cell, unless the text
    // after the range follows: an empty paragraph holds it (#3725).
    if cell && !text_after && far_end_slice::end_text(&slice.content).is_none() {
        let paragraph = schema.branch("paragraph", Fragment::empty()).ok()?;
        let (content, _) = far_end_slice::after_rule(&slice.content, paragraph)?;
        slice = Slice::new(content, slice.open_start, 0);
    }
    let found = range_candidates(&deleted, from, from, &slice)
        .into_iter()
        .find_map(|(a, b, candidate)| {
            let (found, joined) = fit_and_join(&deleted, a, b, &candidate)?;
            let done = applied(&deleted, found.step.as_ref())?;
            Some((found, joined, done))
        })?;
    let (found, joined, done) = found;
    let end = if cell {
        caret_in_cell(&done, found.end, &slice, text_after, joined)?
    } else {
        found.end
    };
    let step = one_step(doc, &done, delete.as_ref(), found.step.as_ref(), from, to)?;
    Some(Fit { step, end })
}

/// Where the caret goes after `slice` pasted at the start of a textblock in a
/// table cell, `end` being where its fit ends in `done`: the end of its last
/// textblock, an empty one included (#3957). The fit ends after the paste's
/// last block where nothing follows it (the next text there is another
/// cell's), and at the start of the text after the range where that did not
/// join the paste (`joined`; `<h3>1</h3>` before `<h2>d</h2>`), so typing
/// would go on in that text's block. After a paste that ends closed (a rule,
/// a table) the text after it is the place.
fn caret_in_cell(
    done: &Node,
    end: usize,
    slice: &Slice,
    text_after: bool,
    joined: bool,
) -> Option<usize> {
    let r = done.resolve(Pos(end)).ok()?;
    let after_last = if !r.parent().is_textblock() {
        end
    } else if !joined && r.parent_offset() == 0 && far_end_slice::ends_in_textblock(slice) {
        r.before(r.depth())?
    } else {
        return Some(end);
    };
    if text_after && slice.open_end == 0 {
        return Some(end);
    }
    let before = done.resolve(Pos(after_last)).ok()?.node_before();
    let text = before.and_then(|last| {
        let start = after_last - last.node_size();
        Some(start + far_end_slice::end_text(&Fragment::from_node(last))?)
    });
    Some(text.unwrap_or(end))
}

/// Whether [`fit_after_delete`] comes before [`fit_far_end`] for `slice`
/// over `from..to`: the range starts at the start of a textblock in a table
/// cell and ends outside that cell, and the far-end fit, which continues
/// that textblock with the paste's first block, would not give what the
/// paste gives outside a table. So for a heading or code block
/// (`<td><h2>[ab</h2></td>` … `<p>c]d</p>` + `<p>1</p><p>2</p>` is
/// `<p>1</p><h2>2d</h2>`, #3726), for a range that leaves the textblock empty
/// (a heading pasted there is that heading), and for a slice closed at its
/// start (a rule).
pub(crate) fn deletes_first(doc: &Node, from: usize, to: usize, slice: &Slice) -> bool {
    if from >= to {
        return false;
    }
    let (Ok(r_from), Ok(r_to)) = (doc.resolve(Pos(from)), doc.resolve(Pos(to))) else {
        return false;
    };
    let block = r_from.parent();
    r_from.parent_offset() == 0
        && block.is_textblock()
        && (block.node_type().spec().defining
            || slice.open_start == 0
            || r_to.parent_offset() == r_to.parent().content_size())
        && out_of_cell(&r_from, to)
}

/// Whether `from` is in a table cell that `to` is not in.
fn out_of_cell(from: &ResolvedPos, to: usize) -> bool {
    (from.shared_depth(Pos(to)) + 1..from.depth()).any(|d| from.node(d).node_type().is_isolating())
}

/// The one step that takes `doc` to `done`, which `first` then `second` took
/// it to, `first` having changed `from..to`: a replacement of the children
/// of the deepest node holding all they changed, from the first changed to
/// the last. Out of a table cell it starts inside the cell, so that the
/// rest of the table keeps its positions. `None` when that step does not
/// make `done` exactly.
fn one_step(
    doc: &Node,
    done: &Node,
    first: &dyn Step,
    second: &dyn Step,
    from: usize,
    to: usize,
) -> Option<Box<dyn Step>> {
    let map = second.get_map();
    let ranges = map.ranges();
    let (triples, _) = ranges.as_chunks::<3>();
    // What the second step changed, in the document between the two; its
    // start comes before `from`, where the two documents agree.
    let lo = triples.iter().map(|r| r[0]).min()?.min(from);
    let hi = triples.iter().map(|r| r[0] + r[1]).max()?;
    let hi = first.get_map().invert().map(hi, 1).max(to);
    let (r_lo, r_hi) = (doc.resolve(Pos(lo)).ok()?, doc.resolve(Pos(hi)).ok()?);
    let depth = r_lo.shared_depth(Pos(hi));
    let start = (depth + 1..=r_lo.depth())
        .rev()
        .find(|&d| r_lo.node(d).node_type().is_isolating())
        .unwrap_or(depth);
    let a = if r_lo.depth() > start {
        r_lo.before(start + 1)?
    } else {
        lo
    };
    let b = if r_hi.depth() > depth {
        r_hi.after(depth + 1)?
    } else {
        hi
    };
    let b_done = (b + done.content_size()).checked_sub(doc.content_size())?;
    let slice = done.slice(a, b_done).ok()?;
    let step: Box<dyn Step> = Box::new(ReplaceStep::new(a, b, slice));
    (applied(doc, step.as_ref())? == *done).then_some(step)
}

/// `doc` after `step`, when [`Transform::step`](crate::transform::Transform::step)
/// would take it (the depth limit included).
fn applied(doc: &Node, step: &dyn Step) -> Option<Node> {
    let new = step.apply(doc).ok()?;
    crate::transform::depth::check_step(doc, &new, &step.get_map()).ok()?;
    Some(new)
}

/// The step that fits `slice` into `from..to` of `doc`, when there is one.
/// Port of ProseMirror's `replaceStep`.
pub(crate) fn fit_step(doc: &Node, from: usize, to: usize, slice: &Slice) -> Option<Fit> {
    fit_and_join(doc, from, to, slice).map(|(fit, _)| fit)
}

/// [`fit_step`], and whether the text after the range joined the textblock
/// the content before it ends in. When it did not, it is in a block of its
/// own after the content, which the fit's end is at the start of.
fn fit_and_join(doc: &Node, from: usize, to: usize, slice: &Slice) -> Option<(Fit, bool)> {
    let r_from = doc.resolve(Pos(from)).ok()?;
    let r_to = doc.resolve(Pos(to)).ok()?;
    if fits_trivially(&r_from, &r_to, slice) {
        let fit = Fit {
            end: from + slice.size(),
            step: Box::new(ReplaceStep::new(from, to, slice.clone())),
        };
        return Some((fit, false));
    }
    Fitter::new(&r_from, &r_to, slice).fit()
}

/// A closed slice into one parent that takes it as it is.
fn fits_trivially(from: &ResolvedPos, to: &ResolvedPos, slice: &Slice) -> bool {
    if slice.open_start != 0
        || slice.open_end != 0
        || from.depth() != to.depth()
        || from.start(from.depth()) != to.start(to.depth())
    {
        return false;
    }
    let parent = from.parent();
    let children = parent.content().children();
    // What stays on each side; a text node the range cuts stays on both.
    let before = &children[..from.index_after(from.depth()).min(children.len())];
    let after = &children[to.index(to.depth()).min(children.len())..];
    let names: Vec<&str> = before
        .iter()
        .chain(slice.content.children())
        .chain(after)
        .map(Node::type_name)
        .collect();
    let marks = &parent.node_type().spec().marks;
    parent.node_type().content_match().matches(&names)
        && slice
            .content
            .children()
            .iter()
            .all(|n| n.marks().iter().all(|m| marks.allows(m.type_name())))
}

mod code;
mod far_end;
mod far_end_slice;
mod fitter;
mod lift;
mod range;
mod trim;

pub(crate) use code::{code_lines_as_blocks, textblocks_as_code_text};
pub(crate) use far_end::{delete_far_end, fit_far_end};
use fitter::Fitter;
pub(crate) use lift::{lift_end_textblock, lift_start_textblock, sink_short_end};
pub(crate) use range::range_candidates;
use trim::holds_nothing;
pub(crate) use trim::trim_empty_edges;

#[cfg(test)]
mod one_step_tests;

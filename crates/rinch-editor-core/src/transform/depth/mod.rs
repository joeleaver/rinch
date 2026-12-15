//! The depth bound on edits (#3484): no step nests a document more than
//! [`MAX_DEPTH`] containers deep.
//!
//! The readers keep a document within [`MAX_DEPTH`] (the HTML and Markdown
//! readers flatten what is deeper, #3435 and #3476), and
//! `Schema::node_from_doc` and the collaboration read refuse a deeper one
//! (#3475). Without a bound on edits, repeated *wrap in quote* or list *sink*
//! built a model 193 deep that saved and then did not load back, and that
//! poisoned every collaborating peer's read.
//!
//! The bound is kept where every change passes, [`Transform::step`]: after a
//! step applies, the content its [`StepMap`] says it changed is measured in the
//! new document, and the step is refused when that content goes past the
//! limit **and** deeper than what it replaced. The second half lets a document
//! already past the limit (one an app built by hand) still be edited, and made
//! shallower, without letting any edit deepen it. A refused step fails as a
//! schema-invalid one does, so a command that would deepen the document past
//! the limit cannot run (`can_run` is false) and a transaction holding such a
//! step is not built.
//!
//! **What is measured.** A container is a node that is neither text, a
//! textblock nor a leaf, as the readers and the load count it: a quote costs a
//! level, a list two (list and item), a table three (table, row, cell). For
//! each changed range of the new document the measure is the containers on the
//! path down to the range's shared ancestor, plus the deepest container chain
//! inside the children of that ancestor the range touches. Content a step does
//! not report as changed keeps its depth: the replace algorithm puts what
//! follows the replaced range back at the depth it was at, and what precedes it
//! stays in place. A [`ReplaceAroundStep`](super::ReplaceAroundStep)'s gap is
//! reported unchanged but moves under the new wrapper, which starts in a
//! changed range, so the wrapper's whole subtree, the gap included, is
//! measured. A custom [`Step`](super::Step) is bounded the same way as long as
//! its map covers every node it changes, which mapping already requires.
//!
//! Paste clamps instead of refusing: [`flatten`] fits a slice into the levels
//! left where it lands, the way the readers flatten.
//!
//! [`Transform::step`]: super::Transform::step

pub(crate) mod flatten;

use crate::model::Node;
use crate::pos::Pos;
use crate::serialize::MAX_DEPTH;
use crate::transform::step::StepError;
use crate::transform::step_map::StepMap;

/// Whether `node` costs a level of nesting: it is neither text, a textblock
/// nor a leaf.
pub(crate) fn is_container(node: &Node) -> bool {
    !node.is_text() && !node.is_textblock() && !node.is_leaf()
}

/// Refuse a step that took `old` to `new` with `map` if the content it changed
/// is nested past [`MAX_DEPTH`] and deeper than what it replaced.
pub(crate) fn check_step(old: &Node, new: &Node, map: &StepMap) -> Result<(), StepError> {
    let ranges = changed_ranges(map);
    // A range with nothing new in it deletes: what was around it keeps its
    // depth.
    let grown: Vec<Range> = ranges
        .iter()
        .filter(|r| r.new.1 > r.new.0)
        .map(|r| r.new)
        .collect();
    if grown.is_empty() {
        return Ok(());
    }
    let deep = range_depths(new, &grown);
    if deep.iter().all(|&d| d <= MAX_DEPTH) {
        return Ok(());
    }
    let olds: Vec<Range> = ranges
        .iter()
        .filter(|r| r.new.1 > r.new.0)
        .map(|r| r.old)
        .collect();
    let was = range_depths(old, &olds);
    if deep.iter().zip(&was).any(|(&d, &w)| d > MAX_DEPTH && d > w) {
        return Err(StepError::new(format!(
            "the change would nest the document more than {MAX_DEPTH} containers deep"
        )));
    }
    Ok(())
}

/// A range of positions, `from..to`.
type Range = (usize, usize);

/// One range a step changed, before and after it.
struct Changed {
    old: Range,
    new: Range,
}

/// The ranges `map` changes, in order.
fn changed_ranges(map: &StepMap) -> Vec<Changed> {
    let inverted = map.is_inverted();
    // How far the ranges so far moved a position: new minus old.
    let mut delta: isize = 0;
    let mut out = Vec::with_capacity(map.ranges().len() / 3);
    for &[start, a, b] in map.ranges().as_chunks::<3>().0 {
        // An inverted map's triples are the map it inverts: the start is in
        // the document after this map, and the sizes are swapped.
        let (old_size, new_size) = if inverted { (b, a) } else { (a, b) };
        let (old_from, new_from) = if inverted {
            (start.saturating_add_signed(-delta), start)
        } else {
            (start, start.saturating_add_signed(delta))
        };
        out.push(Changed {
            old: (old_from, old_from + old_size),
            new: (new_from, new_from + new_size),
        });
        delta += new_size as isize - old_size as isize;
    }
    out
}

/// How deep the content of `doc` in each of `ranges` (in order, disjoint)
/// nests. For a range, that is the containers on the path down to it, and
/// every node that **starts** inside it with its whole subtree: a node that
/// starts in a changed range is new or moved, and what it holds moved with
/// it. A node that only ends inside the range starts before it, so it was
/// there before the step; the range is measured inside it.
///
/// One walk serves every range, so a step with many (a table command's
/// [`BatchStep`](super::BatchStep)) costs the nodes it reaches, not a walk
/// from the root per range.
fn range_depths(doc: &Node, ranges: &[Range]) -> Vec<usize> {
    let mut out = vec![0; ranges.len()];
    let all: Vec<(Range, usize)> = ranges.iter().copied().zip(0..).collect();
    walk(doc, 0, 0, &all, &mut out);
    out
}

/// [`range_depths`] inside `node`, whose content starts at `start` and which
/// has `above` containers on the path down to its content (itself included).
/// Each range is `((from, to), index into out)`, and lies in its content.
fn walk(node: &Node, start: usize, above: usize, ranges: &[(Range, usize)], out: &mut [usize]) {
    for &(_, k) in ranges {
        out[k] = out[k].max(above);
    }
    if node.is_textblock() {
        // Its children are inline and cost nothing.
        return;
    }
    // The first range that does not end before the current child.
    let mut lo = 0;
    let mut pos = start;
    for child in node.content().iter() {
        while lo < ranges.len() && ranges[lo].0.1 <= pos && ranges[lo].0.0 < pos {
            lo += 1;
        }
        if lo == ranges.len() {
            break;
        }
        let end = pos + child.node_size();
        let mut inner = Vec::new();
        for &((from, to), k) in ranges[lo..].iter().take_while(|r| r.0.0 < end) {
            if from <= pos && pos < to {
                // It starts in the range: new or moved, with all it holds.
                out[k] = out[k].max(above + subtree_depth(child));
            } else if pos < from {
                // The range starts inside it: measure it there.
                inner.push(((from, to.min(end - 1)), k));
            }
        }
        if !inner.is_empty() {
            let own = usize::from(is_container(child));
            walk(child, pos + 1, above + own, &inner, out);
        }
        pos = end;
    }
}

/// The levels `node` and its deepest chain of container descendants cost:
/// 0 for a node that is no container. A loop over an explicit stack, as the
/// content may come from a step built by anyone, at any depth.
pub(crate) fn subtree_depth(node: &Node) -> usize {
    let mut deepest = 0;
    let mut stack = vec![(node, 1usize)];
    while let Some((node, level)) = stack.pop() {
        if !is_container(node) {
            continue;
        }
        deepest = deepest.max(level);
        stack.extend(node.content().iter().map(|child| (child, level + 1)));
    }
    deepest
}

/// The containers on the path from the root down to `pos`, the root not
/// counted: the levels already used where content is put at `pos`.
pub(crate) fn depth_at(doc: &Node, pos: usize) -> Option<usize> {
    let r = doc.resolve(Pos(pos)).ok()?;
    Some((1..=r.depth()).filter(|&d| is_container(r.node(d))).count())
}

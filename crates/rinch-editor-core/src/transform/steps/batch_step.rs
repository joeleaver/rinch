//! [`BatchStep`] — many disjoint replaces and attribute changes as one step.
//!
//! A table command edits every row it touches: a column insert puts a cell in
//! each row, a split fills each row the cell spanned. As one [`ReplaceStep`]
//! per row, each step rebuilt the table's row list, the transform kept the
//! document from before every step, and each position was mapped through every
//! step before it — quadratic in the rows, time and memory alike (#1200:
//! `addColumnBefore` on 16,000 rows took 6.4 s and 2.1 GB).
//!
//! A `BatchStep` is those edits as one step, stated in the coordinates of the
//! document it applies to. It rebuilds each node on the way to an edit once,
//! sharing every subtree no edit reaches, so its cost is the nodes it edits
//! plus their ancestors' child lists. Its [`StepMap`] has one range per
//! replace, which maps a position exactly as the equivalent sequence of
//! [`ReplaceStep`]s did: a caret in a row the step did not touch stays where
//! it was. ProseMirror has no such step (prosemirror-tables takes one step per
//! row); rinch's `Fragment` is a flat vector, not ProseMirror's, and pays the
//! row list per step where ProseMirror's copy is the same cost — the batch is
//! what keeps a table command linear here.
//!
//! **Semantics.** Replaces are disjoint ranges of the original document,
//! applied as if one by one from the last to the first, so no edit moves
//! another's positions; several inserts at one position land in the order
//! given. An attribute change names the node that starts at its position in the
//! original document (of two changes of one attribute of one node, the last
//! given wins); an insert at that position goes before the node, and a
//! replace may not cover it. Unlike a sequence of steps, the content of each
//! rebuilt node is checked once, on the result: an intermediate state a
//! sequence would have passed through is never built.
//!
//! [`ReplaceStep`]: super::ReplaceStep

use crate::Slice;
use crate::model::{AttrValue, Fragment, Node};
use crate::transform::faults::{Faults, Gate, PermittedStep};
use crate::transform::step::{Step, StepError};
use crate::transform::step_map::{Mapping, StepMap};
use crate::transform::steps::SetNodeAttrStep;
use std::any::Any;

mod tree;

use tree::{originals, rebuild};

/// One edit of a [`BatchStep`], in the coordinates of the document the step
/// applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchEdit {
    /// Replace `from..to` with `slice` (a [`ReplaceStep`](super::ReplaceStep)'s edit).
    Replace {
        /// Start of the replaced range.
        from: usize,
        /// End of the replaced range.
        to: usize,
        /// The content to put in its place.
        slice: Slice,
    },
    /// Set (`Some`) or remove (`None`) the attribute `attr` of the node that
    /// starts at `pos` (a [`SetNodeAttrStep`]'s edit).
    SetAttr {
        /// Position before the target node.
        pos: usize,
        /// The attribute name.
        attr: String,
        /// The new value, or `None` to remove the attribute.
        value: Option<AttrValue>,
    },
}

impl BatchEdit {
    /// Insert `content` (closed) at `pos`.
    pub fn insert(pos: usize, content: Fragment) -> BatchEdit {
        BatchEdit::replace(pos, pos, content)
    }

    /// Delete `from..to`.
    pub fn delete(from: usize, to: usize) -> BatchEdit {
        BatchEdit::Replace {
            from,
            to,
            slice: Slice::empty(),
        }
    }

    /// Replace `from..to` with the closed `content`.
    pub fn replace(from: usize, to: usize, content: Fragment) -> BatchEdit {
        BatchEdit::Replace {
            from,
            to,
            slice: Slice::from_fragment(content),
        }
    }

    /// Set the attribute `attr` of the node at `pos` to `value`.
    pub fn set_attr(pos: usize, attr: impl Into<String>, value: AttrValue) -> BatchEdit {
        BatchEdit::SetAttr {
            pos,
            attr: attr.into(),
            value: Some(value),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rep {
    from: usize,
    to: usize,
    slice: Slice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Attr {
    pos: usize,
    attr: String,
    value: Option<AttrValue>,
}

/// Disjoint replaces and attribute changes applied as one step (see the
/// module docs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchStep {
    /// Sorted by `(from, to)` and disjoint. Inserts at one point, and
    /// deletions that meet end to end, are merged into one range.
    reps: Vec<Rep>,
    /// Sorted by `pos`; none inside a replaced range.
    attrs: Vec<Attr>,
}

fn closed(slice: &Slice) -> bool {
    slice.open_start == 0 && slice.open_end == 0
}

/// Whether two replaces that meet end to end can be one range that maps every
/// position as the two did one at a time: inserts at one point, or deletions.
/// Any other pair that meets is refused. One step map with both ranges stops
/// at the first for their shared point, where one at a time can leave it
/// between them; and the inverse of such a pair need not apply as a batch
/// (an open slice restored first moves the point the other is restored at).
fn mergeable(a: &Rep, b: &Rep) -> bool {
    let inserts = a.from == a.to && b.from == b.to && closed(&a.slice) && closed(&b.slice);
    let deletions = a.slice.size() == 0 && b.slice.size() == 0;
    inserts || deletions
}

impl BatchStep {
    /// Build a step from `edits`, in any order (inserts at one position keep
    /// theirs). Inserts at one point become one range, and so do deletions
    /// that meet end to end; the step's [`StepMap`] then maps every position
    /// as the edits applied one at a time do. Fails when two replaces overlap
    /// or meet end to end otherwise, a replace's `from` is past its `to`, or an
    /// attribute change names a node a replace removes.
    pub fn new(edits: Vec<BatchEdit>) -> Result<BatchStep, StepError> {
        let mut reps = Vec::new();
        let mut attrs = Vec::new();
        for edit in edits {
            match edit {
                BatchEdit::Replace { from, to, slice } => {
                    if from > to {
                        return Err(StepError::new("batch replace ends before it starts"));
                    }
                    reps.push(Rep { from, to, slice });
                }
                BatchEdit::SetAttr { pos, attr, value } => attrs.push(Attr { pos, attr, value }),
            }
        }
        reps.sort_by_key(|r| (r.from, r.to));
        // Two changes of one attribute of one node: the last given wins, as
        // it does one step after the other. Keeping one makes the step mean
        // the same on both of `rebuild`'s paths (the splice applies changes
        // in order, `one_by_one` from the last).
        attrs.sort_by_key(|a| a.pos);
        attrs.reverse();
        let mut seen = std::collections::HashSet::new();
        attrs.retain(|a| seen.insert((a.pos, a.attr.clone())));
        attrs.reverse();
        let mut merged: Vec<Rep> = Vec::with_capacity(reps.len());
        for rep in reps {
            match merged.last_mut() {
                Some(last) if last.to > rep.from => {
                    return Err(StepError::new("batch replaces overlap"));
                }
                Some(last) if last.to == rep.from && !mergeable(last, &rep) => {
                    return Err(StepError::new("batch replaces meet end to end"));
                }
                Some(last) if last.to == rep.from => {
                    last.to = rep.to;
                    last.slice = Slice::new(last.slice.content.append(&rep.slice.content), 0, 0);
                }
                _ => merged.push(rep),
            }
        }
        for a in &attrs {
            // The last replace starting at or before `pos` is the only one
            // that can cover it: the ones before it end where it starts.
            let k = merged.partition_point(|r| r.from <= a.pos);
            if k > 0 && a.pos < merged[k - 1].to {
                return Err(StepError::new("batch attribute change on a replaced node"));
            }
        }
        Ok(BatchStep {
            reps: merged,
            attrs,
        })
    }

    /// The number of replaced ranges (after merging) and attribute changes.
    pub fn len(&self) -> usize {
        self.reps.len() + self.attrs.len()
    }

    /// The positions of the nodes whose attributes this step sets, in the
    /// document it applies to (#1937: a span set by an undo can make a table
    /// ragged without moving a position).
    pub(crate) fn attr_positions(&self) -> impl Iterator<Item = usize> + '_ {
        self.attrs.iter().map(|a| a.pos)
    }

    /// Whether the step changes nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// For the step [`Step::map`] makes of this one through `mapping`: which of
    /// its replaced ranges holds each of this step's slices, and at what offset
    /// in that range's new content, in order (`None`: it was dropped). The
    /// history mirrors the mapped step's map with this one's by it (#1940): the
    /// ranges are the step map's.
    pub(crate) fn mapped_range_index(&self, mapping: &Mapping) -> Vec<Option<(usize, usize)>> {
        self.map_reps(mapping).1
    }

    /// The replaces as [`Step::map`] maps them, and where each of this step's
    /// went ([`BatchStep::mapped_range_index`]).
    fn map_reps(&self, mapping: &Mapping) -> (Vec<Rep>, Vec<Option<(usize, usize)>>) {
        let mut reps: Vec<Rep> = Vec::with_capacity(self.reps.len());
        let mut kept: Vec<Option<(usize, usize)>> = Vec::with_capacity(self.reps.len());
        for rep in &self.reps {
            let from = mapping.map_result(rep.from, 1);
            let to = mapping.map_result(rep.to, -1);
            if from.deleted_across() && to.deleted_across() {
                kept.push(None);
                continue;
            }
            let rep = Rep {
                from: from.pos,
                to: from.pos.max(to.pos),
                slice: rep.slice.clone(),
            };
            // Mapping is monotonic, so a kept replace can meet the one
            // before it but never overlap it.
            let n = reps.len();
            match reps.last_mut() {
                Some(last) if last.to == rep.from => {
                    let merge =
                        mergeable(last, &rep) || (closed(&last.slice) && closed(&rep.slice));
                    if merge {
                        // Its content follows the range's so far.
                        kept.push(Some((n - 1, last.slice.size())));
                        last.to = rep.to;
                        last.slice =
                            Slice::new(last.slice.content.append(&rep.slice.content), 0, 0);
                    } else {
                        kept.push(None);
                    }
                }
                _ => {
                    kept.push(Some((reps.len(), 0)));
                    reps.push(rep);
                }
            }
        }
        (reps, kept)
    }
}

impl BatchStep {
    fn all_indices(&self) -> (Vec<usize>, Vec<usize>) {
        (
            (0..self.reps.len()).collect(),
            (0..self.attrs.len()).collect(),
        )
    }

    /// [`Step::apply`], the result allowed to have `owed` wrong with it.
    pub(crate) fn apply_owing(&self, doc: &Node, owed: &Faults) -> Result<Node, StepError> {
        let (rep_ix, attr_ix) = self.all_indices();
        let mut gate = Gate::default();
        let (reps, attrs) = (&self.reps, &self.attrs);
        let new = rebuild(doc, 0, reps, &rep_ix, attrs, &attr_ix, &mut gate)?;
        for rep in reps {
            gate.insert(&rep.slice);
        }
        gate.pass(doc, new, owed)
    }
}

impl Step for BatchStep {
    fn apply(&self, doc: &Node) -> Result<Node, StepError> {
        self.apply_owing(doc, &Faults::default())
    }

    fn get_map(&self) -> StepMap {
        let mut ranges = Vec::with_capacity(self.reps.len() * 3);
        for rep in &self.reps {
            ranges.extend([rep.from, rep.to - rep.from, rep.slice.size()]);
        }
        StepMap::new(ranges)
    }

    fn invert(&self, doc: &Node) -> Box<dyn Step> {
        let (rep_ix, attr_ix) = self.all_indices();
        let mut slices = vec![None; self.reps.len()];
        let mut owed = Faults::default();
        let mut priors = vec![None; self.attrs.len()];
        originals(
            doc,
            0,
            &self.reps,
            &rep_ix,
            &self.attrs,
            &attr_ix,
            &mut slices,
            &mut priors,
            &mut owed,
        )
        .expect("invert: the step must be valid in the pre-step document");
        let mut edits = Vec::with_capacity(self.len());
        // `delta`: how far the replaces before a position moved it.
        let mut delta: isize = 0;
        let mut r = 0;
        for (a, attr) in self.attrs.iter().enumerate() {
            while r < self.reps.len() && self.reps[r].to <= attr.pos {
                let rep = &self.reps[r];
                edits.push(inverse_rep(rep, slices[r].take(), delta));
                delta += rep.slice.size() as isize - (rep.to - rep.from) as isize;
                r += 1;
            }
            edits.push(BatchEdit::SetAttr {
                pos: (attr.pos as isize + delta) as usize,
                attr: attr.attr.clone(),
                value: priors[a].take(),
            });
        }
        while r < self.reps.len() {
            let rep = &self.reps[r];
            edits.push(inverse_rep(rep, slices[r].take(), delta));
            delta += rep.slice.size() as isize - (rep.to - rep.from) as isize;
            r += 1;
        }
        let inverse = BatchStep::new(edits).expect("invert: the inverse edits are disjoint");
        PermittedStep::wrap(Box::new(inverse), owed)
    }

    /// Each replaced range mapped as one [`ReplaceStep`](super::ReplaceStep) of it would be, and
    /// each attribute change as a [`SetNodeAttrStep`], dropping what those
    /// would drop. A range is what [`BatchStep::new`] made of the edits:
    /// inserts at one point, and deletions that meet, are one range, so a
    /// concurrent insert between two such deletions is deleted with them where
    /// two separate deletions would keep it. Two kept ranges the mapping brings
    /// to meet end to end (it deleted what lay between them) are merged when
    /// `mergeable`, folded into one replace of both ranges by both slices
    /// when both slices are closed — the document the two make in turn — and
    /// otherwise (an open slice) the later one is dropped and **its content is
    /// lost**, where separate steps would apply it. An attribute change on a
    /// node a kept range covers after mapping is dropped too; a separate step
    /// would have set it before the replace removed or kept the node.
    fn map(&self, mapping: &Mapping) -> Option<Box<dyn Step>> {
        let (reps, _) = self.map_reps(mapping);
        let ranges: Vec<(usize, usize)> = reps.iter().map(|r| (r.from, r.to)).collect();
        let mut edits: Vec<BatchEdit> = reps
            .into_iter()
            .map(|r| BatchEdit::Replace {
                from: r.from,
                to: r.to,
                slice: r.slice,
            })
            .collect();
        for attr in &self.attrs {
            let pos = mapping.map_result(attr.pos, 1);
            if pos.deleted_after() {
                continue;
            }
            // `BatchStep::new`'s rule: the last range starting at or before
            // the node is the only one that can cover it. Reached when one
            // step map has adjacent ranges: the position ends one range, the
            // next deletes what follows it, and the result reports no
            // deletion after it (`tests/it/batch_step_map.rs`,
            // `attr_guard_is_reachable`). Without it `new` refuses the step.
            let k = ranges.partition_point(|&(f, _)| f <= pos.pos);
            if k > 0 && pos.pos < ranges[k - 1].1 {
                continue;
            }
            edits.push(BatchEdit::SetAttr {
                pos: pos.pos,
                attr: attr.attr.clone(),
                value: attr.value.clone(),
            });
        }
        if edits.is_empty() {
            return None;
        }
        BatchStep::new(edits)
            .ok()
            .map(|s| Box::new(s) as Box<dyn Step>)
    }

    fn clone_box(&self) -> Box<dyn Step> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn inverse_rep(rep: &Rep, recovered: Option<Slice>, delta: isize) -> BatchEdit {
    let from = (rep.from as isize + delta) as usize;
    BatchEdit::Replace {
        from,
        to: from + rep.slice.size(),
        slice: recovered.expect("invert: every replace was located"),
    }
}

#[cfg(test)]
#[path = "batch_step_tests.rs"]
mod tests;

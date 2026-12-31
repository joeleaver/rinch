//! The tree walk behind [`BatchStep`](super::BatchStep): sorting a node's
//! edits into its children, rebuilding the nodes on the way to an edit, and
//! reading what each edit finds before the step (for its inverse).

use super::{Attr, Rep, SetNodeAttrStep, closed};
use crate::Slice;
use crate::model::{AttrValue, Fragment, Node};
use crate::transform::faults::{Faults, Gate};
use crate::transform::replace::replace_in;
use crate::transform::step::{Step, StepError};

/// Where each edit of one node's content goes: into one of its children, or
/// onto the node itself.
struct Parts {
    /// Replaces whose range is not inside one child's content.
    level: Vec<usize>,
    /// `(child index, attr index)`: attribute changes on a child.
    level_attrs: Vec<(usize, usize)>,
    /// `(child index, child content offset, replaces, attrs)`, by child.
    groups: Vec<(usize, usize, Vec<usize>, Vec<usize>)>,
    /// Every level replace starts and ends between children and carries a
    /// closed slice of non-text nodes, so the node's children can be spliced
    /// in one pass.
    splice: bool,
}

fn can_hold(child: &Node) -> bool {
    !child.is_text() && !child.is_leaf()
}

/// Sort the edits `reps`/`attrs` (indices into the step's lists, positions
/// absolute) of `node`, whose content starts at `offset`.
fn partition(
    node: &Node,
    offset: usize,
    reps: &[Rep],
    rep_ix: &[usize],
    attrs: &[Attr],
    attr_ix: &[usize],
) -> Result<Parts, StepError> {
    let children = node.content().children();
    let n = children.len();
    let end = offset + node.content().size();
    let mut parts = Parts {
        level: Vec::new(),
        level_attrs: Vec::new(),
        groups: Vec::new(),
        splice: !node.is_textblock(),
    };
    let group_for =
        |groups: &mut Vec<(usize, usize, Vec<usize>, Vec<usize>)>, i: usize, cs: usize| {
            if groups.last().map(|g| g.0) != Some(i) {
                groups.push((i, cs + 1, Vec::new(), Vec::new()));
            }
            groups.len() - 1
        };
    // Is `pos` between two children (or at either end)? `i`/`cs` walk forward.
    let boundary = |mut i: usize, mut cs: usize, pos: usize| -> bool {
        while i < n && cs + children[i].node_size() <= pos {
            cs += children[i].node_size();
            i += 1;
        }
        pos == cs || (i == n && pos == end)
    };

    // Replaces and attrs are merged by position so each walk moves forward.
    let (mut i, mut cs) = (0usize, offset);
    let (mut ri, mut ai) = (0usize, 0usize);
    loop {
        let rep_pos = rep_ix.get(ri).map(|&k| reps[k].from);
        let attr_pos = attr_ix.get(ai).map(|&k| attrs[k].pos);
        let (pos, is_rep) = match (rep_pos, attr_pos) {
            (None, None) => break,
            (Some(r), Some(a)) => {
                if r <= a {
                    (r, true)
                } else {
                    (a, false)
                }
            }
            (Some(r), None) => (r, true),
            (None, Some(a)) => (a, false),
        };
        if pos < offset || pos > end {
            return Err(StepError::new("batch edit outside the document"));
        }
        while i < n && cs + children[i].node_size() <= pos {
            cs += children[i].node_size();
            i += 1;
        }
        if is_rep {
            let k = rep_ix[ri];
            ri += 1;
            let rep = &reps[k];
            if rep.to > end {
                return Err(StepError::new("batch edit outside the document"));
            }
            // A closed slice rebuilds no node above the one holding its
            // ends; an open one can split the child itself, so it is the
            // level's (and makes the level go one edit at a time).
            let inside = i < n
                && can_hold(&children[i])
                && closed(&rep.slice)
                && rep.from > cs
                && rep.to < cs + children[i].node_size();
            if inside {
                let g = group_for(&mut parts.groups, i, cs);
                parts.groups[g].2.push(k);
            } else {
                parts.level.push(k);
                let clean = closed(&rep.slice)
                    && !rep.slice.content.children().iter().any(Node::is_text)
                    && pos == cs
                    && boundary(i, cs, rep.to);
                parts.splice &= clean;
            }
        } else {
            let k = attr_ix[ai];
            ai += 1;
            if i == n {
                return Err(StepError::new("no node at attr step position"));
            }
            if pos == cs {
                if children[i].is_text() {
                    return Err(StepError::new("cannot set attributes on a text node"));
                }
                parts.level_attrs.push((i, k));
            } else if can_hold(&children[i]) && pos < cs + children[i].node_size() - 1 {
                let g = group_for(&mut parts.groups, i, cs);
                parts.groups[g].3.push(k);
            } else if children[i].is_text() {
                return Err(StepError::new("cannot set attributes on a text node"));
            } else {
                return Err(StepError::new("no node at attr step position"));
            }
        }
    }
    Ok(parts)
}

/// `attr` applied to `node` (not a text node).
fn with_attr(node: &Node, attr: &Attr) -> Node {
    let attrs = match &attr.value {
        Some(v) => node.attrs().with(attr.attr.clone(), v.clone()),
        None => node.attrs().without(&attr.attr),
    };
    node.with_attrs(attrs)
}

/// `node` (content at `offset`) with the edits `rep_ix`/`attr_ix` applied, each
/// node rebuilt on the way noted in `gate`, which decides.
#[allow(clippy::too_many_arguments)]
pub(super) fn rebuild(
    node: &Node,
    offset: usize,
    reps: &[Rep],
    rep_ix: &[usize],
    attrs: &[Attr],
    attr_ix: &[usize],
    gate: &mut Gate,
) -> Result<Node, StepError> {
    if rep_ix.is_empty() && attr_ix.is_empty() {
        return Ok(node.clone());
    }
    let parts = partition(node, offset, reps, rep_ix, attrs, attr_ix)?;
    if !parts.splice {
        return one_by_one(node, offset, reps, rep_ix, attrs, attr_ix, gate);
    }
    let children = node.content().children();
    let n = children.len();
    let mut out: Vec<Node> = Vec::with_capacity(n);
    let (mut i, mut pos) = (0usize, offset);
    let (mut li, mut gi, mut ai) = (0usize, 0usize, 0usize);
    loop {
        while li < parts.level.len() && reps[parts.level[li]].from == pos {
            let rep = &reps[parts.level[li]];
            li += 1;
            out.extend(rep.slice.content.children().iter().cloned());
            while pos < rep.to {
                pos += children[i].node_size();
                i += 1;
            }
        }
        if i == n {
            break;
        }
        let mut child = children[i].clone();
        if gi < parts.groups.len() && parts.groups[gi].0 == i {
            let (_, child_offset, g_reps, g_attrs) = &parts.groups[gi];
            child = rebuild(&child, *child_offset, reps, g_reps, attrs, g_attrs, gate)?;
            gi += 1;
        }
        while ai < parts.level_attrs.len() && parts.level_attrs[ai].0 == i {
            child = with_attr(&child, &attrs[parts.level_attrs[ai].1]);
            ai += 1;
        }
        out.push(child);
        pos += children[i].node_size();
        i += 1;
    }
    Ok(gate.close(node, Fragment::from_children(out)))
}

/// The edits applied to `node` one at a time, from the last position to the
/// first, as the equivalent [`ReplaceStep`]s and [`SetNodeAttrStep`]s would be
/// (an attribute change before an insert at its own position, so it names the
/// original node). `gate` looks at each node rebuilt on the way, as those steps
/// do. For a node whose children cannot simply be spliced: a
/// textblock, or a replace that cuts into a child or carries an open slice.
///
/// [`ReplaceStep`]: crate::transform::steps::ReplaceStep
fn one_by_one(
    node: &Node,
    offset: usize,
    reps: &[Rep],
    rep_ix: &[usize],
    attrs: &[Attr],
    attr_ix: &[usize],
    gate: &mut Gate,
) -> Result<Node, StepError> {
    // `rep_ix`/`attr_ix` hold every edit inside `node`, deepest ones
    // included, in position order.
    let (all_reps, all_attrs) = (rep_ix, attr_ix);
    let mut doc = node.clone();
    let (mut r, mut a) = (all_reps.len(), all_attrs.len());
    while r > 0 || a > 0 {
        let take_attr =
            a > 0 && (r == 0 || attrs[all_attrs[a - 1]].pos >= reps[all_reps[r - 1]].from);
        if take_attr {
            a -= 1;
            let attr = &attrs[all_attrs[a]];
            let step = SetNodeAttrStep {
                pos: attr.pos - offset,
                attr: attr.attr.clone(),
                value: attr.value.clone(),
            };
            doc = step.apply(&doc)?;
        } else {
            r -= 1;
            let rep = &reps[all_reps[r]];
            doc = replace_in(&doc, rep.from - offset, rep.to - offset, &rep.slice, gate)?;
        }
    }
    Ok(doc)
}

/// What each edit finds in the document before the step: the content each
/// replace removes, and each attribute's prior value. What is wrong with the
/// nodes the replaces rebuild or take away goes to `owed`, for the inverse.
#[allow(clippy::too_many_arguments)]
pub(super) fn originals(
    node: &Node,
    offset: usize,
    reps: &[Rep],
    rep_ix: &[usize],
    attrs: &[Attr],
    attr_ix: &[usize],
    slices: &mut [Option<Slice>],
    priors: &mut [Option<AttrValue>],
    owed: &mut Faults,
) -> Result<(), StepError> {
    if rep_ix.is_empty() && attr_ix.is_empty() {
        return Ok(());
    }
    let parts = partition(node, offset, reps, rep_ix, attrs, attr_ix)?;
    if !parts.level.is_empty() {
        owed.add_node(node);
    }
    for &k in &parts.level {
        let rep = &reps[k];
        let slice = node
            .slice(rep.from - offset, rep.to - offset)
            .map_err(|e| StepError::new(e.to_string()))?;
        let (from, to) = (rep.from - offset, rep.to - offset);
        owed.add_touched_below(node, from, to, &slice, rep.slice.open_start);
        slices[k] = Some(slice);
    }
    for &(i, k) in &parts.level_attrs {
        priors[k] = node.child(i).attrs().get(&attrs[k].attr).cloned();
    }
    for (i, child_offset, g_reps, g_attrs) in &parts.groups {
        originals(
            node.child(*i),
            *child_offset,
            reps,
            g_reps,
            attrs,
            g_attrs,
            slices,
            priors,
            owed,
        )?;
    }
    Ok(())
}

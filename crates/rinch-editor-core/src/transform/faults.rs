//! What a step may leave behind: the schema gate of every replace (#3988).
//!
//! **A step never makes content worse than it was.** In a document whose nodes
//! are all valid that is the plain rule: a step whose result holds anything the
//! schema forbids is refused, in the nodes it rebuilds and inside the nodes it
//! inserts. ProseMirror's `replace` checks the rebuilt nodes only, and leaves
//! the inserted ones to `Node.check()`, which nothing calls by itself.
//!
//! A stored document can hold a forbidden node already (a paragraph right
//! in a list, a list item in no list). ProseMirror refuses every step that
//! rebuilds its parent, so nothing beside it can be edited. Here such a step is
//! counted: each thing wrong with the nodes it changed, by kind ([`Fault`]),
//! before and after. It is refused only if some kind became more. The count is
//! made only when the plain check failed, and only over what the step changed.
//!
//! Undo has to put a forbidden node back where a step took it from, so the
//! inverse of a step that touched one is a [`PermittedStep`], which carries what
//! was wrong there.
//!
//! **All of this is for local steps.** What another peer did to a shared document
//! has happened: a [`PeerStep`] takes the shared document as it is and asks
//! nothing of the schema, since a refusal here would leave this peer with another
//! document than all the others, for good.

use std::any::Any;
use std::collections::BTreeMap;

use crate::Slice;
use crate::model::{Fragment, Node, NodeType};
use crate::pos::Pos;
use crate::transform::replace::replace_unchecked;
use crate::transform::step::{Step, StepError};
use crate::transform::step_map::{Mapping, StepMap};
use crate::transform::steps::{BatchStep, ReplaceAroundStep, ReplaceStep};

/// One kind of thing wrong with a node's content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fault {
    /// Children of this type, which the node takes nowhere, counted in runs and
    /// one by one ([`Count`]).
    Child(Box<str>),
    /// A mark of this type on a child.
    Mark(Box<str>),
    /// The children it does take are too few, too many or in the wrong order.
    Order,
    /// There are no children, and the node needs one. Apart from `Order`, which a
    /// list of nothing but forbidden children has already: taking the last of
    /// them away is worse. An empty list has no place for a caret, and a shared
    /// document cannot hold one.
    Empty,
}

/// How often a [`Fault`] occurs. Forbidden children are counted both ways, and
/// are more only if both numbers are: Enter in a paragraph that stands in a list
/// makes two of it in one run (a mark cuts a text), and lifting the middle one of
/// three out makes two runs of the two that are left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Count {
    runs: usize,
    nodes: usize,
}

/// How often each [`Fault`] occurs, by the type of the node it is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Faults(BTreeMap<(Box<str>, Fault), Count>);

/// The first thing wrong with `children` as the content of a `typ`.
fn check(typ: &NodeType, children: &[Node]) -> Result<(), StepError> {
    if !typ
        .content_match()
        .matches_iter(children.iter().map(Node::type_name))
    {
        let names: Vec<&str> = children.iter().map(Node::type_name).collect();
        return Err(StepError::new(format!(
            "invalid content for <{}>: {names:?}",
            typ.name(),
        )));
    }
    let allowed = &typ.spec().marks;
    for mark in children.iter().flat_map(Node::marks) {
        if !allowed.allows(mark.type_name()) {
            return Err(StepError::new(format!(
                "mark <{}> not allowed in <{}>",
                mark.type_name(),
                typ.name()
            )));
        }
    }
    Ok(())
}

/// [`check`] of `node`'s own child list, made once per node: a paste looks at
/// what the fit found valid again, and an undo at what the paste checked.
pub(crate) fn check_node(node: &Node) -> Result<(), StepError> {
    if node.is_checked() {
        return Ok(());
    }
    let children = node.content().children();
    // A leaf with nothing in it, a text node for one, has nothing to be wrong.
    if !(children.is_empty() && node.is_leaf()) {
        check(node.node_type(), children)?;
        node.set_checked();
    }
    Ok(())
}

/// Visit every node of `slice`, at any depth, that is whole in it: not the ones
/// open at its edges, which a replace rebuilds. A loop, not a recursion: how
/// deep a step may nest is checked after it is applied.
fn each_closed<'a>(slice: &'a Slice, mut visit: impl FnMut(&'a Node)) {
    let mut stack = vec![(slice.content.children(), slice.open_start, slice.open_end)];
    while let Some((nodes, open_start, open_end)) = stack.pop() {
        let last = nodes.len().saturating_sub(1);
        for (i, node) in nodes.iter().enumerate() {
            let start = if i == 0 { open_start } else { 0 };
            let end = if i == last { open_end } else { 0 };
            if start == 0 && end == 0 {
                visit(node);
            }
            if node.child_count() > 0 {
                let inside = node.content().children();
                stack.push((inside, start.saturating_sub(1), end.saturating_sub(1)));
            }
        }
    }
}

impl Faults {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn add(&mut self, parent: &NodeType, fault: Fault) {
        self.add_child(parent, fault, true);
    }

    /// [`add`](Self::add), for a child that starts a run of its kind or goes on
    /// with one.
    fn add_child(&mut self, parent: &NodeType, fault: Fault, starts: bool) {
        let count = self.0.entry((parent.name().into(), fault)).or_default();
        count.runs += usize::from(starts);
        count.nodes += 1;
    }

    /// Count what is wrong with `node`'s own child list.
    pub(crate) fn add_node(&mut self, node: &Node) {
        if check_node(node).is_ok() {
            return;
        }
        let (typ, children) = (node.node_type(), node.content().children());
        let content = typ.content_match();
        let mut last = None;
        for child in children {
            let name = child.type_name();
            if !content.accepts(name) {
                self.add_child(typ, Fault::Child(name.into()), last != Some(name));
            }
            last = Some(name);
            for mark in child.marks() {
                if !typ.spec().marks.allows(mark.type_name()) {
                    self.add(typ, Fault::Mark(mark.type_name().into()));
                }
            }
        }
        let taken = children
            .iter()
            .map(Node::type_name)
            .filter(|name| content.accepts(name));
        if !content.matches_iter(taken) {
            self.add(typ, Fault::Order);
            if children.is_empty() {
                self.add(typ, Fault::Empty);
            }
        }
    }

    fn add_all(&mut self, nodes: &[Node]) {
        let slice = Slice::from_fragment(Fragment::from_children(nodes.to_vec()));
        self.add_inside(&slice);
    }

    /// Count what is wrong inside the nodes that are whole in `slice`.
    fn add_inside(&mut self, slice: &Slice) {
        each_closed(slice, |node| self.add_node(node));
    }

    /// Count what is wrong with the nodes a replace of `from..to` in `doc`
    /// takes away or rebuilds; `removed` is what is there, and `open_start` how far
    /// the slice that replaces it is open: it splits that many nodes around `from`.
    pub(crate) fn add_touched(
        &mut self,
        doc: &Node,
        from: usize,
        to: usize,
        removed: &Slice,
        open_start: usize,
    ) {
        self.add_from_depth(0, doc, from, to, removed, open_start);
    }

    /// [`add_touched`](Self::add_touched) without `doc` itself.
    pub(crate) fn add_touched_below(
        &mut self,
        doc: &Node,
        from: usize,
        to: usize,
        removed: &Slice,
        open_start: usize,
    ) {
        self.add_from_depth(1, doc, from, to, removed, open_start);
    }

    fn add_from_depth(
        &mut self,
        top: usize,
        doc: &Node,
        from: usize,
        to: usize,
        removed: &Slice,
        open_start: usize,
    ) {
        if let Ok(start) = doc.resolve(Pos(from)) {
            let shared = start.shared_depth(Pos(to));
            let split = start.depth().saturating_sub(open_start);
            for depth in split.min(shared).max(top)..=shared {
                self.add_node(start.node(depth));
            }
        }
        self.add_inside(removed);
        if removed.open_start == 0 && removed.open_end == 0 {
            return;
        }
        for (pos, other) in [(from, to), (to, from)] {
            if let Ok(at) = doc.resolve(Pos(pos)) {
                for depth in at.shared_depth(Pos(other)) + 1..=at.depth() {
                    self.add_node(at.node(depth));
                }
            }
        }
    }

    /// The faults of `old` and of `new`, without those of the parts they share.
    fn of_change(old: &Node, new: &Node) -> (Faults, Faults) {
        let (mut before, mut after) = (Faults::default(), Faults::default());
        let (mut old, mut new) = (old, new);
        while !old.same_ref(new) {
            before.add_node(old);
            after.add_node(new);
            let (mut a, mut b) = (old.content().children(), new.content().children());
            while let ([x, rest_a @ ..], [y, rest_b @ ..]) = (a, b)
                && x.same_ref(y)
            {
                (a, b) = (rest_a, rest_b);
            }
            while let ([rest_a @ .., x], [rest_b @ .., y]) = (a, b)
                && x.same_ref(y)
            {
                (a, b) = (rest_a, rest_b);
            }
            if let ([x], [y]) = (a, b) {
                (old, new) = (x, y);
                continue;
            }
            before.add_all(a);
            after.add_all(b);
            break;
        }
        (before, after)
    }

    /// Whether some fault occurs more often here than in `before` and `owed`.
    fn exceed(&self, before: &Faults, owed: &Faults) -> bool {
        self.0.iter().any(|(key, count)| {
            let of = |faults: &Faults| faults.0.get(key).copied().unwrap_or_default();
            let (before, owed) = (of(before), of(owed));
            count.runs > before.runs + owed.runs && count.nodes > before.nodes + owed.nodes
        })
    }
}

/// The check of one step: takes every node as it is rebuilt, and decides once
/// the whole result is there ([`Gate::pass`]).
#[derive(Default)]
pub(crate) struct Gate {
    /// The first thing the schema forbids.
    refusal: Option<StepError>,
}

impl Gate {
    /// `node` rebuilt with `content`.
    pub(crate) fn close(&mut self, node: &Node, content: Fragment) -> Node {
        let new = node.copy_with_content(content);
        if self.refusal.is_none() {
            self.refusal = check_node(&new).err();
        }
        new
    }

    /// Look inside the nodes a step inserts with `slice`.
    pub(crate) fn insert(&mut self, slice: &Slice) {
        each_closed(slice, |node| {
            if self.refusal.is_none() {
                self.refusal = check_node(node).err();
            }
        });
    }

    /// `new`, if the step that made it of `old` left nothing worse than it was,
    /// `owed` aside.
    pub(crate) fn pass(self, old: &Node, new: Node, owed: &Faults) -> Result<Node, StepError> {
        if let Some(refusal) = self.refusal {
            let (before, after) = Faults::of_change(old, &new);
            if after.exceed(&before, owed) {
                return Err(refusal);
            }
        }
        Ok(new)
    }
}

/// A replace that may leave the faults it carries, on top of what is wrong
/// where it applies: the inverse of a step that took them away. It reads as the
/// step inside it ([`Step::as_any`]).
#[derive(Clone, Debug)]
pub(crate) struct PermittedStep {
    step: Box<dyn Step>,
    owed: Faults,
}

impl PermittedStep {
    /// `step`, allowed to leave `owed`; `step` itself when that is nothing.
    pub(crate) fn wrap(step: Box<dyn Step>, owed: Faults) -> Box<dyn Step> {
        if owed.is_empty() {
            return step;
        }
        Box::new(PermittedStep { step, owed })
    }
}

impl Step for PermittedStep {
    fn apply(&self, doc: &Node) -> Result<Node, StepError> {
        let step = self.step.as_any();
        if let Some(step) = step.downcast_ref::<ReplaceStep>() {
            step.apply_owing(doc, &self.owed)
        } else if let Some(step) = step.downcast_ref::<ReplaceAroundStep>() {
            step.apply_owing(doc, &self.owed)
        } else if let Some(step) = step.downcast_ref::<BatchStep>() {
            step.apply_owing(doc, &self.owed)
        } else {
            self.step.apply(doc)
        }
    }

    fn get_map(&self) -> StepMap {
        self.step.get_map()
    }

    fn invert(&self, doc: &Node) -> Box<dyn Step> {
        self.step.invert(doc)
    }

    fn map(&self, mapping: &Mapping) -> Option<Box<dyn Step>> {
        let step = self.step.map(mapping)?;
        Some(PermittedStep::wrap(step, self.owed.clone()))
    }

    fn clone_box(&self) -> Box<dyn Step> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self.step.as_any()
    }
}

/// A peer's change to a shared document: the replace it carries, applied without a
/// look at the schema (the module's last rule). Only a range that is not in the
/// document can fail. It reads as that replace ([`Step::as_any`]).
#[derive(Clone, Debug)]
pub(crate) struct PeerStep(pub(crate) ReplaceStep);

impl Step for PeerStep {
    fn apply(&self, doc: &Node) -> Result<Node, StepError> {
        replace_unchecked(doc, self.0.from, self.0.to, &self.0.slice)
    }

    fn get_map(&self) -> StepMap {
        self.0.get_map()
    }

    fn invert(&self, doc: &Node) -> Box<dyn Step> {
        self.0.invert(doc)
    }

    fn map(&self, mapping: &Mapping) -> Option<Box<dyn Step>> {
        let step = self.0.map(mapping)?;
        let step = step.as_any().downcast_ref::<ReplaceStep>()?.clone();
        Some(Box::new(PeerStep(step)))
    }

    fn clone_box(&self) -> Box<dyn Step> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        &self.0
    }
}

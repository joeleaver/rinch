//! [`LayoutBoxes`], the side table of rinch's layout tree: one entry a box,
//! holding its layout parent, its layout children, its node context and
//! what layout leaves on it ([`BoxLayoutState`]: the cache and the
//! unrounded layout).
//!
//! Its edits are Taffy's own (`TaffyTree::add_child`, `set_children`, …
//! in the fork's `taffy_tree.rs`) spelled over [`LayoutBoxId`]s, step for
//! step, quirks included: `add_child` leaves the child in its old parent's
//! list, and `remove` leaves the removed box listed by a parent whose child
//! it no longer says it is. [`super::LayoutTree`] makes each edit on both
//! trees, so they agree by construction; `layout_tree_violations` checks it.
//! Each edit also marks the boxes dirty that Taffy's marks, through the
//! same upward walk ([`LayoutBoxes::mark_dirty`]), since rinch's caches are
//! the ones layout reads (`docs/design/taffy-own-storage.md`, stage 3).

use std::collections::HashMap;

use super::box_id::{LayoutBoxId, LayoutBoxKind};
use super::results::BoxLayoutState;
use crate::node::{NodeContext, RawNodeId};
use crate::node_slab::slot_of;

/// One box of the layout tree.
#[derive(Debug)]
pub(crate) struct LayoutBox {
    /// The box this entry is (an entry by slot can be an earlier
    /// generation's only through a missed removal, which the check names).
    pub(crate) id: LayoutBoxId,
    /// The Taffy node laying it out (until rinch implements Taffy's traits
    /// itself, `docs/design/taffy-own-storage.md` stage 3).
    pub(crate) taffy: taffy::NodeId,
    /// Its layout parent, [`LayoutBoxId::NONE`] for none.
    pub(crate) parent: LayoutBoxId,
    /// Its layout children, in order.
    pub(crate) children: Vec<LayoutBoxId>,
    /// What it is measured with, if it is measured.
    pub(crate) context: Option<NodeContext>,
    /// Where its layout state (cache and unrounded layout, which persist
    /// between layouts) is in [`LayoutBoxes::states`]: a dense table of
    /// boxes, so a node slot with no box (a text node inside an IFC, a freed
    /// slot) does not pay for one.
    pub(crate) state: u32,
}

/// The boxes of a layout tree: node boxes by node slot, measure leaves by
/// their IFC root.
#[derive(Debug, Default)]
pub(crate) struct LayoutBoxes {
    /// Node `id`'s box at `slot_of(id)`. A slot whose node has no box (a
    /// text node inside an IFC, a freed slot) holds `None`.
    by_slot: Vec<Option<LayoutBox>>,
    /// The measure leaves, by IFC root. A few per document.
    leaves: HashMap<RawNodeId, LayoutBox>,
    /// How many boxes there are.
    len: usize,
    /// Each box's layout state, at its [`LayoutBox::state`].
    states: Vec<BoxLayoutState>,
    /// The entries of `states` no box holds, to reuse.
    free_states: Vec<u32>,
}

#[cold]
#[inline(never)]
#[track_caller]
fn missing(id: LayoutBoxId) -> ! {
    panic!("{id:?} is not in the layout tree")
}

impl LayoutBoxes {
    /// How many boxes there are.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Box `id`'s entry.
    #[inline]
    pub(crate) fn get(&self, id: LayoutBoxId) -> Option<&LayoutBox> {
        match id.kind() {
            LayoutBoxKind::Node(node) => self
                .by_slot
                .get(slot_of(node))?
                .as_ref()
                .filter(|b| b.id == id),
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.get(&root),
        }
    }

    #[inline]
    fn get_mut(&mut self, id: LayoutBoxId) -> Option<&mut LayoutBox> {
        match id.kind() {
            LayoutBoxKind::Node(node) => self
                .by_slot
                .get_mut(slot_of(node))?
                .as_mut()
                .filter(|b| b.id == id),
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.get_mut(&root),
        }
    }

    /// Box `id`'s entry, which layout reads: a panic for a box not in the
    /// tree, where Taffy panicked indexing a removed node.
    #[inline]
    #[track_caller]
    pub(crate) fn expect(&self, id: LayoutBoxId) -> &LayoutBox {
        match self.get(id) {
            Some(b) => b,
            None => missing(id),
        }
    }

    /// Box `id`'s layout state; `None` for a box not in the tree.
    #[inline]
    pub(crate) fn try_state(&self, id: LayoutBoxId) -> Option<&BoxLayoutState> {
        Some(&self.states[self.get(id)?.state as usize])
    }

    /// Box `id`'s layout state.
    #[inline]
    #[track_caller]
    pub(crate) fn state(&self, id: LayoutBoxId) -> &BoxLayoutState {
        &self.states[self.expect(id).state as usize]
    }

    /// Box `id`'s layout state, to write.
    #[inline]
    #[track_caller]
    pub(crate) fn state_mut(&mut self, id: LayoutBoxId) -> &mut BoxLayoutState {
        let at = self.expect(id).state as usize;
        &mut self.states[at]
    }

    /// The layout state at `at` (a [`LayoutBox::state`]), to write.
    #[inline]
    pub(crate) fn state_at_mut(&mut self, at: u32) -> &mut BoxLayoutState {
        &mut self.states[at as usize]
    }

    /// A fresh layout state for a new box: where it is.
    fn new_state(&mut self) -> u32 {
        match self.free_states.pop() {
            Some(at) => {
                self.states[at as usize] = BoxLayoutState::new();
                at
            }
            None => {
                let at = u32::try_from(self.states.len()).expect("fewer than 2^32 layout boxes");
                self.states.push(BoxLayoutState::new());
                at
            }
        }
    }

    /// `TaffyTree::mark_dirty`: clear box `id`'s cache and, if it held
    /// anything, its layout parent's, and so on up. A box whose cache was
    /// already empty stops the walk, as its ancestors were cleared with it.
    #[track_caller]
    pub(crate) fn mark_dirty(&mut self, id: LayoutBoxId) {
        let mut at = id;
        loop {
            let b = self.expect(at);
            let (state, parent) = (b.state as usize, b.parent);
            if matches!(
                self.states[state].cache.clear(),
                taffy::ClearState::AlreadyEmpty
            ) {
                return;
            }
            match parent.some() {
                Some(parent) => at = parent,
                None => return,
            }
        }
    }

    /// Box `id`'s entry, which Taffy has just edited: a panic where Taffy
    /// would have panicked indexing a removed node.
    #[track_caller]
    pub(crate) fn expect_mut(&mut self, id: LayoutBoxId) -> &mut LayoutBox {
        match self.get_mut(id) {
            Some(b) => b,
            None => missing(id),
        }
    }

    /// Every box, in no particular order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &LayoutBox> + '_ {
        self.by_slot
            .iter()
            .filter_map(Option::as_ref)
            .chain(self.leaves.values())
    }

    /// Every slot's entry, including one an earlier generation of the slot
    /// left behind: for the check.
    pub(crate) fn slot_entries(&self) -> impl Iterator<Item = &LayoutBox> + '_ {
        self.by_slot.iter().filter_map(Option::as_ref)
    }

    /// Add box `id`, laid out by Taffy node `taffy`, with no parent and no
    /// children.
    pub(crate) fn insert(
        &mut self,
        id: LayoutBoxId,
        taffy: taffy::NodeId,
        context: Option<NodeContext>,
    ) {
        let state = self.new_state();
        let entry = LayoutBox {
            id,
            taffy,
            parent: LayoutBoxId::NONE,
            children: Vec::new(),
            context,
            state,
        };
        let replaced = match id.kind() {
            LayoutBoxKind::Node(node) => {
                let slot = slot_of(node);
                if slot >= self.by_slot.len() {
                    self.by_slot.resize_with(slot + 1, || None);
                }
                self.by_slot[slot].replace(entry)
            }
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.insert(root, entry),
        };
        match replaced {
            None => self.len += 1,
            // A box made twice, or a slot's earlier box never removed: the
            // old Taffy node is left with no entry, which the check names
            // (it counts Taffy nodes against boxes).
            Some(old) => {
                self.free_states.push(old.state);
                debug_assert!(
                    false,
                    "{id:?} added over {:?} (Taffy node {:?}), which was never removed",
                    old.id, old.taffy
                );
            }
        }
    }

    /// `TaffyTree::add_child`: `child`'s parent is `parent`, and it is
    /// appended to `parent`'s list, which is dirty. An old parent keeps
    /// listing it.
    pub(crate) fn add_child(&mut self, parent: LayoutBoxId, child: LayoutBoxId) {
        self.expect_mut(child).parent = parent;
        self.expect_mut(parent).children.push(child);
        self.mark_dirty(parent);
    }

    /// `TaffyTree::insert_child_at_index`, once Taffy has accepted `index`.
    pub(crate) fn insert_child_at(
        &mut self,
        parent: LayoutBoxId,
        index: usize,
        child: LayoutBoxId,
    ) {
        self.expect_mut(child).parent = parent;
        self.expect_mut(parent).children.insert(index, child);
        self.mark_dirty(parent);
    }

    /// `TaffyTree::set_children`: `parent`'s old children lose it as their
    /// parent, each new child leaves its old parent's list, and `parent`
    /// lists exactly `children`. Each old parent left and `parent` are
    /// dirty.
    pub(crate) fn set_children(&mut self, parent: LayoutBoxId, children: &[LayoutBoxId]) {
        let old = std::mem::take(&mut self.expect_mut(parent).children);
        for &child in &old {
            self.expect_mut(child).parent = LayoutBoxId::NONE;
        }
        // Put the list back while the new children leave their old parents:
        // a child `parent` still lists without being its parent (an
        // `add_child` elsewhere moved it) is removed from it, as Taffy's
        // `remove_child(previous_parent, child)` does.
        self.expect_mut(parent).children = old;
        for &child in children {
            if let Some(previous) = self.expect_mut(child).parent.some() {
                self.remove_child(previous, child);
            }
            self.expect_mut(child).parent = parent;
        }
        let list = &mut self.expect_mut(parent).children;
        list.clear();
        list.extend_from_slice(children);
        self.mark_dirty(parent);
    }

    /// `TaffyTree::remove_child`: `child` leaves `parent`'s list (its first
    /// place in it) and has no parent; `parent` is dirty.
    #[track_caller]
    pub(crate) fn remove_child(&mut self, parent: LayoutBoxId, child: LayoutBoxId) {
        let list = &mut self.expect_mut(parent).children;
        let Some(index) = list.iter().position(|&c| c == child) else {
            panic!("{child:?} is not a layout child of {parent:?}");
        };
        list.remove(index);
        self.expect_mut(child).parent = LayoutBoxId::NONE;
        self.mark_dirty(parent);
    }

    /// `TaffyTree::remove`: box `id` leaves its parent's list, its children
    /// have no parent, its parent is dirty, and it is gone.
    pub(crate) fn remove(&mut self, id: LayoutBoxId) {
        let (parent, children, state) = {
            let b = self.expect_mut(id);
            (b.parent, std::mem::take(&mut b.children), b.state)
        };
        self.free_states.push(state);
        if let Some(parent) = parent.some()
            && let Some(p) = self.get_mut(parent)
        {
            p.children.retain(|&c| c != id);
            self.mark_dirty(parent);
        }
        for child in children {
            self.expect_mut(child).parent = LayoutBoxId::NONE;
        }
        match id.kind() {
            LayoutBoxKind::Node(node) => self.by_slot[slot_of(node)] = None,
            LayoutBoxKind::MeasureLeaf(root) => {
                self.leaves.remove(&root);
            }
        }
        self.len -= 1;
    }

    /// Box `id`'s context, if it has one.
    #[inline]
    pub(crate) fn context(&self, id: LayoutBoxId) -> Option<&NodeContext> {
        self.get(id)?.context.as_ref()
    }

    /// Box `id`'s context, to change in place.
    #[inline]
    pub(crate) fn context_mut(&mut self, id: LayoutBoxId) -> Option<&mut NodeContext> {
        self.get_mut(id)?.context.as_mut()
    }

    /// Set box `id`'s context.
    #[track_caller]
    pub(crate) fn set_context(&mut self, id: LayoutBoxId, context: Option<NodeContext>) {
        self.expect_mut(id).context = context;
    }
}

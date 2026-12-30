//! [`LayoutBoxes`], the side table of rinch's layout tree: one entry a box,
//! holding its layout parent, its layout children, its node context, its
//! Taffy style ([`StoredStyle`]) and what layout leaves on it
//! ([`BoxLayoutState`]: the cache and the unrounded layout).
//!
//! Its edits are those `TaffyTree` made (`add_child`, `set_children`, …
//! in the fork's `taffy_tree.rs`), spelled over [`LayoutBoxId`]s, step for
//! step, quirks included: `add_child` leaves the child in its old parent's
//! list, and `remove` leaves the removed box listed by a parent whose child
//! it no longer says it is. Each edit marks dirty the boxes `TaffyTree`'s
//! marked, through the same upward walk ([`LayoutBoxes::mark_dirty`]). Until
//! stage 4 of `docs/design/taffy-own-storage.md` both trees were edited
//! together; a test-only mirror (`super::oracle`) still checks the edits
//! against `TaffyTree`'s.

use rustc_hash::FxHashMap;

use super::box_id::{LayoutBoxId, LayoutBoxKind};
use super::measure_log::MeasureLog;
use super::results::BoxLayoutState;
use super::stored_style::{StoredStyle, StyleTable};
use crate::node::{ChildList, LastRemoved, NodeContext, RawNodeId};
use crate::node_slab::slot_of;

/// One box of the layout tree.
#[derive(Debug)]
pub(crate) struct LayoutBox {
    /// The box this entry is (an entry by slot can be an earlier
    /// generation's only through a missed removal, which the check names).
    pub(crate) id: LayoutBoxId,
    /// Its layout parent, [`LayoutBoxId::NONE`] for none.
    pub(crate) parent: LayoutBoxId,
    /// Its layout children, in order.
    pub(crate) children: ChildList<LayoutBoxId>,
    /// What it is measured with, if it is measured.
    pub(crate) context: Option<NodeContext>,
    /// Its Taffy style: its base with its overrides (`super::styles`),
    /// shared with every box of an equal style.
    pub(crate) style: StoredStyle,
    /// What layout leaves on it (cache and unrounded layout, which persist
    /// between layouts). Held in the entry, so every read layout makes of a
    /// box is one lookup; a node slot with no box (a text node inside an
    /// IFC, a freed slot) still pays nothing for it, as the slot holds the
    /// entry boxed ([`LayoutBoxes::by_slot`]).
    pub(crate) layout: BoxLayoutState,
}

/// The boxes of a layout tree: node boxes by node slot, measure leaves by
/// their IFC root.
#[derive(Debug, Default)]
pub(crate) struct LayoutBoxes {
    /// Node `id`'s box at `slot_of(id)`, boxed: a slot whose node has no box
    /// (a text node inside an IFC, a freed slot) holds `None`, eight bytes.
    by_slot: Vec<Option<Box<LayoutBox>>>,
    /// The measure leaves, by IFC root. A few per document.
    leaves: FxHashMap<RawNodeId, LayoutBox>,
    /// The styles the boxes hold, each once.
    styles: StyleTable,
    /// The style of a box that holds none ([`taffy::Style::DEFAULT`]), lent
    /// by [`Self::style`]: a `static` cannot hold one, as a `Style` is not
    /// `Sync`.
    default_style: taffy::Style,
    /// How many boxes there are.
    len: usize,
    /// The walk of [`Self::record_rounding_origins`], kept between computes
    /// so that it does not allocate.
    walk: Vec<(LayoutBoxId, taffy::Point<f32>)>,
    /// The measure logs of the boxes a text write armed (#3313,
    /// [`super::measure_log`]), dropped with each one's cache. Few: the
    /// boxes of text an app rewrites.
    pub(crate) logs: FxHashMap<LayoutBoxId, MeasureLog>,
    /// The nodes whose left or top padding or border was written with another
    /// value since the paint layouts were last built, and every node whose
    /// box was made or removed (noting one is cheaper than comparing its
    /// style): the only IFC roots whose atomic inlines can stand at another
    /// content origin on kept lines (#3956). A node once per write. Emptied
    /// by `build_ifc_layouts`.
    pub(crate) moved_origins: Vec<RawNodeId>,
    /// Where the last child left a box's list, which the next one is looked
    /// for from (#3045).
    pub(crate) last_removed: LastRemoved<LayoutBoxId>,
}

/// What of `style` places its content: the left and top padding and border.
#[inline]
fn start_edges(style: &taffy::Style) -> [taffy::LengthPercentage; 4] {
    [
        style.padding.left,
        style.padding.top,
        style.border.left,
        style.border.top,
    ]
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
    #[inline(always)]
    pub(crate) fn get(&self, id: LayoutBoxId) -> Option<&LayoutBox> {
        match id.kind() {
            LayoutBoxKind::Node(node) => self
                .by_slot
                .get(slot_of(node))?
                .as_deref()
                .filter(|b| b.id == id),
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.get(&root),
        }
    }

    /// Node `node`'s own box: [`Self::get`] for [`LayoutBoxId::node`], with
    /// no test of the id's kind. The readers that ask this for every node
    /// (whether it has a box, its layout) run it thousands of times a frame,
    /// where a field read on the node used to answer.
    #[inline(always)]
    pub(crate) fn get_node(&self, node: RawNodeId) -> Option<&LayoutBox> {
        self.by_slot
            .get(slot_of(node))?
            .as_deref()
            .filter(|b| b.id == LayoutBoxId::node(node))
    }

    #[inline(always)]
    fn get_mut(&mut self, id: LayoutBoxId) -> Option<&mut LayoutBox> {
        match id.kind() {
            LayoutBoxKind::Node(node) => self
                .by_slot
                .get_mut(slot_of(node))?
                .as_deref_mut()
                .filter(|b| b.id == id),
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.get_mut(&root),
        }
    }

    /// Box `id`'s entry, which layout reads: a panic for a box not in the
    /// tree, where Taffy panicked indexing a removed node.
    #[inline(always)]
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
        Some(&self.get(id)?.layout)
    }

    /// Box `id`'s layout state.
    #[inline(always)]
    #[track_caller]
    pub(crate) fn state(&self, id: LayoutBoxId) -> &BoxLayoutState {
        &self.expect(id).layout
    }

    /// Box `id`'s layout state, to write.
    #[inline(always)]
    #[track_caller]
    pub(crate) fn state_mut(&mut self, id: LayoutBoxId) -> &mut BoxLayoutState {
        &mut self.expect_mut(id).layout
    }

    /// After a compute from `root`: record each box's parent rounding
    /// origin down the subtree, from [`taffy::Point::ZERO`] at `root`. This
    /// is what [`taffy::round_layout`] walks, keeping the origins rather
    /// than rounded layouts (the fork's `record_rounding_origins`), so a
    /// box's rounded layout reads as `round_layout` would have left it.
    #[track_caller]
    pub(crate) fn record_rounding_origins(&mut self, root: LayoutBoxId) {
        // Each box's origin depends on its parent's alone, so any order that
        // reaches a parent first will do: a stack, one lookup a box.
        let mut walk = std::mem::take(&mut self.walk);
        walk.push((root, taffy::Point::ZERO));
        while let Some((id, parent_origin)) = walk.pop() {
            let b = self.expect_mut(id);
            b.layout.parent_rounding_origin = parent_origin;
            let origin = taffy::rounding_origin(parent_origin, &b.layout.unrounded);
            walk.extend(b.children.iter().map(|&c| (c, origin)));
        }
        self.walk = walk;
    }

    /// `TaffyTree::mark_dirty`: clear box `id`'s cache and, if it held
    /// anything, its layout parent's, and so on up. A box whose cache was
    /// already empty stops the walk, as its ancestors were cleared with it.
    #[track_caller]
    pub(crate) fn mark_dirty(&mut self, id: LayoutBoxId) {
        // Only a leaf keeps a log, and a leaf's cache is emptied only from
        // itself (the walk goes up): the first box is the one to look at.
        if !self.logs.is_empty()
            && let Some(log) = self.logs.get_mut(&id)
        {
            log.clear();
        }
        let mut at = id;
        loop {
            let b = self.expect_mut(at);
            let parent = b.parent;
            if matches!(b.layout.cache.clear(), taffy::ClearState::AlreadyEmpty) {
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
            .filter_map(Option::as_deref)
            .chain(self.leaves.values())
    }

    /// Whether any measure leaf exists: most documents have none, so
    /// `LayoutTree::measure_leaf_of` asks this before hashing a root.
    #[inline]
    pub(crate) fn has_leaves(&self) -> bool {
        !self.leaves.is_empty()
    }

    /// The IFC roots whose measure leaf is in the tree.
    pub(crate) fn leaf_roots(&self) -> impl Iterator<Item = RawNodeId> + '_ {
        self.leaves.keys().copied()
    }

    /// Every slot's entry, including one an earlier generation of the slot
    /// left behind: for the check.
    pub(crate) fn slot_entries(&self) -> impl Iterator<Item = &LayoutBox> + '_ {
        self.by_slot.iter().filter_map(Option::as_deref)
    }

    /// Add box `id`, with `style`, no parent and no children.
    pub(crate) fn insert(
        &mut self,
        id: LayoutBoxId,
        style: taffy::Style,
        context: Option<NodeContext>,
    ) {
        if let LayoutBoxKind::Node(node) = id.kind() {
            self.moved_origins.push(node);
        }
        let entry = LayoutBox {
            id,
            style: StoredStyle::new(style, &mut self.styles),
            parent: LayoutBoxId::NONE,
            children: ChildList::new(),
            context,
            layout: BoxLayoutState::new(),
        };
        let replaced = match id.kind() {
            LayoutBoxKind::Node(node) => {
                let slot = slot_of(node);
                if slot >= self.by_slot.len() {
                    self.by_slot.resize_with(slot + 1, || None);
                }
                self.by_slot[slot].replace(Box::new(entry)).map(|old| *old)
            }
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.insert(root, entry),
        };
        match replaced {
            None => self.len += 1,
            // A box made twice, or a slot's earlier box never removed.
            Some(old) => {
                debug_assert!(false, "{id:?} added over {:?}, never removed", old.id);
                old.style.release(&mut self.styles);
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
        self.expect_mut(parent).children.replace(children);
        self.mark_dirty(parent);
    }

    /// `TaffyTree::remove_child`: `child` leaves `parent`'s list and has
    /// no parent; `parent` is dirty. A child is listed once (`LastRemoved`
    /// finds one of its places, not always the first).
    #[track_caller]
    pub(crate) fn remove_child(&mut self, parent: LayoutBoxId, child: LayoutBoxId) {
        // Out of the box while `last_removed`, beside it, edits it.
        let mut list = std::mem::take(&mut self.expect_mut(parent).children);
        let removed = self.last_removed.remove(parent, &mut list, child);
        self.expect_mut(parent).children = list;
        assert!(
            removed.is_some(),
            "{child:?} is not a layout child of {parent:?}"
        );
        self.expect_mut(child).parent = LayoutBoxId::NONE;
        self.mark_dirty(parent);
    }

    /// `TaffyTree::remove`: box `id` leaves its parent's list, its children
    /// have no parent, its parent is dirty, and it is gone.
    pub(crate) fn remove(&mut self, id: LayoutBoxId) {
        self.logs.remove(&id);
        let (parent, children) = {
            let b = self.expect_mut(id);
            (b.parent, std::mem::take(&mut b.children))
        };
        if let Some(parent) = parent.some()
            && let Some(p) = self.get_mut(parent)
        {
            p.children.retain(|&c| c != id);
            self.mark_dirty(parent);
        }
        for &child in &children {
            self.expect_mut(child).parent = LayoutBoxId::NONE;
        }
        let removed = match id.kind() {
            LayoutBoxKind::Node(node) => {
                let slot = slot_of(node);
                let removed = self.by_slot[slot].take().map(|b| *b);
                if slot + 1 == self.by_slot.len() {
                    self.trim_tail();
                }
                removed
            }
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.remove(&root),
        };
        if let Some(removed) = removed {
            if let LayoutBoxKind::Node(node) = id.kind() {
                self.moved_origins.push(node);
            }
            removed.style.release(&mut self.styles);
        }
        self.len -= 1;
    }

    /// Drop the empty slots at the end (the last one has just been
    /// emptied), and give back the capacity once less than a quarter of it
    /// is used, as the node slab does with its own (#3231): a document that
    /// shrinks from 50,000 rows to 50 keeps no table sized for 50,000.
    fn trim_tail(&mut self) {
        while let Some(None) = self.by_slot.last() {
            self.by_slot.pop();
        }
        crate::node_slab::shrink(&mut self.by_slot);
    }

    /// The style lent to a box that holds none.
    #[inline(always)]
    pub(crate) fn default_style(&self) -> &taffy::Style {
        &self.default_style
    }

    /// Box `id`'s style.
    #[inline(always)]
    #[track_caller]
    pub(crate) fn style(&self, id: LayoutBoxId) -> &taffy::Style {
        self.expect(id).style.get(&self.default_style)
    }

    /// Box `id`'s style, if it is a box.
    #[inline]
    pub(crate) fn try_style(&self, id: LayoutBoxId) -> Option<&taffy::Style> {
        Some(self.get(id)?.style.get(&self.default_style))
    }

    /// Store `style` for box `id` (shared with an equal one already held).
    #[track_caller]
    pub(crate) fn set_style(&mut self, id: LayoutBoxId, style: taffy::Style) {
        let b = match id.kind() {
            LayoutBoxKind::Node(node) => self
                .by_slot
                .get_mut(slot_of(node))
                .and_then(Option::as_deref_mut)
                .filter(|b| b.id == id),
            LayoutBoxKind::MeasureLeaf(root) => self.leaves.get_mut(&root),
        };
        match b {
            Some(b) => {
                if let LayoutBoxKind::Node(node) = id.kind()
                    && start_edges(b.style.get(&self.default_style)) != start_edges(&style)
                {
                    self.moved_origins.push(node);
                }
                b.style.set(style, &mut self.styles)
            }
            None => missing(id),
        }
    }

    /// How many distinct styles the boxes hold.
    #[cfg(test)]
    pub(crate) fn style_count(&self) -> usize {
        self.styles.len()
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

//! The windowing pass of [`virtual_list`](super::virtual_list): which rows
//! the range shows, which to render and which to let go, and the window's
//! children in order.
//!
//! Every buffer the pass needs lives in [`Windowing`] and is cleared, never
//! rebuilt, so a pass over the same range allocates nothing (issue #3309);
//! one whose keys, slots, start and total are the last pass's touches no
//! node either.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::Hash;
use std::ops::{Deref, DerefMut, Range};
use std::rc::Weak;

use crate::dom::{NodeHandle, RenderScope};
use crate::dom::{NodeId, ScopeId};
use crate::for_loop::{ParkedRow, release_parked};

/// The list's nodes and fixed parameters, which the pass reads.
pub(super) struct Nodes {
    pub doc: Weak<RefCell<dyn crate::dom::DomDocument>>,
    pub creator_scope: ScopeId,
    pub spacer: NodeHandle,
    pub window: NodeHandle,
    pub item_height: f64,
}

/// State for a single rendered item in the virtual list.
struct RenderedItem {
    node: NodeHandle,
    scope: Option<RenderScope>,
}

/// What [`Windowing::plan`] found, for [`Windowing::apply`]: the new rows to
/// render (their items cloned out of the list), the range's start and total.
pub(super) struct Pending {
    start: usize,
    total: usize,
    /// The visible keys, their slots, the start and the total are the last
    /// pass's: nothing to render, release, move or restyle.
    unchanged: bool,
}

/// The list's state between passes. A pass takes it out and puts it back, also when
/// it unwinds.
pub(super) struct Parked<W>(RefCell<Option<Box<W>>>);

/// The state, out for a pass.
pub(super) struct Out<'a, W> {
    parked: &'a Parked<W>,
    /// `Some` until the drop.
    state: Option<Box<W>>,
}

impl<W> Parked<W> {
    pub(super) fn new(state: W) -> Self {
        Self(RefCell::new(Some(Box::new(state))))
    }

    /// Take the state out. `lost` makes another when a pass never put it back.
    pub(super) fn take(&self, lost: impl FnOnce() -> W) -> Out<'_, W> {
        let state = self.0.take().unwrap_or_else(|| Box::new(lost()));
        Out {
            parked: self,
            state: Some(state),
        }
    }
}

impl<W> Drop for Out<'_, W> {
    fn drop(&mut self) {
        self.parked.0.replace(self.state.take());
    }
}

impl<W> Deref for Out<'_, W> {
    type Target = W;
    fn deref(&self) -> &W {
        self.state.as_deref().expect("out until the drop")
    }
}

impl<W> DerefMut for Out<'_, W> {
    fn deref_mut(&mut self) -> &mut W {
        self.state.as_deref_mut().expect("out until the drop")
    }
}

/// The list's state across passes.
pub(super) struct Windowing<KV, T> {
    rendered: HashMap<KV, RenderedItem>,
    /// The keys the window shows, in order, and each one's slot within the
    /// range (its item index minus the start). A dropped duplicate leaves a
    /// hole in the slots, which a filler holds open.
    keys: Vec<KV>,
    slots: Vec<usize>,
    /// The pass being planned: the same, for the new range.
    next_keys: Vec<KV>,
    next_slots: Vec<usize>,
    /// Each planned key's item index, to find the item of a new row.
    index: HashMap<KV, usize>,
    /// New rows' keys and items, rendered by `apply`.
    to_render: Vec<(KV, T)>,
    /// Reusable filler nodes standing in for rows a duplicate key cost the
    /// range. Empty for every list with unique keys, which is every healthy
    /// list.
    gap_nodes: Vec<NodeHandle>,
    /// Which duplicate keys have already been reported. Per *key*, not one
    /// shot per list: the effect re-runs on every scroll tick, so a one-shot
    /// latch would be spent by the first collision the list ever scrolls past
    /// and a different one later would drop a row in silence. Cleared by any
    /// pass with no duplicates, which bounds the set to one visible range's
    /// worth of keys and makes a collision that comes back after going away
    /// newsworthy again.
    warned_duplicate_keys: HashSet<KV>,
    /// The last pass's start and total (`None` before the first), and the
    /// buffer the window's and spacer's styles are written in.
    drawn: Option<(usize, usize)>,
    style: String,
}

impl<KV, T> Windowing<KV, T>
where
    KV: Hash + Eq + Clone + std::fmt::Debug + 'static,
    T: Clone + 'static,
{
    pub(super) fn new() -> Self {
        Self {
            rendered: HashMap::new(),
            keys: Vec::new(),
            slots: Vec::new(),
            next_keys: Vec::new(),
            next_slots: Vec::new(),
            index: HashMap::new(),
            to_render: Vec::new(),
            gap_nodes: Vec::new(),
            warned_duplicate_keys: HashSet::new(),
            drawn: None,
            style: String::new(),
        }
    }

    /// Plan the pass over `all` while it is borrowed: `rows` held to it, their keys,
    /// and a copy of each item whose row is new. Runs the caller's `key` and
    /// `T::clone`, nothing else of theirs.
    pub(super) fn plan(
        &mut self,
        all: &[T],
        rows: Range<usize>,
        key: &impl Fn(&T) -> KV,
    ) -> Pending {
        let total = all.len();
        // Clamp the start against `end` too: the range survives the item list
        // shrinking under it, so a scrolled list that is replaced by a shorter
        // one arrives here with a start far past `total`, and
        // `all[start..end]` would panic.
        let end = rows.end.min(total);
        let start = rows.start.min(end);

        // One key, one row (issue #185): a repeat of a key already in this
        // range is dropped, keeping the first — the same rule `for_each_dom`
        // applies. The keys and the index are built together, so a repeat
        // can never be rendered twice or appended once per occurrence.
        self.next_keys.clear();
        self.next_slots.clear();
        self.index.clear();
        for (slot, item) in all[start..end].iter().enumerate() {
            let k = key(item);
            if self.index.contains_key(&k) {
                if !self.warned_duplicate_keys.contains(&k) {
                    tracing::warn!(
                        "duplicate virtual-list key {:?}: this item is not rendered. \
                         Give each item a unique key.",
                        k
                    );
                    self.warned_duplicate_keys.insert(k);
                }
                continue;
            }
            self.next_keys.push(k.clone());
            self.next_slots.push(slot);
            self.index.insert(k, start + slot);
        }
        if self.next_keys.len() == end - start {
            self.warned_duplicate_keys.clear();
        }

        let unchanged = self.drawn == Some((start, total))
            && self.next_keys == self.keys
            && self.next_slots == self.slots;
        self.to_render.clear();
        if !unchanged {
            for k in &self.next_keys {
                if !self.rendered.contains_key(k) {
                    let item = all[self.index[k]].clone();
                    self.to_render.push((k.clone(), item));
                }
            }
        }
        Pending {
            start,
            total,
            unchanged,
        }
    }

    /// Carry out a plan: render the new rows, park the departing ones, put
    /// the window's children in order and restyle what moved. Returns the
    /// parked rows, for [`Self::release`] once the state is no longer
    /// borrowed.
    pub(super) fn apply(
        &mut self,
        nodes: &Nodes,
        pending: Pending,
        view: &dyn Fn(T, &mut RenderScope) -> NodeHandle,
    ) -> Vec<ParkedRow> {
        if pending.unchanged {
            return Vec::new();
        }
        // Remove out-of-range items.
        //
        // Each row — node and scope together — is parked and torn down after
        // the pass, once the state is no longer borrowed. Disposal runs user
        // code — cleanups, handler-closure drops, signal value drops (issue
        // #141) — and any of it that writes a signal flushes effects
        // synchronously, re-entering the windowing effect. The node goes
        // *after* its scope is disposed, so a row's cleanups still see a live
        // row (issue #356). Until then it stays in the window, where the
        // placing below passes over it.
        let mut doomed = Vec::new();
        for k in &self.keys {
            if !self.index.contains_key(k)
                && let Some(row) = self.rendered.remove(k)
            {
                // Ownership decides the verb (issue #719): a row the `view`
                // closure built is gone for good, so the backend lets go of
                // it; a row a *memoising* `view` handed back is only
                // detached. Decided now, before the scope is disposed.
                doomed.push(ParkedRow::new(row.node, row.scope));
            }
        }

        for (k, item) in self.to_render.drain(..) {
            let Some(doc) = nodes.doc.upgrade() else {
                continue;
            };
            let mut child_scope =
                RenderScope::with_parent(doc, nodes.window.node_id(), Some(nodes.creator_scope));
            // Each virtualized row owns what its view creates, so scrolling
            // it out of the window takes them with it (issue #141).
            //
            // The render itself runs untracked, matching `for_each_dom`'s
            // `Insert` arm (issue #345): a signal the row's view reads while
            // rendering must not subscribe this windowing effect — every write
            // to it would re-run the whole windowing pass instead of just the
            // row's own reactive bindings. The owner guard is independent of
            // the observer `untracked` hides (issue #141) and stays outside.
            let node = {
                let _owner = child_scope.push_owner();
                crate::reactive::untracked(|| view(item, &mut child_scope))
            };
            self.rendered.insert(
                k,
                RenderedItem {
                    node,
                    scope: Some(child_scope),
                },
            );
        }

        self.place(nodes);

        let (start, total) = (pending.start, pending.total);
        if self.drawn.is_none_or(|(_, t)| t != total) {
            self.style.clear();
            let _ = write!(self.style, "height:{}px", total as f64 * nodes.item_height);
            nodes.spacer.set_attribute("style", &self.style);
        }
        if self.drawn.is_none_or(|(s, _)| s != start) {
            self.style.clear();
            let _ = write!(
                self.style,
                "position:absolute;top:0;left:0;right:0;transform:translateY({}px)",
                start as f64 * nodes.item_height
            );
            nodes.window.set_attribute("style", &self.style);
        }
        self.drawn = Some((start, total));

        std::mem::swap(&mut self.keys, &mut self.next_keys);
        std::mem::swap(&mut self.slots, &mut self.next_slots);
        doomed
    }

    /// Put the window's children in order, moving only those out of place: a
    /// row put back where it already is would lose its focus and its scroll
    /// offsets in a browser (issue #4009).
    ///
    /// Rows flow contiguously inside a window positioned at
    /// `start * item_height`, so slot N of the range must be the Nth
    /// `item_height` of the window. A duplicate key dropped by the plan
    /// breaks that by one slot per drop; a spacer of the missing height
    /// restores it, so the surviving rows stay at the y the scrollbar
    /// promises and the range still covers the viewport. Spacers are pooled
    /// and reused across passes — a healthy list never allocates one.
    fn place(&mut self, nodes: &Nodes) {
        let mut order: Vec<NodeHandle> = Vec::with_capacity(self.next_keys.len());
        let mut gaps_used = 0usize;
        let mut next_slot = 0usize;
        for (k, &slot) in self.next_keys.iter().zip(self.next_slots.iter()) {
            if slot > next_slot {
                if gaps_used == self.gap_nodes.len()
                    && let Some(doc) = nodes.doc.upgrade()
                {
                    let mut s = RenderScope::with_parent(
                        doc,
                        nodes.window.node_id(),
                        Some(nodes.creator_scope),
                    );
                    let node = s.create_element("div");
                    node.set_attribute("class", "rinch-vlist__gap");
                    self.gap_nodes.push(node);
                }
                if let Some(gap) = self.gap_nodes.get(gaps_used) {
                    self.style.clear();
                    let height = (slot - next_slot) as f64 * nodes.item_height;
                    let _ = write!(self.style, "height:{height}px");
                    gap.set_attribute("style", &self.style);
                    order.push(gap.clone());
                    gaps_used += 1;
                }
            }
            if let Some(row) = self.rendered.get(k) {
                order.push(row.node.clone());
            }
            next_slot = slot + 1;
        }

        // `next` is the first wanted child not yet passed or moved. All that
        // is placed is before it, so a node that is not `next` goes right
        // before it, and with none left, at the end. Children nobody wants (a
        // parked row, a leftover filler) are passed over.
        let wanted: HashSet<NodeId> = order.iter().map(|n| n.node_id()).collect();
        let mut placed: HashSet<NodeId> = HashSet::with_capacity(order.len());
        let present = nodes.window.children();
        let mut rest = present
            .iter()
            .filter(|n| wanted.contains(&n.node_id()))
            .peekable();
        for node in &order {
            while rest.next_if(|n| placed.contains(&n.node_id())).is_some() {}
            match rest.peek() {
                Some(next) if next.node_id() == node.node_id() => {
                    rest.next();
                }
                Some(next) => nodes.window.insert_before(node, next),
                None => nodes.window.append_child(node),
            }
            placed.insert(node.node_id());
        }

        // A hole at the *end* of the range displaces nothing (the window is
        // absolutely positioned and the spacer div, not the window, drives the
        // scroll height), so it needs no filler. Spacers left over from a
        // previous pass do need unmounting: `append_child` re-parents, so an
        // unused one would otherwise stay where the last pass put it.
        //
        // They leave the pool with the unmount, so `discard` rather than
        // `remove` (issue #719): nothing can show a drained spacer again, and
        // `discard` is what lets the browser backend release it (issue #184).
        // This is the one release site here that needs no ownership test, and
        // by construction rather than by luck — a spacer is minted in a
        // throwaway `RenderScope` that is dropped in the same statement (the
        // `gaps_used == len` arm above), so no caller has ever been handed one
        // and no `view` closure can memoise it. A pass that needs more spacers
        // than the last one builds fresh ones.
        //
        // `drain` is what makes that safe. A pool that *kept* a discarded
        // handle would silently fail to fill the hole on a later pass, because
        // a discarded id can no longer be appended.
        for gap in self.gap_nodes.drain(gaps_used..) {
            gap.discard();
        }
    }

    /// Tear the parked rows down, once the pass is done: their cleanups may write a
    /// signal the windowing effect reads.
    pub(super) fn release(&self, doomed: Vec<ParkedRow>) {
        release_parked(doomed, || {
            self.rendered
                .values()
                .map(|row| row.node.node_id())
                .collect()
        });
    }

    /// The state of a list whose last pass was cut by a panic on the web, which took
    /// its state with it: the app's `key`, `Hash` or `view` was running, so that may
    /// be half changed and is never looked at again ([`crate::leftovers`]). The window
    /// is emptied for a pass that builds every row anew. The rows' nodes are only
    /// detached: what a memoising `view` still holds is not known any more.
    pub(super) fn anew(nodes: &Nodes) -> Self {
        for row in nodes.window.children() {
            row.remove();
        }
        Self::new()
    }
}

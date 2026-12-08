//! The node storage: a slab whose keys are generation-checked ids (issue #723).
//!
//! A [`RawNodeId`] is the same packed `u64` as `rinch_core::dom::NodeId`: the
//! slot index in the low 32 bits, the slot's generation in the high 32.
//!
//! # Two lookups, and which one a site uses
//!
//! - [`NodeSlab::get`] / [`NodeSlab::get_mut`] / [`NodeSlab::contains`] are
//!   **checked**: they compare the id against the id the stored node carries
//!   ([`Node::id`]), so an id issued for a slot's earlier occupant resolves to
//!   nothing instead of naming whichever node holds the slot now. Use them for
//!   every id that comes from **outside the tree**: a `DomDocument` /
//!   `NodeHandle` argument, an app-held handle, an event target, a side table
//!   or cache keyed by node id that can outlive the node.
//! - [`NodeSlab::get_live`] / [`NodeSlab::get_live_mut`] and indexing
//!   (`nodes[id]`) are for ids the tree **hands itself** during a walk — a
//!   node's `children` / `parent`, a layout, paint or hit-test traversal —
//!   which are live by construction. A release build looks only at the slot; a
//!   debug build asserts the generation, so a misuse fails the tests.
//!
//! When unsure, use the checked lookup.
//!
//! # Freeing a slot bumps its generation
//!
//! [`NodeSlab::remove`] frees the slot and advances its generation, so the
//! next [`NodeSlab::vacant_key`] for that slot names a generation no earlier
//! id carries: a handle kept from before the free resolves to nothing through
//! the checked lookups, and a `DomDocument` verb handed it is a no-op. Every
//! slot starts at generation 0, so an id of a slot never freed is just its
//! index (`NodeId(4)`).
//!
//! The generation wraps at [`GENERATION_BITS`] (21) bits, so a packed id is
//! below 2^53 and survives a trip through a JSON number parsed as an `f64`
//! (the debug protocol, the MCP server, DevTools, `rinch-web`'s `__nid`):
//! see [`GENERATION_BITS`] for the trade (issue #723).

use std::ops::{Index, IndexMut};

use crate::node::{Node, RawNodeId};

/// The slot index of `id` (its low 32 bits).
#[inline(always)]
pub fn slot_of(id: RawNodeId) -> usize {
    (id & 0xFFFF_FFFF) as usize
}

/// The generation of `id` (its high 32 bits).
#[inline(always)]
pub fn generation_of(id: RawNodeId) -> u32 {
    (id >> 32) as u32
}

/// How many bits of a slot's generation are used: it wraps after
/// `2^GENERATION_BITS` frees of one slot (issue #723's wire decision).
///
/// 32 index bits plus 21 generation bits is 53, so every id is an integer an
/// `f64` holds exactly, and a JavaScript JSON client (the MCP host, the debug
/// protocol's browser tools) reads back the id it was sent. The price is that
/// a handle kept across exactly 2^21 (about two million) reuses of its one
/// slot names that slot's occupant again; any other stale handle names
/// nothing. Ids stay plain JSON numbers, so no client changes.
pub const GENERATION_BITS: u32 = 21;

/// The largest generation a slot reaches before it wraps to 0.
pub const MAX_GENERATION: u32 = (1 << GENERATION_BITS) - 1;

/// The generation after `generation`, wrapping at [`GENERATION_BITS`].
#[inline(always)]
pub fn next_generation(generation: u32) -> u32 {
    (generation + 1) & MAX_GENERATION
}

/// The id of slot `slot` at `generation`.
#[inline(always)]
pub fn pack(slot: usize, generation: u32) -> RawNodeId {
    debug_assert!(
        slot <= u32::MAX as usize,
        "node slot {slot} exceeds 32 bits"
    );
    ((generation as u64) << 32) | slot as u64
}

/// Below this many slots the slab never gives capacity back: a small
/// document's churn would only reallocate.
const MIN_SHRINK_SLOTS: usize = 64;

/// The nodes of a [`crate::node::NodeTree`], keyed by generation-checked id.
///
/// The API mirrors the parts of `slab::Slab` the tree used, with ids in place
/// of slab keys. Iteration yields each node's own id.
///
/// # Memory (issue #3231)
///
/// A document must give back the memory of nodes it frees, or one big view
/// built once (a long list, a large document opened and closed) keeps its
/// peak for the life of the window. Three rules do that:
///
/// - **A slot holds a pointer.** Each node is boxed, so a vacant slot costs
///   eight bytes (`Option<Box<Node>>`) rather than a whole `Node` (688 bytes),
///   and growing the slot `Vec` moves pointers, not nodes.
/// - **The lowest free slot is reused first** (`free`, ordered), so a
///   document's live nodes gather at the low slots and the high ones empty.
/// - **Vacant slots at the end are dropped** as they appear, and the `Vec`
///   gives its capacity back once under a quarter of it is used. Ids are slot
///   indices, so only the tail can go: a hole under a live node stays, at
///   eight bytes.
///
/// A dropped slot's generation must outlive it, or a handle kept from before
/// would name the slot's next node: `generation_floor` is at least every
/// dropped slot's next generation, and is what a slot past the end starts at.
#[derive(Default)]
pub struct NodeSlab {
    slots: Vec<Option<Box<Node>>>,
    /// The vacant slots below `slots.len()`, lowest first.
    free: FreeSlots,
    /// How many slots hold a node.
    len: usize,
    /// The generation the next node stored in each slot gets, by slot. A slot
    /// past the end gets `generation_floor`.
    generations: Vec<u32>,
    /// The generation a slot past `generations` starts at: 0 until a slot is
    /// dropped from the end, then at least that slot's next generation.
    generation_floor: u32,
}

#[cold]
#[inline(never)]
#[track_caller]
fn stale(id: RawNodeId, occupant: Option<RawNodeId>) -> ! {
    match occupant {
        Some(now) => panic!(
            "stale node id: slot {} generation {} is now held by generation {} (issue #723)",
            slot_of(id),
            generation_of(id),
            generation_of(now),
        ),
        None => panic!(
            "node id names no node: slot {} generation {} is vacant",
            slot_of(id),
            generation_of(id),
        ),
    }
}

impl NodeSlab {
    /// An empty slab.
    pub fn new() -> Self {
        Self::default()
    }

    /// The node `id` names, or `None` if its slot is vacant or holds a node of
    /// another generation.
    #[inline]
    pub fn get(&self, id: RawNodeId) -> Option<&Node> {
        match self.slot(slot_of(id)) {
            Some(n) if n.id == id => Some(n),
            _ => None,
        }
    }

    /// The node in `slot`, if it holds one.
    #[inline(always)]
    fn slot(&self, slot: usize) -> Option<&Node> {
        self.slots.get(slot)?.as_deref()
    }

    /// The node in `slot`, mutably, if it holds one.
    #[inline(always)]
    fn slot_mut(&mut self, slot: usize) -> Option<&mut Node> {
        self.slots.get_mut(slot)?.as_deref_mut()
    }

    /// The node `id` names, mutably; `None` as [`Self::get`].
    #[inline]
    pub fn get_mut(&mut self, id: RawNodeId) -> Option<&mut Node> {
        match self.slot_mut(slot_of(id)) {
            Some(n) if n.id == id => Some(n),
            _ => None,
        }
    }

    /// The node a **tree-internal** id names: one the tree handed itself during
    /// a walk (a `children`/`parent` link, a layout, paint or hit-test
    /// traversal), which is live by construction. `None` only for a vacant slot.
    ///
    /// A release build looks the slot up without comparing the generation —
    /// the compare cost 4–7% on the hit-test and relayout benches (#723). A
    /// debug build asserts it, so a site that hands this an id from outside the
    /// tree fails the tests rather than reading another node in production. An
    /// id from outside the tree (a `DomDocument`/`NodeHandle` argument, an app's
    /// handle, an event target, a side table or cache that can outlive a node)
    /// goes through [`Self::get`]. When unsure, use [`Self::get`].
    #[inline]
    #[track_caller]
    pub fn get_live(&self, id: RawNodeId) -> Option<&Node> {
        let n = self.slot(slot_of(id))?;
        #[cfg(debug_assertions)]
        if n.id != id {
            stale(id, Some(n.id));
        }
        Some(n)
    }

    /// [`Self::get_live`], mutably.
    #[inline]
    #[track_caller]
    pub fn get_live_mut(&mut self, id: RawNodeId) -> Option<&mut Node> {
        let n = self.slot_mut(slot_of(id))?;
        #[cfg(debug_assertions)]
        if n.id != id {
            stale(id, Some(n.id));
        }
        Some(n)
    }

    /// Whether `id` names a live node.
    #[inline]
    pub fn contains(&self, id: RawNodeId) -> bool {
        self.get(id).is_some()
    }

    /// The id the next [`Self::insert`] will store its node under. The node
    /// must carry it as its [`Node::id`].
    #[inline]
    pub fn vacant_key(&self) -> RawNodeId {
        let slot = self.vacant_slot();
        pack(slot, self.generation_of_slot(slot))
    }

    /// The slot the next [`Self::insert`] fills: the lowest vacant one, or a
    /// new one at the end.
    #[inline]
    fn vacant_slot(&self) -> usize {
        self.free.first().unwrap_or(self.slots.len())
    }

    /// The generation the next node stored in `slot` gets.
    #[inline]
    fn generation_of_slot(&self, slot: usize) -> u32 {
        self.generations
            .get(slot)
            .copied()
            .unwrap_or(self.generation_floor)
    }

    /// Store `node` under its own id, which must be [`Self::vacant_key`].
    /// Returns that id.
    pub fn insert(&mut self, node: Node) -> RawNodeId {
        let id = node.id;
        let slot = self.vacant_slot();
        assert_eq!(
            pack(slot, self.generation_of_slot(slot)),
            id,
            "a node must be inserted under the id vacant_key() gave it"
        );
        if slot == self.slots.len() {
            self.slots.push(Some(Box::new(node)));
        } else {
            self.free.remove(slot);
            self.slots[slot] = Some(Box::new(node));
        }
        self.len += 1;
        id
    }

    /// Take the node `id` names out of the slab, freeing its slot and
    /// advancing the slot's generation, so `id` names nothing from here on
    /// (and does not come back until the generation wraps, [`GENERATION_BITS`]).
    ///
    /// # Panics
    ///
    /// If `id` names no live node.
    #[track_caller]
    pub fn remove(&mut self, id: RawNodeId) -> Node {
        let slot = slot_of(id);
        match self.slot(slot) {
            Some(n) if n.id == id => {}
            other => stale(id, other.map(|n| n.id)),
        }
        if self.generations.len() <= slot {
            self.generations.resize(slot + 1, self.generation_floor);
        }
        self.generations[slot] = next_generation(generation_of(id));
        let node = self.slots[slot].take().expect("checked above");
        self.len -= 1;
        if slot + 1 == self.slots.len() {
            self.trim_tail();
        } else {
            self.free.insert(slot);
        }
        *node
    }

    /// Drop the vacant slots at the end (the last slot has just been freed),
    /// with their generations, and give back the `Vec`s' capacity once less
    /// than a quarter of it is used (#3231). Each slot is dropped once for
    /// each time it was pushed, and a shrink halves the capacity at least, so
    /// the cost is amortised constant per removal.
    fn trim_tail(&mut self) {
        while let Some(None) = self.slots.last() {
            self.slots.pop();
        }
        let end = self.slots.len();
        // The dropped slots were in `free`, all but the one just freed.
        self.free.truncate(end);
        if self.generations.len() > end {
            // Numerically largest: a generation that wrapped could sit under
            // it, the same 2^21 trade `GENERATION_BITS` already makes.
            let dropped = self.generations[end..].iter().copied().max();
            self.generation_floor = self.generation_floor.max(dropped.unwrap_or(0));
            self.generations.truncate(end);
        }
        shrink(&mut self.slots);
        shrink(&mut self.generations);
    }

    /// How many nodes are stored.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no node is stored.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// One past the highest slot in use: the length a table indexed by
    /// [`slot_of`] needs to cover every node. It falls when the nodes at the
    /// end are freed (#3231), so a slot-indexed table can be cut to it.
    #[inline]
    pub fn slot_bound(&self) -> usize {
        self.slots.len()
    }

    /// The bytes the slab itself holds on the heap: its slots, free list and
    /// generations, plus each stored node's box. A node's own heap (its
    /// children, styles, text) is not counted.
    pub fn heap_bytes(&self) -> usize {
        self.slots.capacity() * std::mem::size_of::<Option<Box<Node>>>()
            + self.generations.capacity() * std::mem::size_of::<u32>()
            + self.free.heap_bytes()
            + self.len * std::mem::size_of::<Node>()
    }

    /// Every node with its id, in slot order.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (RawNodeId, &Node)> + '_ {
        self.slots
            .iter()
            .filter_map(|s| s.as_deref())
            .map(|n| (n.id, n))
    }

    /// Every node with its id, mutably, in slot order.
    #[inline]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (RawNodeId, &mut Node)> + '_ {
        self.slots
            .iter_mut()
            .filter_map(|s| s.as_deref_mut())
            .map(|n| (n.id, n))
    }
}

impl<'a> IntoIterator for &'a NodeSlab {
    type Item = (RawNodeId, &'a Node);
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        Iter(self.slots.iter())
    }
}

/// Every node of a [`NodeSlab`] with its id, in slot order.
pub struct Iter<'a>(std::slice::Iter<'a, Option<Box<Node>>>);

impl<'a> Iterator for Iter<'a> {
    type Item = (RawNodeId, &'a Node);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0
            .by_ref()
            .find_map(|s| s.as_deref())
            .map(|n| (n.id, n))
    }
}

/// Give back a `Vec`'s capacity once less than a quarter of it is used,
/// keeping room to double (hysteresis, so churn at one size does not
/// reallocate each time). Tables indexed by [`slot_of`] call it as their
/// length falls with [`NodeSlab::slot_bound`] (#3231).
pub(crate) fn shrink<T>(v: &mut Vec<T>) {
    if v.capacity() > MIN_SHRINK_SLOTS && v.len() < v.capacity() / 4 {
        v.shrink_to((v.len() * 2).max(MIN_SHRINK_SLOTS));
    }
}

impl Index<RawNodeId> for NodeSlab {
    type Output = Node;

    /// The node `id` names.
    ///
    /// # Panics
    ///
    /// If `id`'s slot is vacant. A **debug** build also panics when the slot
    /// holds a node of another generation; a release build indexes by slot
    /// alone, because this is the path of the ids the tree hands itself
    /// (`parent`, `children`, a layout walk), which are live by construction,
    /// and the compare cost several percent on the layout and paint benches
    /// (#723). An id from outside the tree — an app's handle, an event target,
    /// a side table kept across frames — goes through [`NodeSlab::get`], which
    /// checks the generation in every build.
    #[inline]
    #[track_caller]
    fn index(&self, id: RawNodeId) -> &Node {
        #[cfg(debug_assertions)]
        match self.slot(slot_of(id)) {
            Some(n) if n.id == id => n,
            other => stale(id, other.map(|n| n.id)),
        }
        #[cfg(not(debug_assertions))]
        match self.slot(slot_of(id)) {
            Some(n) => n,
            None => stale(id, None),
        }
    }
}

impl IndexMut<RawNodeId> for NodeSlab {
    #[inline]
    #[track_caller]
    fn index_mut(&mut self, id: RawNodeId) -> &mut Node {
        #[cfg(debug_assertions)]
        match self.slot_mut(slot_of(id)) {
            Some(n) => {
                if n.id != id {
                    stale(id, Some(n.id));
                }
                n
            }
            None => stale(id, None),
        }
        #[cfg(not(debug_assertions))]
        match self.slot_mut(slot_of(id)) {
            Some(n) => n,
            None => stale(id, None),
        }
    }
}

mod free_slots;
use free_slots::FreeSlots;

#[cfg(test)]
mod tests;

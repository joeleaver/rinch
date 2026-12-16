//! RenderScope, UpdateBatch, and DomUpdate types.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::reactive::{Effect, Scope};

use super::traits::DomDocument;
use super::{NodeHandle, NodeId, next_reactive_id};

// ============================================================================
// Node ownership across scopes (issue #732)
// ============================================================================
//
// A branch helper hiding content it built discards it, recursively. A
// *captured* `NodeHandle` nested inside that markup must come out first, so the
// question asked of every descendant is "did this branch's render mint it" —
// directly, or through a scope its render created (a `for` row, a nested
// branch, a component re-render, a late patch). That is scope ancestry:
//
// - every `RenderScope` has a [`ScopeId`] and an optional parent `ScopeId`,
//   fixed at construction ([`RenderScope::with_parent`]);
// - every node a scope mints is recorded against that scope's id;
// - a node is owned by scope `S` when the chain from its minting scope up
//   through the recorded parents reaches `S`.
//
// The tables are **per document** (a `NodeId` is only unique within one,
// issue #134) and each entry outlives the scope it describes for as long as
// something still needs it: a scope's entry is kept while the scope is alive,
// while any node it minted is still recorded, and while any child scope's entry
// names it as parent. So a node minted by a throwaway scope (a late patch, a
// pooled spacer) still chains to that scope's parent after the scope is gone,
// and nothing is kept once nothing can be asked about. A node leaves the table
// when it is discarded or its parent's `set_inner_html` replaces it; the whole
// table goes when the last `RenderScope` of its document is dropped.

/// The identity of one [`RenderScope`] for ownership purposes (issue #732).
///
/// Read it with [`RenderScope::id`] and hand it to
/// [`RenderScope::with_parent`] when a scope you build mints nodes on behalf of
/// another one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ScopeId(u64);

/// A hasher for the dense integer keys of the ancestry tables. `NodeId` and
/// `ScopeId` are small integers the program mints, not attacker input, and the
/// table is hit on every node a scope mints.
#[derive(Default, Clone, Copy)]
struct IdHasher(u64);

impl std::hash::Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type IdMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<IdHasher>>;

/// A node's minting record: the scope that minted it, and whether it is a
/// text node (issue #1487 — so a write to a scope-minted text node, every
/// reactive `{|| text}`, asks the backend nothing about its kind).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Minted(u64);

impl Minted {
    const TEXT: u64 = 1 << 63;

    fn new(scope: ScopeId, text: bool) -> Self {
        Minted(scope.0 | if text { Self::TEXT } else { 0 })
    }
    fn scope(self) -> ScopeId {
        ScopeId(self.0 & !Self::TEXT)
    }
    fn is_text(self) -> bool {
        self.0 & Self::TEXT != 0
    }
}

/// A child a text write detached from an element its render built (issue
/// #1487), waiting for the scope it is filed under to go.
pub(crate) struct Orphan {
    node: NodeId,
    /// Its minting record when it was orphaned. A node whose record has moved
    /// on since — discarded, freed by `set_inner_html`, its id re-issued — is
    /// not this orphan any more.
    minted: Minted,
    /// The written element's minting scope: what a captured handle inside the
    /// orphan is judged against when it is discarded.
    owner: ScopeId,
    /// Filed by a discard's sweep that is about to detach it (issue #1508):
    /// discarded at its scope's end even if it is still attached then. A
    /// helper hiding a branch sweeps, disposes the branch's scope — which can
    /// drop the scope that built this node, a cache's — and only then detaches
    /// what it captured.
    doomed: bool,
}

/// One scope's entry in its document's [`Ancestry`].
struct ScopeEntry {
    parent: Option<ScopeId>,
    /// Whether the `RenderScope` itself still exists.
    alive: bool,
    /// Recorded nodes it minted plus child entries naming it. While the scope
    /// is alive its own mints are counted on the scope (`RenderScope::minted`)
    /// and settled here when it drops, so this can dip below zero until then.
    refs: i64,
}

/// One document's ancestry tables (issue #732).
pub(crate) struct Ancestry {
    doc_key: u64,
    minted_by: IdMap<NodeId, Minted>,
    scopes: IdMap<ScopeId, ScopeEntry>,
    /// Text-write orphans by the live scope they go with (issue #1487), as
    /// sets: a node filed again is one entry.
    orphans: IdMap<ScopeId, IdMap<NodeId, ()>>,
    /// The same orphans by node, with the scope each is filed under — what an
    /// insertion verb looks up to unfile one it puts back.
    filed: IdMap<NodeId, (ScopeId, Orphan)>,
    /// Retired nodes an insertion verb was handed and a warning was logged
    /// for (issue #1456), at most [`RETIRED_WARNINGS`] per document.
    warned: IdMap<NodeId, ()>,
}

/// How many distinct retired nodes one document warns about (issue #1456).
/// Past this nothing more is logged for that document: the set must not grow
/// with a list that churns through keys, and thirty-two reports of one
/// mistake are enough. The memory goes with the document's tables.
const RETIRED_WARNINGS: usize = 32;

type AncestryRef = Rc<RefCell<Ancestry>>;

thread_local! {
    static NEXT_SCOPE_ID: Cell<u64> = const { Cell::new(0) };

    /// Text-write orphans filed in every document on this thread (issue
    /// #1487), so an insertion verb pays one `Cell` read while there are none.
    static FILED: Cell<usize> = const { Cell::new(0) };

    /// Retired nodes handed to an insertion verb on this thread, and the
    /// warnings logged for them (issue #1456).
    static RETIRED_INSERTS: Cell<u64> = const { Cell::new(0) };
    static RETIRED_WARNED: Cell<usize> = const { Cell::new(0) };

    /// Each document's tables, held weakly: the strong references live on the
    /// document's `RenderScope`s, and the slot is removed when the tables drop.
    static DOC_ANCESTRY: RefCell<HashMap<u64, Weak<RefCell<Ancestry>>>> =
        RefCell::new(HashMap::new());
}

impl Drop for Ancestry {
    fn drop(&mut self) {
        let filed = self.filed.len();
        if filed > 0 {
            let _ = FILED.try_with(|c| c.set(c.get().saturating_sub(filed)));
        }
        let key = self.doc_key;
        let _ = DOC_ANCESTRY.try_with(|slots| {
            if let Ok(mut slots) = slots.try_borrow_mut()
                && slots.get(&key).is_some_and(|w| w.strong_count() == 0)
            {
                slots.remove(&key);
            }
        });
    }
}

impl Ancestry {
    /// File `orphan` under the live scope `keeper`, as a set: a node filed
    /// again moves, and is one entry.
    fn file(&mut self, keeper: ScopeId, orphan: Orphan) {
        let node = orphan.node;
        match self.filed.insert(node, (keeper, orphan)) {
            Some((old, _)) if old == keeper => {}
            Some((old, _)) => {
                if let Some(set) = self.orphans.get_mut(&old) {
                    set.remove(&node);
                }
                self.orphans.entry(keeper).or_default().insert(node, ());
            }
            None => {
                let _ = FILED.try_with(|c| c.set(c.get() + 1));
                self.orphans.entry(keeper).or_default().insert(node, ());
            }
        }
    }

    /// `scope` if it is alive, else its nearest live ancestor: what something
    /// it minted is filed under. `None` when no scope on the chain is alive.
    fn live_keeper(&self, scope: ScopeId) -> Option<ScopeId> {
        let mut keeper = Some(scope);
        while let Some(scope) = keeper {
            let entry = self.scopes.get(&scope)?;
            if entry.alive {
                return Some(scope);
            }
            keeper = entry.parent;
        }
        None
    }

    /// Drop `n` references to `scope`, removing its entry — and in turn
    /// releasing its parent — once it is dead and unreferenced.
    fn release(&mut self, scope: ScopeId, n: i64) {
        let mut next = Some((scope, n));
        while let Some((id, n)) = next.take() {
            let Some(entry) = self.scopes.get_mut(&id) else {
                return;
            };
            entry.refs -= n;
            if !entry.alive && entry.refs <= 0 {
                let parent = entry.parent;
                self.scopes.remove(&id);
                next = parent.map(|p| (p, 1));
            }
        }
    }

    /// Forget `node`'s minting record, if it has one.
    fn purge(&mut self, node: NodeId) {
        if let Some(minted) = self.minted_by.remove(&node) {
            self.release(minted.scope(), 1);
        }
    }

    /// Whether `scope` is `owner` or descended from it.
    fn descends_from(&self, scope: ScopeId, owner: ScopeId) -> bool {
        let mut current = Some(scope);
        while let Some(scope) = current {
            if scope == owner {
                return true;
            }
            current = self.scopes.get(&scope).and_then(|e| e.parent);
        }
        false
    }
}

fn ancestry_for(doc_key: u64) -> Option<AncestryRef> {
    // `try_with`: reached from `NodeHandle::remove` and `discard`, which a
    // thread-local's destructor can run at thread exit (a scope held in one).
    DOC_ANCESTRY
        .try_with(|slots| {
            slots
                .try_borrow()
                .ok()
                .and_then(|s| s.get(&doc_key).and_then(Weak::upgrade))
        })
        .ok()
        .flatten()
}

fn ancestry_for_or_new(doc_key: u64) -> AncestryRef {
    DOC_ANCESTRY.with(|slots| {
        let mut slots = slots.borrow_mut();
        if let Some(existing) = slots.get(&doc_key).and_then(Weak::upgrade) {
            return existing;
        }
        let table = Rc::new(RefCell::new(Ancestry {
            doc_key,
            minted_by: IdMap::default(),
            scopes: IdMap::default(),
            orphans: IdMap::default(),
            filed: IdMap::default(),
            warned: IdMap::default(),
        }));
        slots.insert(doc_key, Rc::downgrade(&table));
        table
    })
}

/// Prepare `root`'s subtree for a discard, in one walk (issue #732).
///
/// Every node visited loses its minting record (the discard is about to
/// retire it). With `owner = Some(s)`, a descendant recorded against a scope
/// that is not `s` or descended from it — one the render was handed rather
/// than built — is pushed to `captured` instead (a descendant with no record
/// at all, minted by raw backend access, goes with the owned node above it): its
/// record is kept and its subtree not entered, and the caller detaches it
/// before discarding `root`, so it can be shown again. With `None`, everything
/// under `root` is purged and nothing is captured.
///
/// Bounded by the subtree being discarded, minus what is captured.
pub(crate) fn sweep_for_discard(
    root: &NodeHandle,
    owner: Option<ScopeId>,
    captured: &mut Vec<NodeHandle>,
) {
    let Some(table) = ancestry_for(root.doc_key()) else {
        return;
    };
    let Some(doc) = root.accessed_doc() else {
        return;
    };
    let doc = doc.borrow();
    let mut table = table.borrow_mut();
    // Siblings are mostly minted by one scope (a row and its text), so the
    // last answer and the references owed to the last scope are kept.
    let mut last_answer: Option<(ScopeId, bool)> = None;
    let mut owed: Option<(ScopeId, i64)> = None;
    let mut stack = vec![root.node_id()];
    let mut is_root = true;
    while let Some(id) = stack.pop() {
        let minted = table.minted_by.remove(&id);
        let record = minted.map(Minted::scope);
        if !is_root && let Some(owner) = owner {
            let owned = match (record, last_answer) {
                // No record: raw backend access (the editor view,
                // `parse_html`). It belongs to the owned node above it, as
                // every nested node did before #732.
                (None, _) => true,
                (Some(scope), Some((last, answer))) if last == scope => answer,
                (Some(scope), _) => {
                    let answer = table.descends_from(scope, owner);
                    last_answer = Some((scope, answer));
                    answer
                }
            };
            if !owned {
                if let Some(minted) = minted {
                    table.minted_by.insert(id, minted);
                    // The caller detaches it next, possibly after disposing
                    // the scope that built it: file it now (issue #1508).
                    if let Some(keeper) = table.live_keeper(minted.scope()) {
                        let orphan = Orphan {
                            node: id,
                            minted,
                            owner: minted.scope(),
                            doomed: true,
                        };
                        table.file(keeper, orphan);
                    }
                }
                captured.push(NodeHandle::new(id, root.doc.clone()));
                continue;
            }
        }
        is_root = false;
        if let Some(scope) = record {
            match &mut owed {
                Some((last, n)) if *last == scope => *n += 1,
                _ => {
                    if let Some((last, n)) = owed.replace((scope, 1)) {
                        table.release(last, n);
                    }
                }
            }
        }
        stack.extend(doc.get_children(id));
    }
    if let Some((last, n)) = owed {
        table.release(last, n);
    }
}

/// Forget the minting records of everything under `root`, not `root` itself —
/// what `set_inner_html` replaces.
pub(crate) fn purge_descendants(root: &NodeHandle) {
    let Some(table) = ancestry_for(root.doc_key()) else {
        return;
    };
    let Some(doc) = root.accessed_doc() else {
        return;
    };
    let doc = doc.borrow();
    let mut table = table.borrow_mut();
    let mut stack = doc.get_children(root.node_id());
    while let Some(id) = stack.pop() {
        table.purge(id);
        stack.extend(doc.get_children(id));
    }
}

/// The children a text write over `node` is about to detach that `node`'s own
/// render built, with the scope they will be filed under (issue #1487).
///
/// A child counts when its minting scope is the scope that minted `node`, or
/// descends from it — the question a hide asks of a branch's content
/// ([`sweep_for_discard`]). Any other child was handed to that render (a
/// captured handle, a cache scope's node) or minted by raw backend access, and
/// is only detached, as every child is.
///
/// `None`, asking the backend nothing, when `node` has no minting record or is
/// a text node (every reactive `{|| text}`), and when neither its minting
/// scope nor any ancestor of it is still alive: nothing would ever collect
/// what was filed.
pub(crate) fn orphans_at_stake(
    node: &NodeHandle,
    doc: &Rc<RefCell<dyn DomDocument>>,
) -> Option<(ScopeId, Vec<Orphan>)> {
    let table = ancestry_for(doc.borrow().doc_key())?;
    let table = table.borrow();
    let minted = *table.minted_by.get(&node.node_id())?;
    if minted.is_text() {
        return None;
    }
    let owner = minted.scope();
    let keeper = table.live_keeper(owner)?;
    let children = doc.borrow().get_children(node.node_id());
    let built: Vec<Orphan> = children
        .into_iter()
        .filter_map(|child| {
            let minted = *table.minted_by.get(&child)?;
            table
                .descends_from(minted.scope(), owner)
                .then_some(Orphan {
                    node: child,
                    minted,
                    owner,
                    doomed: false,
                })
        })
        .collect();
    (!built.is_empty()).then_some((keeper, built))
}

/// File what [`orphans_at_stake`] found under its scope, after the text write
/// (issue #1487). Only the ones the write actually took out: `rinch-dom`
/// writes an element's lone text child in place.
///
/// Nothing is discarded here. Each orphan stays a node, re-insertable through
/// any handle to it, until the scope it is filed under goes
/// ([`discard_filed_orphans`]).
pub(crate) fn file_orphans(node: &NodeHandle, at_stake: Option<(ScopeId, Vec<Orphan>)>) {
    let Some((keeper, mut built)) = at_stake else {
        return;
    };
    let Some(doc) = node.doc.upgrade() else {
        return;
    };
    {
        let doc = doc.borrow();
        built.retain(|o| doc.parent_node(o.node).is_none());
    }
    if built.is_empty() {
        return;
    }
    let Some(table) = ancestry_for(doc.borrow().doc_key()) else {
        return;
    };
    let mut table = table.borrow_mut();
    for orphan in built {
        table.file(keeper, orphan);
    }
}

/// File a node [`NodeHandle::remove`] just detached under the scope that
/// minted it — or, if that scope is gone, its nearest live ancestor — to be
/// discarded when that scope goes if nothing has put it back by then (issue
/// #1508).
///
/// `remove()` promises a re-insertable node (#719), and it still is one for
/// as long as the scope that built it lives: any insertion verb unfiles it
/// ([`unfile`]). What changes is the end: a node its minting scope built and
/// nobody put back is in no subtree, so no hide could ever walk to it, and it
/// stayed in the backend's node table and the minting table for the life of
/// the document. A node with no minting record (raw backend access) or
/// whose scope chain has no live scope left is not filed.
pub(crate) fn file_removed(node: &NodeHandle, doc_key: u64) {
    let Some(table) = ancestry_for(doc_key) else {
        return;
    };
    let mut table = table.borrow_mut();
    let Some(&minted) = table.minted_by.get(&node.node_id()) else {
        return;
    };
    let owner = minted.scope();
    let Some(keeper) = table.live_keeper(owner) else {
        return;
    };
    table.file(
        keeper,
        Orphan {
            node: node.node_id(),
            minted,
            owner,
            doomed: false,
        },
    );
}

/// Count, and once per node per document emit a `tracing` warning for, an
/// insertion verb handed a node the backend has retired (issues #733, #1456).
///
/// The backend drops such an insertion, so whatever the node was is not shown.
/// The usual way to get here is a cache handing back a subtree that was
/// discarded under it — built through a row's or branch's own scope, so the
/// helper released it the first time the row left — whether the closure
/// returns it or nests it in markup it builds fresh. Asked at every
/// `NodeHandle` insertion verb (`append_child`, `insert_before`,
/// `insert_after`, `replace_with`), so the nested shape is seen too.
///
/// Every such insertion is counted ([`__retired_insertions`](super::__retired_insertions)).
/// The warning is emitted once per `(document, node)`, for the first
/// [`RETIRED_WARNINGS`] nodes of each document; a document with no
/// `RenderScope` (raw backend use) is counted and not logged.
///
/// It is a `tracing::warn!`, seen only where a subscriber is installed: the
/// desktop shell installs one (and since issue #723 `rinch-dom` retires what it
/// discards, so the warning fires there); `rinch-web` installs none (issue
/// #1455) and neither does a `cargo test` run.
pub(crate) fn note_retired_insertion(doc: &dyn DomDocument, node: NodeId) {
    if !doc.is_retired(node) {
        return;
    }
    let _ = RETIRED_INSERTS.try_with(|c| c.set(c.get() + 1));
    let Some(table) = ancestry_for(doc.doc_key()) else {
        return;
    };
    let first = {
        let Ok(mut table) = table.try_borrow_mut() else {
            return;
        };
        table.warned.len() < RETIRED_WARNINGS && table.warned.insert(node, ()).is_none()
    };
    if first {
        let _ = RETIRED_WARNED.try_with(|c| c.set(c.get() + 1));
        tracing::warn!(
            "rinch: node {node:?} was inserted after it had been discarded, so nothing is \
             shown for it. A subtree that is built once and handed back from a cache must \
             not be built through the scope a `for` / `if` / `match` / component closure is \
             given: that scope owns it, and it was released when the row or branch last \
             went away. Build it with `scope.build_cached(..)` and keep the `Cached` it \
             returns, or build it outside the closure (issues #733, #1454)."
        );
    }
}

/// Take `node` off the orphans a text write filed, because an insertion verb
/// is putting it into a tree (issue #1487): from then on it is wherever it was
/// put, like any node, and the scope's end does not reach for it. One `Cell`
/// read while nothing is filed on the thread.
pub(crate) fn unfile(node: &NodeHandle) {
    if FILED.try_with(Cell::get).unwrap_or(0) == 0 {
        return;
    }
    let Some(table) = ancestry_for(node.doc_key()) else {
        return;
    };
    let mut table = table.borrow_mut();
    if let Some((keeper, _)) = table.filed.remove(&node.node_id()) {
        let _ = FILED.try_with(|c| c.set(c.get().saturating_sub(1)));
        if let Some(set) = table.orphans.get_mut(&keeper) {
            set.remove(&node.node_id());
        }
    }
}

/// Discard the text-write orphans filed under `scope` that are still what
/// they were: detached, not retired, and with the minting record they had
/// (issue #1487). One put back through a `NodeHandle` insertion verb was
/// unfiled then ([`unfile`]); the checks here catch what bypassed those
/// verbs — a raw backend insertion, after which the node may have been
/// discarded, freed, or had its id re-issued.
///
/// Nothing can show the rest again: they are under no root, so no hide walks
/// to them. A captured handle nested inside one is detached first and kept,
/// as on a hide, with no child observer told: everything such an observer
/// could patch is being retired.
fn discard_filed_orphans(
    doc: &Weak<RefCell<dyn DomDocument>>,
    ancestry: &AncestryRef,
    nodes: IdMap<NodeId, ()>,
) {
    let orphans: Vec<Orphan> = {
        let mut table = ancestry.borrow_mut();
        nodes
            .into_keys()
            .filter_map(|n| table.filed.remove(&n).map(|(_, o)| o))
            .collect()
    };
    let _ = FILED.try_with(|c| c.set(c.get().saturating_sub(orphans.len())));
    let Some(live) = doc.upgrade() else {
        return;
    };
    // A scope dropped while its document is borrowed (from inside a backend
    // call) cannot discard through it; what it filed is left in the document,
    // as everything was before #1487.
    if live.try_borrow_mut().is_err() {
        return;
    }
    for orphan in orphans {
        let current = ancestry.borrow().minted_by.get(&orphan.node).copied();
        let still = current == Some(orphan.minted) && {
            let d = live.borrow();
            (orphan.doomed || d.parent_node(orphan.node).is_none()) && !d.is_retired(orphan.node)
        };
        if !still {
            continue;
        }
        let handle = NodeHandle::new(orphan.node, doc.clone());
        let mut captured = Vec::new();
        sweep_for_discard(&handle, Some(orphan.owner), &mut captured);
        super::late_child::without_notifications(|| {
            for kept in captured {
                kept.remove();
            }
        });
        handle.discard_swept();
    }
}

/// **Test-only.** How many nodes the ancestry tables of every document with a
/// live `RenderScope` on this thread currently record a minting scope for.
#[doc(hidden)]
pub fn __minted_by_len() -> usize {
    DOC_ANCESTRY.with(|slots| {
        slots
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .map(|t| t.borrow().minted_by.len())
            .sum()
    })
}

/// `(retired insertions, warnings logged)` on this thread (issue #1456).
pub(crate) fn __retired_insertion_counts() -> (u64, usize) {
    (
        RETIRED_INSERTS.with(Cell::get),
        RETIRED_WARNED.with(Cell::get),
    )
}

/// **Test-only.** How many text-write orphans (issue #1487) are filed on this
/// thread, waiting for their scopes to go.
#[doc(hidden)]
pub fn __filed_orphans() -> usize {
    FILED.with(Cell::get)
}

/// **Test-only.** How many scope entries those tables hold — live scopes, and
/// dropped ones something still refers to.
#[doc(hidden)]
pub fn __scope_parents_len() -> usize {
    DOC_ANCESTRY.with(|slots| {
        slots
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .map(|t| t.borrow().scopes.len())
            .sum()
    })
}

/// **Test-only.** How many per-document slots the ancestry tables hold, live or
/// dead (issue #732): a dropped document must leave none behind.
#[doc(hidden)]
pub fn __doc_table_slots() -> usize {
    DOC_ANCESTRY.with(|slots| slots.borrow().len())
}

/// Context for building DOM trees with automatic effect tracking.
///
/// RenderScope provides:
/// - DOM node creation methods that return [`NodeHandle`]s
/// - Effect registration for reactive bindings
/// - Cleanup tracking for proper disposal
///
/// # Lifecycle
///
/// When a RenderScope is dropped, all effects created within it are disposed,
/// and any cleanup functions are called.
pub struct RenderScope {
    /// Weak reference to the document.
    doc: Weak<RefCell<dyn DomDocument>>,
    /// The parent node for new children.
    parent_id: NodeId,
    /// Node ids this scope minted, in creation order (issue #719).
    ///
    /// This is **ownership of nodes**, the same rule #141 PR4 gave signals and
    /// effects: a node the scope created belongs to it, and a node handed to the
    /// scope from outside does not. It is what lets a branch helper tell a
    /// subtree it built — which nothing can ever show again once the branch
    /// flips — from a *captured* `NodeHandle` the caller may re-show, without
    /// guessing. See [`RenderScope::created`].
    created: Vec<NodeId>,
    /// Effects created within this scope (for future direct tracking).
    #[allow(dead_code)]
    effects: Vec<Effect>,
    /// Child scopes (for hierarchical cleanup).
    children: Vec<RenderScope>,
    /// The reactive scope for effect management **and cleanups** — see
    /// [`RenderScope::on_cleanup`]. Cleanups deliberately live here and not in a
    /// second list on `RenderScope`, so they run on drop as well as on dispose.
    reactive_scope: Scope,
    /// This scope's identity in its document's ancestry tables (issue #732).
    id: ScopeId,
    /// Nodes this scope has recorded in the tables and not yet settled onto
    /// its entry — settled when the scope drops (see `ScopeEntry::refs`).
    minted: i64,
    /// The document's ancestry tables. Every scope of a document holds them,
    /// so they live exactly as long as some `RenderScope` of that document.
    ancestry: AncestryRef,
    /// The owner of the code that **invoked** the component this scope renders,
    /// for a scope `reactive_component_dom` makes for one render (issue
    /// #3027); empty everywhere else. See [`caller_owner`](Self::caller_owner).
    caller_owner: crate::reactive::CreatorOwner,
}

impl RenderScope {
    /// Create a render scope with **no ancestry parent** (issue #732).
    ///
    /// Right for a document's root scope, a mount, or a test. **Not** right
    /// for a scope that builds nodes on behalf of another scope's render —
    /// a list row, a branch's content, a patch a container applies to a late
    /// child: use [`with_parent`](Self::with_parent) there, naming the scope
    /// whose content this is. A branch that hides discards everything its
    /// render built, and a node minted by a parentless scope is not something
    /// its render built — it is only detached, so inside a branch it leaks on
    /// every hide.
    ///
    /// Deliberately not defaulted from whichever scope happens to be rendering:
    /// that answer is wrong for content a helper builds later from an effect
    /// (nothing of the outer render is on the stack then), and it would claim a
    /// cache that builds its own content during a render as the render's — and
    /// discard it from under the cache.
    pub fn new(doc: Rc<RefCell<dyn DomDocument>>, parent_id: NodeId) -> Self {
        Self::with_parent(doc, parent_id, None)
    }

    /// Create a render scope whose nodes belong to `parent`'s render
    /// (issue #732). `None` is [`new`](Self::new).
    ///
    /// Name a parent only for content that lives and dies with that parent's
    /// render: the parent's hide discards it. Content that must outlive it (a
    /// cache) is built with [`new`](Self::new), or outside the render.
    ///
    /// Capture the parent's [`id`](Self::id) when you are handed its scope —
    /// a component's `render`, a helper's call — and pass that id to every
    /// scope you build for it, including from an effect or observer that runs
    /// much later: what matters is whose content this is, not what is on the
    /// stack when it is built. The scope may be dropped as soon as its nodes
    /// exist; they keep belonging to `parent`.
    pub fn with_parent(
        doc: Rc<RefCell<dyn DomDocument>>,
        parent_id: NodeId,
        parent: Option<ScopeId>,
    ) -> Self {
        let id = NEXT_SCOPE_ID.with(|c| {
            let id = c.get();
            c.set(id + 1);
            ScopeId(id)
        });
        let ancestry = ancestry_for_or_new(doc.borrow().doc_key());
        {
            let mut table = ancestry.borrow_mut();
            // A parent with no entry is gone and nothing refers to it, so
            // nothing alive can be asking whether it owns anything.
            let parent = parent.filter(|p| match table.scopes.get_mut(p) {
                Some(entry) => {
                    entry.refs += 1;
                    true
                }
                None => false,
            });
            table.scopes.insert(
                id,
                ScopeEntry {
                    parent,
                    alive: true,
                    refs: 0,
                },
            );
        }
        Self {
            doc: Rc::downgrade(&doc),
            parent_id,
            created: Vec::new(),
            effects: Vec::new(),
            children: Vec::new(),
            reactive_scope: Scope::new(),
            id,
            minted: 0,
            ancestry,
            caller_owner: crate::reactive::CreatorOwner::default(),
        }
    }

    /// A scope for content that must **outlive** this one — a cache filled
    /// from inside a row or branch (issue #733). **Prefer
    /// [`build_cached`](Self::build_cached)**, which is this plus
    /// [`build`](Self::build) with the node and the scope kept in one
    /// [`Cached`] whose drop evicts both (issue #1454).
    ///
    /// A `for` view, a branch closure or a `render_fn` is handed the scope of
    /// the row or branch being rendered, and everything built through that
    /// scope dies with it: its nodes are discarded when the row leaves, its
    /// effects, signals and event handlers are disposed. That is right for
    /// fresh markup and wrong for a subtree the closure builds once and hands
    /// back from a cache.
    ///
    /// The returned scope is on the same document and has **no ancestry
    /// parent** (it is [`RenderScope::new`]): nothing the row or branch does
    /// discards what it mints, including when the cached node sits inside
    /// markup the row built. It belongs to whoever keeps it, and with this
    /// low-level form the caller holds the node and the scope as two values:
    ///
    /// - **Build through [`build`](Self::build)**, which also makes the scope
    ///   the owner of signals, memos and event handlers created meanwhile.
    ///   Without it those belong to the row that happened to be rendering and
    ///   are freed when it leaves — silently: the node comes back, a write to
    ///   such a signal is a no-op, and nothing panics.
    /// - **Evicting is `scope.dispose()` and then `node.discard()`.** Discard
    ///   the node and keep the scope, and its effects go on running against a
    ///   node the backend no longer holds. Drop the scope while the node is
    ///   detached, and the node is discarded with it (issue #1508); drop it
    ///   while the node is shown, and the node stays, inert, until something
    ///   discards it.
    ///
    /// A subtree built *outside* the closure and captured by it needs none of
    /// this; it was never the row's.
    pub fn cache_scope(&self) -> RenderScope {
        RenderScope::new(self.doc().expect("Document dropped"), self.parent_id)
    }

    /// Run `f` with this scope as the one that owns what `f` creates: nodes
    /// and effects (as always, through the `&mut RenderScope` it is handed)
    /// **and** the signals, memos, stores and event handlers it creates
    /// (issue #733).
    ///
    /// The second half is the point. Reactive ownership follows the *ambient*
    /// owner, and inside a `for` view or a branch closure that is the row or
    /// branch being rendered — so content built through another scope, a
    /// [`cache_scope`](Self::cache_scope) above all, would otherwise have its
    /// nodes outlive the row while its `Signal::new` and `onclick` did not.
    pub fn build<R>(&mut self, f: impl FnOnce(&mut RenderScope) -> R) -> R {
        let _owner = self.push_owner();
        f(self)
    }

    /// Build a subtree that must **outlive** this scope — a cache filled from
    /// inside a `for` view, a branch closure or a `render_fn` — and get back
    /// its one owner (issues #733, #1454).
    ///
    /// `f` runs through a fresh [`cache_scope`](Self::cache_scope) under
    /// [`build`](Self::build), so the nodes, effects, signals, memos and event
    /// handlers it makes all belong to the returned [`Cached`], not to the row
    /// or branch being rendered. Keep the `Cached`, hand back
    /// [`Cached::node`] whenever the key comes back, and **drop the `Cached`
    /// to evict**: its scope is disposed (cleanups first, while the node is
    /// still live) and its node discarded, shown or not. Dropping a
    /// `HashMap<K, Cached>` — what happens when the component that owns the
    /// cache unmounts — evicts every entry.
    ///
    /// ```ignore
    /// let cache: Rc<RefCell<HashMap<u32, Cached>>> = Rc::default();
    /// move |id: u32, s: &mut RenderScope| {
    ///     if let Some(hit) = cache.borrow().get(&id) {
    ///         return hit.node();
    ///     }
    ///     let entry = s.build_cached(|__scope| rsx! { article { {id.to_string()} } });
    ///     let row = entry.node();
    ///     cache.borrow_mut().insert(id, entry);
    ///     row
    /// }
    /// ```
    pub fn build_cached(&self, f: impl FnOnce(&mut RenderScope) -> NodeHandle) -> Cached {
        let mut scope = self.cache_scope();
        let node = scope.build(f);
        Cached { node, scope }
    }

    /// This scope's [`ScopeId`] — the `parent` to pass to
    /// [`with_parent`](Self::with_parent) for a scope that builds content on
    /// this one's behalf.
    pub fn id(&self) -> ScopeId {
        self.id
    }

    /// The owner the handlers the caller wrote are run under (issues #3027,
    /// #3030): `rsx!` binds it as `__rinch_caller_owner` in a re-rendering
    /// component's render, for that component's `on*` props and the handlers
    /// among its children (see `rinch_core::reactive::CallerHandler`).
    ///
    /// A component with a reactive prop is rebuilt, struct and all, inside a
    /// scope of its own for each render, and that scope is disposed by the
    /// next one. The handler props are not that render's: the caller wrote
    /// them, and a callback runs under the owner it was created under, so
    /// they run under the caller's owner, captured when the component was
    /// first placed (or handed on by an enclosing re-rendering component,
    /// `reactive_component_dom_for_caller`). Everywhere else this is empty
    /// and runs its closure under the ambient owner, which already is the
    /// caller's.
    #[doc(hidden)]
    pub fn caller_owner(&self) -> crate::reactive::CreatorOwner {
        self.caller_owner.clone()
    }

    /// Set what [`caller_owner`](Self::caller_owner) answers.
    #[doc(hidden)]
    pub fn set_caller_owner(&mut self, owner: crate::reactive::CreatorOwner) {
        self.caller_owner = owner;
    }

    /// Whether this scope minted `node` (issue #719).
    ///
    /// The question a reactive branch helper asks of its content root on a
    /// hide: **did my branch closure build this, or was it handed to me?** A
    /// root this scope created can never be shown again once the branch flips,
    /// so it is released ([`NodeHandle::discard`]); one it did not create is
    /// the caller's, may come back on the next show, and is only detached
    /// ([`NodeHandle::remove`]).
    ///
    /// Inside a root it built, the helper asks a wider question of every
    /// descendant — minted by this scope *or a scope descended from it* (a
    /// `for` row, a nested branch, a late patch; issue #732) — and detaches
    /// whatever is not, so a captured handle nested in branch-built markup
    /// (`if open { div { {panel} } }`) survives the discard. That walk is
    /// `sweep_for_discard`, run before the scope is disposed.
    ///
    /// **The verb is chosen before the scope is disposed**, so a cleanup that
    /// re-parents a scope-built node while disposal runs cannot rescue it: the
    /// node was already recorded as the helper's and is released a moment later.
    /// That ordering is deliberate — disposal runs user code, and the ownership
    /// answer has to be the one that was true when the branch rendered — but it
    /// means "move this node somewhere safe in `on_cleanup`" is not a supported
    /// escape. Build it outside the closure and hand it in instead.
    ///
    /// And it answers for nodes **in a subtree**. A node this scope minted and
    /// attached to nothing is reached by no walk at all — the `<template>` an
    /// `rsx!` component site builds its children in is exactly that, which is
    /// why [`release_scratch_container`](super::release_scratch_container)
    /// exists.
    ///
    /// Linear over the ids the scope minted. A branch scope holds one render's
    /// worth, and the root is almost always its first — this is not a hot-path
    /// lookup, it runs once per node per branch flip.
    pub fn created(&self, node: NodeId) -> bool {
        self.created.contains(&node)
    }

    /// Record a node this scope just minted. See [`created`](Self::created).
    fn own(&mut self, id: NodeId) -> NodeId {
        self.own_as(id, false)
    }

    /// [`own`](Self::own) for a text node, recorded as one (issue #1487).
    fn own_text(&mut self, id: NodeId) -> NodeId {
        self.own_as(id, true)
    }

    fn own_as(&mut self, id: NodeId, text: bool) -> NodeId {
        self.created.push(id);
        let previous = self
            .ancestry
            .borrow_mut()
            .minted_by
            .insert(id, Minted::new(self.id, text));
        match previous.map(Minted::scope) {
            // Already ours (an id reused without a purge): counted once.
            Some(scope) if scope == self.id => {}
            Some(scope) => {
                self.minted += 1;
                self.ancestry.borrow_mut().release(scope, 1);
            }
            None => self.minted += 1,
        }
        id
    }

    /// Get the document reference.
    fn doc(&self) -> Option<Rc<RefCell<dyn DomDocument>>> {
        self.doc.upgrade()
    }

    /// Create a new element and return a handle to it.
    #[doc(hidden)]
    pub fn create_element(&mut self, tag: &str) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let node_id = doc.borrow_mut().create_element(tag);
        NodeHandle::new(self.own(node_id), self.doc.clone())
    }

    /// Create a new text node and return a handle to it.
    #[doc(hidden)]
    pub fn create_text(&mut self, text: &str) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let node_id = doc.borrow_mut().create_text(text);
        NodeHandle::new(self.own_text(node_id), self.doc.clone())
    }

    /// Create a reactive text node wrapped in a span with a tracking ID.
    ///
    /// Returns `(container_handle, reactive_id)` where:
    /// - `container_handle` is the span element that should be appended to the parent
    /// - `reactive_id` is the unique ID for tracking this reactive text node
    #[doc(hidden)]
    pub fn create_reactive_text(&mut self, initial_text: &str) -> (NodeHandle, usize) {
        let reactive_id = next_reactive_id();
        let doc = self.doc().expect("Document dropped");

        // Create a span wrapper with the reactive ID attribute
        let span_id = doc.borrow_mut().create_element("span");
        let span = NodeHandle::new(self.own(span_id), self.doc.clone());
        span.set_attribute("data-rid-reactive", &reactive_id.to_string());
        span.set_attribute("style", "display:contents"); // Invisible wrapper

        // Create the text node inside the span
        let text_id = doc.borrow_mut().create_text(initial_text);
        self.own_text(text_id);
        doc.borrow_mut().append_child(span_id, text_id);

        tracing::debug!(
            "Created reactive text: id={}, initial='{}', span_id={:?}",
            reactive_id,
            if initial_text.len() > 20 {
                &initial_text[..20]
            } else {
                initial_text
            },
            span_id
        );

        (span, reactive_id)
    }

    /// Create a comment node (useful as a placeholder/marker).
    #[doc(hidden)]
    pub fn create_comment(&mut self, text: &str) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let node_id = doc.borrow_mut().create_comment(text);
        NodeHandle::new(self.own(node_id), self.doc.clone())
    }

    /// Make this scope the ambient owner until the returned guard drops.
    ///
    /// Resources created while the guard is live — signals, memos, effects,
    /// event handlers — are attributed to this scope (issue #141). The render
    /// sites wrap exactly the user render call:
    ///
    /// ```ignore
    /// let node = { let _owner = child_scope.push_owner(); view(&item, &mut child_scope) };
    /// ```
    ///
    /// It says nothing about node ownership (issue #732): that is the parent
    /// a scope is given at construction ([`RenderScope::with_parent`]).
    ///
    /// Takes `&self` and returns a lifetime-free guard, so the `&mut` borrow of
    /// the same scope on the next line is still legal.
    #[doc(hidden)]
    pub fn push_owner(&self) -> crate::reactive::OwnerGuard {
        self.reactive_scope.push_owner()
    }

    /// What this scope owns. See [`OwnedCounts`](crate::reactive::OwnedCounts).
    #[doc(hidden)]
    pub fn owned_counts(&self) -> crate::reactive::OwnedCounts {
        self.reactive_scope.owned_counts()
    }

    /// A non-owning reference to this scope's reactive scope, for comparison
    /// and diagnostics. See [`Owner`](crate::reactive::Owner).
    #[doc(hidden)]
    pub fn owner(&self) -> crate::reactive::Owner {
        self.reactive_scope.owner()
    }

    /// Create a child scope for nested rendering.
    ///
    /// Child scopes are cleaned up when the parent scope is disposed.
    ///
    /// # Warning
    ///
    /// Resources created through the returned `&mut` are attributed to the
    /// **ambient** owner — normally the parent — not to the child, because the
    /// returned reference outlives any guard this method could hand back. Its
    /// only caller is a test; prefer [`RenderScope::with_parent`] plus
    /// [`push_owner`](RenderScope::push_owner).
    #[doc(hidden)]
    pub fn child_scope(&mut self, parent: &NodeHandle) -> &mut RenderScope {
        let scope = RenderScope::with_parent(
            self.doc().expect("Document dropped"),
            parent.node_id,
            Some(self.id),
        );
        self.children.push(scope);
        self.children.last_mut().unwrap()
    }

    /// Create an effect that runs when its dependencies change.
    ///
    /// The effect is stored in this scope's reactive scope. When the scope
    /// is disposed, the effect will be disposed as well, preventing memory
    /// leaks and stale effects trying to update removed DOM nodes.
    pub fn create_effect<F: FnMut() + 'static>(&mut self, f: F) {
        let effect = Effect::new(f);
        // Store effect in this scope - will be disposed when scope is disposed
        self.reactive_scope.add_effect(effect);
    }

    /// Adopt an already-created effect into this scope.
    ///
    /// The effect will be disposed when this scope is disposed.
    pub fn create_effect_from(&mut self, effect: Effect) {
        self.reactive_scope.add_effect(effect);
    }

    /// Create a deferred effect that doesn't run immediately.
    pub fn create_effect_deferred<F: FnMut() + 'static>(&mut self, f: F) {
        let effect = Effect::new_deferred(f);
        self.reactive_scope.add_effect(effect);
    }

    /// Register a cleanup function to run when this scope is disposed.
    ///
    /// Delegates to the reactive [`Scope`], which runs its cleanups from its own
    /// `Drop` as well as from `dispose()`. Keeping a second list on `RenderScope`
    /// meant cleanups were lost on every drop-only teardown, because
    /// `Drop for RenderScope` does nothing and only the by-value `dispose()`
    /// drained that list (issue #141).
    pub fn on_cleanup<F: FnOnce() + 'static>(&mut self, f: F) {
        self.reactive_scope.on_cleanup(f);
    }

    /// Get a handle to the parent node.
    pub fn parent(&self) -> NodeHandle {
        NodeHandle::new(self.parent_id, self.doc.clone())
    }

    /// Get a weak reference to the document for creating NodeHandles.
    pub fn doc_weak(&self) -> Weak<RefCell<dyn DomDocument>> {
        self.doc.clone()
    }

    /// Get a handle to the document root element (html).
    ///
    /// Useful for resetting scroll position on the root element.
    pub fn root_handle(&self) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let root_id = doc.borrow().root();
        NodeHandle::new(root_id, self.doc.clone())
    }

    /// Get a handle to the body element.
    ///
    /// Useful for resetting scroll position on the body element.
    pub fn body_handle(&self) -> NodeHandle {
        let doc = self.doc().expect("Document dropped");
        let body_id = doc.borrow().body();
        NodeHandle::new(body_id, self.doc.clone())
    }

    /// Reset scroll position on root (html) and body elements to zero.
    ///
    /// This is useful for fixed-position overlays (drawers, modals) that need
    /// to appear at the top of the viewport regardless of current scroll state.
    /// Call this when opening such overlays.
    pub fn reset_document_scroll(&self) {
        self.root_handle().set_scroll_top(0.0);
        self.body_handle().set_scroll_top(0.0);
    }

    /// Register a click event handler and return a handler ID.
    ///
    /// The handler will be invoked when the element with the corresponding
    /// `data-rid` attribute is clicked.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_handler(|| {
    ///     println!("Button clicked!");
    /// });
    /// element.set_attribute("data-rid", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_handler<F: Fn() + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_handler(std::rc::Rc::new(callback))
    }

    /// Register an input event handler and return a handler ID.
    ///
    /// The handler will be invoked when the element with the corresponding
    /// `data-oninput` attribute receives input, passing the new value.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_input_handler(|value| {
    ///     println!("Input value: {}", value);
    /// });
    /// element.set_attribute("data-oninput", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_input_handler<F: Fn(String) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_input_handler(crate::events::InputCallback::new(callback))
    }

    /// Register a file-drop event handler and return its ID.
    ///
    /// The handler receives the list of file paths dropped from the OS.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_file_drop_handler(|paths| {
    ///     println!("Dropped files: {:?}", paths);
    /// });
    /// element.set_attribute("data-onfiledrop", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_file_drop_handler<F: Fn(Vec<std::path::PathBuf>) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_file_drop_handler(crate::events::FileDropCallback::new(callback))
    }

    /// Register an `ondropfiles` handler (issue #1771) and return its id: the
    /// files dropped from the OS onto an element carrying `data-ondropfiles`,
    /// as [`LocalFile`](crate::file::LocalFile)s. While it runs,
    /// [`get_click_context`](crate::events::get_click_context) holds the drop
    /// point and that element's box, on the desktop and on the web (#1822).
    #[doc(hidden)]
    pub fn register_files_drop_handler<F: Fn(Vec<crate::file::LocalFile>) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_files_drop_handler(callback)
    }

    /// Register a scroll event handler and return its ID.
    ///
    /// The handler receives a [`ScrollEvent`](crate::events::ScrollEvent)
    /// carrying the container's offset on both axes.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let handler_id = scope.register_scroll_handler(|ev| {
    ///     println!("Scrolled to: {}, {}", ev.scroll_top, ev.scroll_left);
    /// });
    /// element.set_attribute("data-onscroll", &handler_id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_scroll_handler<F: Fn(crate::events::ScrollEvent) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_scroll_handler(crate::events::ScrollCallback::new(callback))
    }

    /// Register an `onscrollsnapchange` or `onscrollsnapchanging` handler
    /// (issue #3694) and return its ID, for the element's
    /// `data-onscrollsnapchange` / `data-onscrollsnapchanging` attribute. The
    /// handler receives the [`SnapEvent`](crate::events::SnapEvent).
    #[doc(hidden)]
    pub fn register_snap_handler<F: Fn(crate::events::SnapEvent) + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_snap_handler(crate::events::SnapCallback::new(callback))
    }

    /// Register an element key handler (`onkeydown` / `onkeyup`, issue
    /// #1678) and return its ID. The callback answers whether it consumed the
    /// key — see [`KeyCallback`](crate::events::KeyCallback).
    ///
    /// ```ignore
    /// let id = scope.register_key_handler(|k| k.key == "Enter" && !k.shift);
    /// element.set_attribute("data-onkeydown", &id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_key_handler<F: Fn(&crate::events::KeyEventData) -> bool + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_key_handler(crate::events::KeyCallback::new(callback))
    }

    /// Register an element wheel handler (`onwheel`) and return its ID. The
    /// callback answers whether it consumed the wheel — see
    /// [`WheelCallback`](crate::events::WheelCallback).
    ///
    /// ```ignore
    /// let id = scope.register_wheel_handler(|w| w.modifiers.ctrl);
    /// element.set_attribute("data-onwheel", &id.to_string());
    /// ```
    #[doc(hidden)]
    pub fn register_wheel_handler<F: Fn(&crate::events::WheelEvent) -> bool + 'static>(
        &mut self,
        callback: F,
    ) -> crate::events::EventHandlerId {
        crate::events::register_wheel_handler(crate::events::WheelCallback::new(callback))
    }

    /// Dispose of this scope and all child scopes.
    ///
    /// Equivalent to dropping it: cleanups and effects both live on
    /// `reactive_scope`, whose own `Drop` disposes it. This exists for callers
    /// that want teardown to happen at a definite point — which matters more
    /// than it looks, because disposal now *frees* the scope's signals, memos
    /// and event handlers rather than merely stopping its effects (issue #141),
    /// so doing it before the surrounding DOM is torn down rather than after is
    /// the difference between cleanups patching live nodes and patching a
    /// corpse.
    pub fn dispose(mut self) {
        self.dispose_in_place();
    }

    /// [`dispose`](RenderScope::dispose) for callers that hold only `&mut` —
    /// notably a `RenderScope` living inside a shared `Rc<RefCell<_>>`, where the
    /// by-value form is unreachable.
    ///
    /// Prefer the by-value form: it proves at the type level that nothing else
    /// can observe the scope while its cleanups run.
    pub fn dispose_in_place(&mut self) {
        // Emptied before any child is disposed, so a child's teardown cannot
        // observe (or re-enter) a half-drained list.
        for child in std::mem::take(&mut self.children) {
            child.dispose();
        }

        // Disposes effects and runs cleanups (see `on_cleanup`).
        self.reactive_scope.dispose();
    }
}

impl Drop for RenderScope {
    fn drop(&mut self) {
        // `children` are `RenderScope`s that drop recursively, and effects +
        // cleanups belong to `reactive_scope`, whose `Drop` calls its own
        // iterative `dispose()`. This is what makes `on_cleanup` fire on
        // drop-only teardown paths (issue #141).
        //
        // The scope's ancestry entry outlives it while its nodes are still
        // recorded or a child entry names it (issue #732): settle its mints
        // onto the entry and let the count decide.
        //
        // First, the nodes filed under this scope — children a text write
        // detached (issue #1487) and nodes `remove()` detached (issue #1508):
        // once it is gone nothing collects them. Its cleanups run before they
        // go, as a branch's run before its content is discarded, so a cleanup
        // still sees its own node — and a node a cleanup removes is filed
        // here too, while the scope still counts as alive. Discarding one can
        // detach a captured node whose nearest live scope is this one, which
        // files it here again, hence the loop (bounded: each pass retires
        // what it takes).
        // A scope held in a `thread_local!` drops at thread exit, possibly
        // after the locals disposal reads: the thread is ending, so there is
        // nothing to release (as `ScopeInner`'s own `Drop` decides).
        if !crate::reactive::disposal_available() {
            return;
        }
        self.dispose_in_place();
        for _ in 0..64 {
            let filed = self
                .ancestry
                .try_borrow_mut()
                .ok()
                .and_then(|mut t| t.orphans.remove(&self.id));
            let Some(filed) = filed else {
                break;
            };
            discard_filed_orphans(&self.doc, &self.ancestry, filed);
        }
        let Ok(mut table) = self.ancestry.try_borrow_mut() else {
            debug_assert!(
                false,
                "a RenderScope dropped while its ancestry table was borrowed"
            );
            return;
        };
        let Some(entry) = table.scopes.get_mut(&self.id) else {
            return;
        };
        entry.alive = false;
        entry.refs += self.minted;
        if entry.refs <= 0 {
            let parent = entry.parent;
            table.scopes.remove(&self.id);
            if let Some(parent) = parent {
                table.release(parent, 1);
            }
        }
    }
}

/// A cached subtree and the scope that owns everything built with it — one
/// value, made by [`RenderScope::build_cached`] (issue #1454).
///
/// The node and the scope cannot be separated, so they cannot be released out
/// of step: **dropping a `Cached` evicts it**. The drop disposes the scope —
/// its effects stop, its signals, memos and handlers are freed, its cleanups
/// run while the node is still live — and then discards the node, detaching it
/// if it is shown. Treat every handle to the node as dead afterwards.
///
/// Dropped while its document is borrowed (from inside a backend call), the
/// scope is still disposed, and the node is left in the document.
pub struct Cached {
    node: NodeHandle,
    scope: RenderScope,
}

impl Cached {
    /// The cached subtree's root: what a `for` view or branch closure hands
    /// back on every hit. A clone of the handle; the `Cached` keeps owning it.
    pub fn node(&self) -> NodeHandle {
        self.node.clone()
    }

    /// The scope that owns the subtree, to build more into it later — an
    /// effect, a cleanup, a child — so that it lives and dies with the entry.
    pub fn scope(&mut self) -> &mut RenderScope {
        &mut self.scope
    }
}

impl std::fmt::Debug for Cached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cached")
            .field("node", &self.node.node_id())
            .field("scope", &self.scope.id())
            .finish()
    }
}

impl Drop for Cached {
    fn drop(&mut self) {
        // Held in a `thread_local!` and dropped at thread exit: nothing to
        // release (see `RenderScope`'s `Drop`).
        if !crate::reactive::disposal_available() {
            return;
        }
        self.scope.dispose_in_place();
        let free = self
            .node
            .doc
            .upgrade()
            .is_some_and(|doc| doc.try_borrow_mut().is_ok());
        if free {
            self.node.discard();
        }
    }
}

/// A list of **property writes** — text, attributes, inline style — applied
/// to a document in push order.
///
/// It is a plain queue: [`apply`](Self::apply) is one loop of
/// [`DomDocument`] calls and saves no layout work a run of
/// [`NodeHandle`] calls would not.
///
/// It carries no structural change (issue #756). Appending, inserting,
/// removing and replacing nodes belong to [`NodeHandle`]'s
/// verbs (`append_child`, `insert_before`, `remove_child`, `replace_with`,
/// `remove`, `discard`), which are what tell a registered container
/// ([`on_child_inserted`](super::on_child_inserted),
/// [`on_child_removed`](super::on_child_removed)) that its children changed.
pub struct UpdateBatch {
    updates: Vec<DomUpdate>,
}

/// A single property write. See [`UpdateBatch`].
///
/// The `AppendChild`, `InsertBefore`, `RemoveChild` and `ReplaceNode`
/// variants were removed in #756: use the [`NodeHandle`]
/// verbs of the same names (`replace_with` for the last).
#[derive(Debug)]
pub enum DomUpdate {
    /// [`DomContent::set_text_content`](crate::dom::DomContent::set_text_content). On an **element** that replaces its
    /// children with one text node, as `NodeHandle::set_text` does — the one
    /// write here that can change a child list. `NodeHandle::set_text` tells a
    /// removal observer the children left; this route does not (issue #1440,
    /// see [`UpdateBatch::apply`]). Target a text node.
    SetText { node: NodeId, text: String },
    /// [`DomContent::set_attribute`](crate::dom::DomContent::set_attribute): the literal write.
    SetAttribute {
        node: NodeId,
        name: String,
        value: String,
    },
    /// [`DomContent::remove_attribute`](crate::dom::DomContent::remove_attribute).
    RemoveAttribute { node: NodeId, name: String },
    /// [`DomContent::set_style`](crate::dom::DomContent::set_style): one inline declaration, merged.
    SetStyle {
        node: NodeId,
        property: String,
        value: String,
    },
}

impl UpdateBatch {
    /// Create a new empty batch.
    pub fn new() -> Self {
        Self {
            updates: Vec::new(),
        }
    }

    /// Add an update to the batch.
    pub fn push(&mut self, update: DomUpdate) {
        self.updates.push(update);
    }

    /// Apply all updates to a document, in push order.
    ///
    /// Each arm is the [`DomDocument`] call of its name and nothing more, so
    /// two things a [`NodeHandle`] does are **not** done
    /// here:
    ///
    /// - **`SetAttribute` is the literal write**, not
    ///   `NodeHandle::write_attribute`: a boolean attribute given `"false"`
    ///   stays *present* (`disabled="false"` is disabled, issue #551). Push a
    ///   `RemoveAttribute` to turn one off.
    /// - **No pending effect is flushed first.** Inside an event handler a
    ///   `NodeHandle` call runs the effects queued so far before it touches
    ///   the document; this takes the document as the caller borrowed it.
    /// - **`SetText` over an element's children tells no removal observer**
    ///   ([`on_child_removed`](super::on_child_removed), issue #1440), where
    ///   `NodeHandle::set_text` does. It cannot: an observer edits the tree
    ///   through `NodeHandle`s, each of which borrows the document this
    ///   function is holding mutably for its caller. A container that counts
    ///   positions (`Stepper`) is therefore not re-derived; write over an
    ///   element's children with `NodeHandle::set_text`.
    pub fn apply(self, doc: &mut dyn DomDocument) {
        for update in self.updates {
            match update {
                DomUpdate::SetText { node, text } => {
                    doc.set_text_content(node, &text);
                }
                DomUpdate::SetAttribute { node, name, value } => {
                    doc.set_attribute(node, &name, &value);
                }
                DomUpdate::RemoveAttribute { node, name } => {
                    doc.remove_attribute(node, &name);
                }
                DomUpdate::SetStyle {
                    node,
                    property,
                    value,
                } => {
                    doc.set_style(node, &property, &value);
                }
            }
        }
    }

    /// Check if the batch is empty.
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty()
    }

    /// Get the number of updates in the batch.
    pub fn len(&self) -> usize {
        self.updates.len()
    }
}

impl Default for UpdateBatch {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod ancestry_tests {
    use super::*;
    use crate::dom::mock::MockDomDocument;

    fn doc() -> Rc<RefCell<dyn DomDocument>> {
        Rc::new(RefCell::new(MockDomDocument::new()))
    }

    /// A scope that minted nothing is still a link in its children's chains:
    /// dropping it must not drop its entry while a child entry names it, or
    /// what the child builds later stops belonging to the grandparent.
    #[test]
    fn a_dropped_scope_that_minted_nothing_still_links_its_child_to_the_owner() {
        let doc = doc();
        let body = doc.borrow().body();
        let mut owner = RenderScope::new(doc.clone(), body);
        let middle = RenderScope::with_parent(doc.clone(), body, Some(owner.id()));
        let mut child = RenderScope::with_parent(doc.clone(), body, Some(middle.id()));
        drop(middle);

        let root = owner.create_element("div");
        root.append_child(&child.create_element("i"));
        let mut captured = Vec::new();
        sweep_for_discard(&root, Some(owner.id()), &mut captured);
        assert!(
            captured.is_empty(),
            "the child's node was read as captured: the dropped middle scope's \
             entry went while the child still named it"
        );
    }

    /// An id recorded again without a purge in between (a backend that reuses
    /// ids, through a route that did not purge) moves the record to the new
    /// minting scope, and the old scope's entry lets go of it.
    #[test]
    fn a_reminted_id_releases_the_previous_minting_scope() {
        let doc = doc();
        let body = doc.borrow().body();
        // Keeps the document's tables alive across the two scopes below.
        let _anchor = RenderScope::new(doc.clone(), body);
        let before = __scope_parents_len();
        let mut first = RenderScope::new(doc.clone(), body);
        first.own(NodeId(1_000_000));
        drop(first);
        assert_eq!(
            __scope_parents_len(),
            before + 1,
            "precondition: a dropped scope's entry stays while its node is recorded"
        );
        let mut second = RenderScope::new(doc.clone(), body);
        second.own(NodeId(1_000_000));
        assert_eq!(
            __scope_parents_len(),
            before + 1,
            "the first scope's entry was kept for a record that no longer names it"
        );
        drop(second);
    }
}

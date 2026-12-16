//! RenderScope, UpdateBatch, and DomUpdate types.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::reactive::{Effect, Scope};

use super::traits::DomDocument;
use super::{NodeHandle, NodeId, next_reactive_id};

mod batch;
mod cached;
mod handlers;
mod nodes;
mod ownership;
mod teardown;

pub use batch::{DomUpdate, UpdateBatch};
pub use cached::Cached;
pub use ownership::{__doc_table_slots, __filed_orphans, __minted_by_len, __scope_parents_len};
pub(crate) use ownership::{
    __retired_insertion_counts, file_orphans, file_removed, note_retired_insertion,
    orphans_at_stake, purge_descendants, sweep_for_discard, unfile,
};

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
}

#[cfg(test)]
mod ancestry_tests;

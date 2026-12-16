//! Text selection callbacks, sync, snapshot, and text-selection requests.

use std::rc::Rc;

// ============================================================================
// Text Selection Callback
// ============================================================================

/// Actions for controlling native text selection.
#[derive(Debug, Clone)]
pub enum SelectionAction {
    /// Set selection with anchor and focus (both node ID + byte offset).
    Set {
        anchor_node: u64,
        anchor_offset: usize,
        focus_node: u64,
        focus_offset: usize,
    },
    /// Extend selection to a viewport point (for drag-to-select).
    ExtendToPoint { x: f32, y: f32 },
    /// Clear the selection.
    Clear,
    /// Query the current selection ranges. Returns Vec<(node_id, start_offset, end_offset)>.
    QueryRanges,
}

/// Type alias for the text selection callback.
/// Returns selection ranges for QueryRanges, empty vec otherwise.
pub type SelectionCallback = Rc<dyn Fn(SelectionAction) -> Vec<(u64, usize, usize)>>;

/// The per-document callback map (issue #478) — see
/// [`DocScopedSlotMap`](crate::reactive::DocScopedSlotMap).
type SelectionSlots =
    crate::reactive::DocScopedSlotMap<dyn Fn(SelectionAction) -> Vec<(u64, usize, usize)>>;

/// The per-document saved snapshot, on the same key (issue #478).
///
/// Its values are plain `Vec`s, not `Rc`s, so [`get_saved_selection`] and
/// [`clear_selection_snapshot`] cannot route through
/// [`read_doc_scoped_slot`](crate::reactive::read_doc_scoped_slot) /
/// [`clear_doc_scoped_slot`](crate::reactive::clear_doc_scoped_slot) and
/// instead hand-roll the same resolution rule — own entry first, ownerless
/// `None` entry as the fallback. The copies must stay in step with the shared
/// helpers; the fallback-arm pins in the test module hold each one.
///
/// Swept by document (#2797) by hand rather than as a
/// [`DocMap`](crate::DocMap): its key is `Option<u64>`, and the `None` entry
/// (saved outside any dispatch) belongs to no document.
struct SnapshotMap(std::collections::BTreeMap<Option<u64>, Vec<(u64, usize, usize)>>);

impl std::ops::Deref for SnapshotMap {
    type Target = std::collections::BTreeMap<Option<u64>, Vec<(u64, usize, usize)>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for SnapshotMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl crate::ForgetDoc for SnapshotMap {
    fn take_doc(&mut self, doc: u64) -> crate::Removed {
        self.0
            .remove(&Some(doc))
            .map(|ranges| Box::new(ranges) as Box<dyn std::any::Any>)
            .into_iter()
            .collect()
    }

    fn entries_for_doc(&self, doc: u64) -> usize {
        usize::from(self.0.contains_key(&Some(doc)))
    }
}

crate::doc_keyed! {
    /// One callback slot **per document**, plus the ownerless `None` entry —
    /// keyed exactly like the keyboard interceptor (issues #340, #478), so two
    /// documents on one thread keep their own selection delegation.
    static SELECTION_CALLBACK: SelectionSlots = SelectionSlots::new();
    /// The saved snapshot, **per document** on the same key (issue #478): one
    /// document's PointerDown saving its selection must not clobber the
    /// snapshot another document's toolbar command is about to fall back to.
    static SAVED_SELECTION: SnapshotMap = SnapshotMap(std::collections::BTreeMap::new());
}

/// Set the current document's text selection callback, which delegates
/// selection operations to the document that owns the text. A registration
/// made outside any dispatch fills the thread-global fallback slot, serving
/// every document that has no callback of its own (issue #478).
///
/// Nothing in the tree registers one today — the claim that "the window manager
/// sets this" was stale — so this is a public seam rather than a live path.
///
/// **Released on unmount.** Registering from inside a render ties the callback
/// to the ambient scope, so disposing that scope clears it — a callback that
/// captured a `Signal` cannot outlive the signal and read freed state
/// (issue #183). The cleanup only clears the slot if this callback is *still*
/// the one installed, so a later `set_selection_callback` is never clobbered by
/// an earlier component unmounting. Registering outside any render has no owner
/// and so lives for the life of the app, as before.
pub fn set_selection_callback<F>(cb: F)
where
    F: Fn(SelectionAction) -> Vec<(u64, usize, usize)> + 'static,
{
    crate::reactive::install_doc_scoped_slot(&SELECTION_CALLBACK, Rc::new(cb));
}

/// Clear the text selection callback a dispatch would reach right now: the
/// current document's own if it has one, else the thread-global fallback.
pub fn clear_selection_callback() {
    crate::reactive::clear_doc_scoped_slot(&SELECTION_CALLBACK);
}

/// Dispatch a selection action to the dispatching document's callback (or the
/// thread-global fallback).
///
/// The `Rc` is cloned out before the call so the callback may re-enter (install
/// a different callback, query the selection again) without a double borrow.
///
/// The callback runs untracked (#931): [`query_selection_ranges`] is a query an
/// app may make from inside an effect, and what the callback reads is not that
/// effect's dependency.
pub fn dispatch_selection(action: SelectionAction) -> Vec<(u64, usize, usize)> {
    match crate::reactive::read_doc_scoped_slot(&SELECTION_CALLBACK) {
        Some(cb) => crate::reactive::untracked_handler(|| cb(action)),
        None => Vec::new(),
    }
}

/// Save the current document's selection ranges as its snapshot.
/// Called before PointerDown dispatch, which may clear selection.
pub fn save_selection_snapshot() {
    let ranges = dispatch_selection(SelectionAction::QueryRanges);
    let key = crate::context::current_dispatching_doc();
    SAVED_SELECTION.with_mut(|s| {
        s.insert(key, ranges);
    });
}

/// Clear the saved selection snapshot a read would reach right now: the
/// current document's own if it has one, else the ownerless one.
pub fn clear_selection_snapshot() {
    let caller = crate::context::current_dispatching_doc();
    SAVED_SELECTION.with_mut(|map| {
        if let Some(doc) = caller
            && map.remove(&Some(doc)).is_some()
        {
            return;
        }
        map.remove(&None);
    });
}

/// Get the saved selection snapshot — the dispatching document's own, falling
/// back to the one saved outside any dispatch.
pub fn get_saved_selection() -> Vec<(u64, usize, usize)> {
    let caller = crate::context::current_dispatching_doc();
    SAVED_SELECTION.with(|map| {
        caller
            .and_then(|doc| map.get(&Some(doc)))
            .or_else(|| map.get(&None))
            .cloned()
            .unwrap_or_default()
    })
}

/// Query the current text selection ranges.
/// Returns Vec<(node_id, start_byte_offset, end_byte_offset)>.
/// Falls back to the saved snapshot if the live selection is empty
/// (e.g., the runtime cleared it on mousedown before a toolbar command runs).
pub fn query_selection_ranges() -> Vec<(u64, usize, usize)> {
    let live = dispatch_selection(SelectionAction::QueryRanges);
    if !live.is_empty() {
        return live;
    }
    // Fall back to saved snapshot (before the runtime cleared it)
    get_saved_selection()
}

// ============================================================================
// Selection Sync Callback (mouseup drag-to-select -> editor)
// ============================================================================

/// Callback invoked on mouseup to notify that drag selection may have changed.
/// The callback receives the current selection ranges (block_index, start, end).
pub type SelectionSyncCallback = Rc<dyn Fn(Vec<(u64, usize, usize)>)>;

/// The per-document sync-callback map (issue #478).
type SyncSlots = crate::reactive::DocScopedSlotMap<dyn Fn(Vec<(u64, usize, usize)>)>;

crate::doc_keyed! {
    /// Per-document on the same key as [`SELECTION_CALLBACK`] (issue #478).
    static SELECTION_SYNC_CALLBACK: SyncSlots = SyncSlots::new();
}

/// Set the current document's callback invoked on mouseup to sync drag
/// selection (per-document like [`set_selection_callback`], issue #478).
///
/// **Released on unmount**, on the same terms as
/// [`set_selection_callback`] (issue #183).
pub fn set_selection_sync_callback<F>(cb: F)
where
    F: Fn(Vec<(u64, usize, usize)>) + 'static,
{
    crate::reactive::install_doc_scoped_slot(&SELECTION_SYNC_CALLBACK, Rc::new(cb));
}

/// Clear the selection sync callback a fire would reach right now: the current
/// document's own if it has one, else the thread-global fallback.
pub fn clear_selection_sync_callback() {
    crate::reactive::clear_doc_scoped_slot(&SELECTION_SYNC_CALLBACK);
}

/// Fire the dispatching document's selection sync callback with current LIVE
/// ranges only. Uses dispatch_selection directly instead of
/// query_selection_ranges() to avoid the saved-snapshot fallback (which is
/// only for toolbar commands).
///
/// The `Rc` is cloned out before the call so the callback may re-enter. It runs
/// untracked, like [`dispatch_selection`]'s (#931).
pub fn fire_selection_sync() {
    let ranges = dispatch_selection(SelectionAction::QueryRanges);
    if let Some(cb) = crate::reactive::read_doc_scoped_slot(&SELECTION_SYNC_CALLBACK) {
        crate::reactive::untracked_handler(|| cb(ranges));
    }
}

// --- Text selection request mechanism (issue #552) ---
// `NodeHandle::select()` / `set_selection_range()`, posted the same way a
// `focus()` call posts a `FocusRequest` — a **separate** channel, never
// folded into `FocusRequest` itself, because a `focus()` and a
// `select()`/`set_selection_range()` posted from the same effect (the "open a
// rename box, focused and with its name selected" shape #552 exists for) must
// both survive to be applied: one slot holding both would let the later post
// silently discard the earlier one.
//
// Keyed per **node**, not a single slot like `PENDING_FOCUS_REQUEST` — only
// one node can hold the keyboard, so `FocusRequest`'s last-wins slot is
// right, but two *different* nodes' `set_selection_range` calls posted in the
// same tick (no `focus()` in between — a form restoring two independent
// selections) are independent requests and must not clobber each other
// (review of #1325, finding 2).

/// `(start, end, direction)` — UTF-16 code-unit offsets,
/// [`DomFocus::set_selection_range`](crate::dom::DomFocus::set_selection_range)'s
/// unit.
type TextSelectionRequest = (usize, usize, crate::dom::SelectionDirection);

crate::doc_keyed! {
    /// `doc_key -> node_id -> request`. The outer map is drained whole by
    /// [`take_pending_text_selection_requests`]; the inner one is what keeps
    /// two nodes' posts in the same tick from clobbering each other.
    static PENDING_TEXT_SELECTIONS: crate::DocMap<std::collections::HashMap<u64, TextSelectionRequest>> =
        crate::DocMap::new();
}

/// Park a text-selection request for `doc_key`/`node_id`, replacing whatever
/// was parked **for that node** (a second `set_selection_range` on the same
/// node before the first was drained is simply superseded, as two calls to
/// the DOM's own `setSelectionRange` on one control would be). Called by
/// [`DomFocus::set_selection_range`](crate::dom::DomFocus::set_selection_range)'s
/// desktop implementation; the runtime applies it to the node if it already
/// holds the keyboard, or stashes it for the next time the node is focused
/// (issue #552).
pub fn post_text_selection_request(
    doc_key: u64,
    node_id: u64,
    start: usize,
    end: usize,
    direction: crate::dom::SelectionDirection,
) {
    PENDING_TEXT_SELECTIONS.with_mut(|m| {
        m.get_or_insert_with(doc_key, Default::default)
            .insert(node_id, (start, end, direction));
    });
}

/// The text-selection request posted for `doc_key`/`node_id` and not yet
/// drained, without consuming it — what a selection read answers between a
/// `set_selection_range` and the runtime applying it (issue #1678).
pub fn peek_pending_text_selection_request(
    doc_key: u64,
    node_id: u64,
) -> Option<(usize, usize, crate::dom::SelectionDirection)> {
    PENDING_TEXT_SELECTIONS.with(|m| m.get(doc_key)?.get(&node_id).copied())
}

/// Drop the text-selection request posted for `doc_key`/`node_id`, if any —
/// a `value` write that changes the control's value overrides a selection set
/// before it, as a browser's value setter moves the caret to the end (issue
/// #1678).
pub fn cancel_pending_text_selection_request(doc_key: u64, node_id: u64) {
    PENDING_TEXT_SELECTIONS.with_mut(|m| {
        if let Some(pending) = m.get_mut(doc_key) {
            pending.remove(&node_id);
        }
    });
}

/// Consume **every** pending text-selection request posted for the given
/// document, as `(node_id, start, end, direction)` — mirroring
/// [`take_pending_focus_request`](super::take_pending_focus_request)'s document scoping (issue #134), but
/// draining the whole per-node map rather than one slot, since a node not
/// drained here would otherwise wait for the *next* document on this thread
/// to drain its own (#134's hazard, applied to this channel).
pub fn take_pending_text_selection_requests(
    doc_key: u64,
) -> Vec<(u64, usize, usize, crate::dom::SelectionDirection)> {
    PENDING_TEXT_SELECTIONS.with_mut(|m| {
        m.remove(doc_key)
            .map(|pending| {
                pending
                    .into_iter()
                    .map(|(node_id, (start, end, direction))| (node_id, start, end, direction))
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;

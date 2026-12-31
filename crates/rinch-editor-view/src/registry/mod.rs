//! A thread-local registry of mounted editors, so the runtime can drive each
//! editor's post-layout caret pass and look one up by container id.
//!
//! This is the cleaner successor to the old CE thread-local API registry
//! (`set_ce_api_factory`/`with_active_ce_api`): an [`Editor`](crate::Editor)
//! registers its [`EditorHandle`] keyed by its container node id when it mounts,
//! and the runtime looks editors up by container id (for input) or sweeps them
//! all (for the caret pass).
//!
//! Keyboard focus is **not** tracked here — that is the platform runtime's single
//! focus-arbiter authority (design A10). The runtime holds the focused editor's
//! container id and resolves it to a handle via [`editor_for`].

use std::cell::Cell;

// Whether a drag-select owned by `owner` may be read or ended while `caller`'s
// events are being dispatched (issue #139). The rule lives in rinch-core so the
// pointer-capture drag (`ActiveDrag::is_foreign`) and this anchor cannot drift
// apart: `None` on either side means "no document in particular", and only two
// `Some` keys that differ are refused. rinch-web passes `None` throughout — one
// page, one pointer stream, one mouseup listener that must be able to end
// whatever is in flight.
use rinch_core::DocList;
use rinch_core::doc_matches as same_doc;

use crate::handle::EditorHandle;
use crate::images::ImageHover;
use crate::links::LinkSpan;

mod composition;
mod hooks;
mod hover;

pub(crate) use composition::note_composition_ended;
pub use composition::take_ended_composition;
pub use hooks::{
    NodeViewHostListener, UnregisterListener, any_overlay_pass_owed, overlay_pass_owed,
    owe_overlay_pass_for, reveal_owed, set_blur_handler, set_focus_handler,
    set_node_view_host_listener, set_overlay_pass_scheduler, set_overlay_refresher,
    set_unregister_listener,
};
pub(crate) use hooks::{
    blur_handler, focus_handler, notify_node_view_host, owe_overlay_pass, request_overlay_refresh,
};
pub use hover::{
    begin_drag, drag_anchor, end_drag, image_hover_wanted, link_hover_wanted, set_image_hover,
    set_link_hover,
};
pub(crate) use hover::{
    image_hover_listener_added, image_hover_listener_removed, link_hover_listener_added,
    link_hover_listener_removed,
};

thread_local! {
    /// The token the next registration is given — see [`EDITORS`].
    static NEXT_TOKEN: Cell<u64> = const { Cell::new(0) };
    /// See [`set_overlay_refresher`].
    static OVERLAY_REFRESHER: Cell<Option<fn()>> = const { Cell::new(None) };
    /// How many live editors on this thread have an
    /// [`EditorHandle::on_link_hover`] callback — see [`link_hover_wanted`].
    static LINK_HOVER_LISTENERS: Cell<usize> = const { Cell::new(0) };
    /// How many live editors on this thread have an
    /// [`EditorHandle::on_image_hover`] callback — see [`image_hover_wanted`].
    static IMAGE_HOVER_LISTENERS: Cell<usize> = const { Cell::new(0) };
    /// See [`set_focus_handler`].
    static FOCUS_HANDLER: Cell<Option<fn(u64)>> = const { Cell::new(None) };
    /// See [`set_blur_handler`].
    static BLUR_HANDLER: Cell<Option<fn(u64)>> = const { Cell::new(None) };
    /// See [`set_unregister_listener`].
    static UNREGISTER_LISTENER: Cell<Option<UnregisterListener>> = const { Cell::new(None) };
    /// See [`set_overlay_pass_scheduler`].
    static OVERLAY_PASS_SCHEDULER: Cell<Option<fn()>> = const { Cell::new(None) };
    /// See [`set_node_view_host_listener`].
    static NODE_VIEW_HOST_LISTENER: Cell<Option<NodeViewHostListener>> = const { Cell::new(None) };
}

rinch_core::doc_keyed! {
    /// `(doc_key, container node id, handle)` for every mounted editor. The
    /// [`doc_key`](rinch_core::dom::DomTree::doc_key) scopes entries per
    /// document: container node ids are per-document slab indices, so two
    /// documents on one thread (two embedded `RinchContext`s, or two desktop
    /// windows) can both hold an editor at the same container id (issue #134).
    ///
    /// Each entry also carries the token its registration was given, so a
    /// mount's cleanup releases **its own** registration only (#1498): the id
    /// is a slab index `rinch-dom` re-issues, and a later editor may be
    /// registered under it by the time that cleanup runs.
    ///
    /// Swept with its document (#2797): an editor its document's code
    /// registered where no scope will release it (in a cleanup run as the
    /// document is disposed, or by key with [`register_editor`]) goes when the
    /// document dies.
    static EDITORS: DocList<Registered> = DocList::new(|r| Some(r.doc_key));
    /// In-progress pointer drag-selects as `(doc, container id, anchor
    /// position)` — **at most one per document**, exactly as [`EDITORS`] holds
    /// at most one handle per `(doc, container)`.
    ///
    /// Keyed by document for the same reason [`EDITORS`] is: container ids are
    /// per-document slab indices, and a thread can pump two documents' pointer
    /// streams through this registry (issue #139). A *list*, not one slot, for
    /// the second half of that reason — with a single slot the two documents
    /// still contend for it, so B's mousedown would wipe the anchor A is still
    /// dragging from, and A's mouseup could then no longer clear the entry it no
    /// longer owns.
    ///
    /// Swept with its document (#2797); a `None` entry is no document's.
    static DRAG: DocList<(Option<u64>, u64, usize)> = DocList::new(|d| d.0);
    /// The link each document's pointer is over, as `(doc, editor, link)` —
    /// at most one per document, keyed like [`DRAG`]. See [`set_link_hover`].
    /// Swept with its document (#2797), silently, as an unmount forgets it.
    static LINK_HOVER: DocList<(Option<u64>, EditorHandle, LinkSpan)> = DocList::new(|h| h.0);
    /// The image each document's pointer is over, as `(doc, editor, hover)` —
    /// at most one per document, keyed like [`DRAG`]. See [`set_image_hover`].
    /// Swept with its document (#2797), silently, as an unmount forgets it.
    static IMAGE_HOVER: DocList<(Option<u64>, EditorHandle, ImageHover)> = DocList::new(|h| h.0);
    /// The `doc_key`s of documents with an editor that is owed an overlay pass
    /// no DOM change will bring — see [`overlay_pass_owed`]. Empty while nothing
    /// is owed. Swept with its document (#2797).
    static OVERLAY_PASSES_OWED: DocList<u64> = DocList::new(|doc| Some(*doc));
}

/// One mounted editor: see [`EDITORS`].
struct Registered {
    doc_key: u64,
    container_id: u64,
    token: u64,
    handle: EditorHandle,
}

/// Register `handle` under its document's `doc_key` and `container_id`
/// (replacing any prior registration **for that same document + container** —
/// another document's editor at a colliding container id is left registered).
///
/// The entry is dropped, silently, when [`NodeHandle::set_inner_html`] frees
/// the container (#1516): `rinch-dom` hands a freed id to the next node it
/// mints, which must not answer [`editor_for_doc`] as the dead editor.
///
/// [`NodeHandle::set_inner_html`]: rinch_core::dom::NodeHandle::set_inner_html
pub fn register_editor(doc_key: u64, container_id: u64, handle: EditorHandle) {
    register_editor_token(doc_key, container_id, handle);
}

/// [`register_editor`], answering the token that names this registration, for
/// [`unregister_editor_token`].
pub(crate) fn register_editor_token(doc_key: u64, container_id: u64, handle: EditorHandle) -> u64 {
    let token = NEXT_TOKEN.with(|next| {
        let token = next.get();
        next.set(token + 1);
        token
    });
    rinch_core::dom::on_nodes_freed(rinch_core::dom::FreedNodesListener {
        wants: has_editors,
        forget: forget_freed_containers,
    });
    // Out of the borrow: dropping a replaced handle may run `EditorCore`'s
    // `Drop`.
    let _replaced: Vec<Registered> = EDITORS.with_mut(|e| {
        let (replaced, kept) = std::mem::take(&mut **e)
            .into_iter()
            .partition(|r| r.doc_key == doc_key && r.container_id == container_id);
        **e = kept;
        e.push(Registered {
            doc_key,
            container_id,
            token,
            handle,
        });
        replaced
    });
    token
}

/// Forget the editor mounted at `container_id`.
///
/// Desktop block-virtualization state is *not* freed here: its per-editor window
/// driver already drops windows for editors no longer in [`all_editors`] on its
/// next sweep, and a stale window is never read in between (it is only consulted
/// for currently-registered editors). So removal from the registry is sufficient.
///
/// It also forgets a link hover the editor was holding, **without** calling its
/// `on_link_hover` back. An unmount is silent, as the focus registry's is
/// (#147/#183): the callback's captures belong to the scope being disposed, so a
/// `None` delivered on the next pointer move would read freed signals. Dropping
/// the entry here is also what releases the editor's count in
/// [`link_hover_wanted`] at the unmount rather than at the next move, since the
/// entry held a strong handle.
///
/// Last, it tells the [`set_unregister_listener`], if one is registered.
///
/// This drops whatever is registered at the key. An [`Editor`](crate::Editor)'s
/// own mount does not release itself this way (#1498): it drops only the
/// registration it made, so a later editor on a re-issued container id stays.
pub fn unregister_editor(doc_key: u64, container_id: u64) {
    // Its document's blink clock goes with it (#1149): nothing is left to blink
    // or restore, and the clock would otherwise outlive a dropped context.
    crate::blink::forget(doc_key, container_id);
    release(doc_key, container_id, None);
}

/// Forget the editor registered at `(doc_key, container_id)` under `token`, if
/// that registration is still the one there (#1498). What a mount's scope
/// cleanup calls: by then the container may have been freed and its id handed
/// to another editor, whose registration (and blink clock) must stay.
pub(crate) fn unregister_editor_token(doc_key: u64, container_id: u64, token: u64) {
    if release(doc_key, container_id, Some(token)) {
        crate::blink::forget(doc_key, container_id);
    }
}

/// Drop the registration at `(doc_key, container_id)` — only the one made
/// under `token` when one is given — with the hover state it held, then tell
/// the [`set_unregister_listener`]. Whether one was dropped.
fn release(doc_key: u64, container_id: u64, token: Option<u64>) -> bool {
    let removed: Vec<Registered> = EDITORS.with_mut(|e| {
        let (removed, kept) = std::mem::take(&mut **e).into_iter().partition(|r| {
            r.doc_key == doc_key
                && r.container_id == container_id
                && token.is_none_or(|t| t == r.token)
        });
        **e = kept;
        removed
    });
    if removed.is_empty() {
        return false;
    }
    let handles: Vec<EditorHandle> = removed.into_iter().map(|r| r.handle).collect();
    forget_hovers(&handles);
    drop(handles);
    if let Some(listener) = UNREGISTER_LISTENER.with(|slot| slot.get()) {
        listener(doc_key, container_id);
    }
    true
}

/// Forget the link and image hover any of `removed` holds, silently.
fn forget_hovers(removed: &[EditorHandle]) {
    // Taken out of the borrow and dropped after it: dropping the last handle
    // runs `EditorCore`'s `Drop`, which must not find `LINK_HOVER` (or
    // `IMAGE_HOVER`) borrowed.
    let _forgotten: Vec<_> = LINK_HOVER.with_mut(|h| {
        let mut forgotten = Vec::new();
        let mut i = 0;
        while i < h.len() {
            if removed.iter().any(|r| r.same_editor(&h[i].1)) {
                forgotten.push(h.remove(i));
            } else {
                i += 1;
            }
        }
        forgotten
    });
    drop(_forgotten);
    let _forgotten: Vec<_> = IMAGE_HOVER.with_mut(|h| {
        let mut forgotten = Vec::new();
        let mut i = 0;
        while i < h.len() {
            if removed.iter().any(|r| r.same_editor(&h[i].1)) {
                forgotten.push(h.remove(i));
            } else {
                i += 1;
            }
        }
        forgotten
    });
    drop(_forgotten);
}

/// Whether any editor is registered on this thread.
fn has_editors() -> bool {
    EDITORS.with(|e| !e.is_empty())
}

/// Forget every editor whose container is one of `ids` in `doc_key`: nodes
/// `NodeHandle::set_inner_html` is about to free, whose ids `rinch-dom` hands
/// to the next nodes it mints (#1516). Each goes as [`unregister_editor`]'s
/// does — its blink clock, a drag-select from it and its hover state with it,
/// silently, and the [`set_unregister_listener`] told — and the mount scope's
/// own cleanup later finds nothing and does nothing.
fn forget_freed_containers(doc_key: u64, ids: &[rinch_core::dom::NodeId]) {
    let freed: std::collections::HashSet<u64> = ids.iter().map(|id| id.0).collect();
    let hit: Vec<u64> = EDITORS.with(|e| {
        e.iter()
            .filter(|r| r.doc_key == doc_key && freed.contains(&r.container_id))
            .map(|r| r.container_id)
            .collect()
    });
    for container_id in hit {
        crate::blink::forget(doc_key, container_id);
        DRAG.with_mut(|d| {
            d.retain(|(owner, container, _)| {
                !(*container == container_id && same_doc(*owner, Some(doc_key)))
            })
        });
        release(doc_key, container_id, None);
    }
}

/// Every mounted editor as `(doc_key, container id, handle)`. The desktop
/// virtualization driver sweeps these each layout — filtered to its own
/// document — to maintain a per-editor block window.
///
/// This and the lookups below pass over an editor that a panic on the web left
/// unusable ([`EditorHandle::is_usable`]): it takes no input any more, and the passes
/// over the page's editors go on with the others.
pub fn all_editors() -> Vec<(u64, u64, EditorHandle)> {
    EDITORS.with(|e| {
        e.iter()
            .filter(|r| r.handle.is_usable())
            .map(|r| (r.doc_key, r.container_id, r.handle.clone()))
            .collect()
    })
}

/// The handle registered for `container_id` **in the document identified by
/// `doc_key`**. Runtimes that resolved `container_id` from their own document
/// (hit-testing, `FocusTarget::Editor`) must use this form — container ids
/// collide across documents on one thread (issue #134).
pub fn editor_for_doc(doc_key: u64, container_id: u64) -> Option<EditorHandle> {
    EDITORS.with(|e| {
        e.iter()
            .find(|r| r.doc_key == doc_key && r.container_id == container_id)
            .map(|r| r.handle.clone())
            .filter(EditorHandle::is_usable)
    })
}

/// The first handle registered for `container_id` in **any** document.
///
/// For callers without a document in hand (the web input glue, collab routing,
/// the caret blink tick). Exact when container ids are unique on the thread —
/// the common single-document case; with several documents a collision resolves
/// to the earliest registration. Prefer [`editor_for_doc`] where the document
/// is known.
pub fn editor_for(container_id: u64) -> Option<EditorHandle> {
    EDITORS.with(|e| {
        e.iter()
            .find(|r| r.container_id == container_id)
            .map(|r| r.handle.clone())
            .filter(EditorHandle::is_usable)
    })
}

/// Re-render mounted editors' overlays. The runtime calls this **after** layout
/// (design A3, phase 2), when the host has fresh geometry, passing the focused
/// editor's container id (from the `FocusTarget` arbiter).
///
/// Only the **focused** editor renders its caret and selection highlight; every
/// other mounted editor hides its overlays — so a blurred editor shows neither a
/// caret nor a selection (and the caret blink, which only runs for the focused
/// editor, idles for the rest).
/// `doc_key`: pass `Some(key)` to touch only that document's editors (a desktop
/// or embed runtime driving its own post-layout pass); `None` sweeps every
/// mounted editor (the web runtime, which drives all islands from one place).
///
/// Every editor, focused or not, then gets its pending
/// [`scroll_into_view`](EditorHandle::scroll_into_view) fulfilled if it has
/// one and the geometry for it — after the caret, so its scroll is queued last
/// and wins over the caret's. `true` is returned for that as for a moved
/// overlay: the probes it placed need a layout before the scroll is applied.
///
/// Before any of that, every editor with
/// [margin anchors](EditorHandle::set_margin_anchors) measures their lines
/// and reports a change to its
/// [`on_margin_layout`](EditorHandle::on_margin_layout) callback; `true` is
/// returned when one ran, since the app may have moved what it draws.
pub fn update_all_carets(doc_key: Option<u64>, focused: Option<u64>) -> bool {
    // Read first, written only when something is owed: the pass runs every
    // frame, and a write is what joins the sweep's inventory.
    if OVERLAY_PASSES_OWED.with(|r| !r.is_empty()) {
        OVERLAY_PASSES_OWED.with_mut(|r| r.retain(|dk| doc_key.is_some_and(|k| k != *dk)));
    }
    let editors = all_editors();
    let mut moved = false;
    // The margin anchors first, while the geometry is the layout's alone: a
    // caret pass below writes its overlays, which a host that lays out
    // afterwards (desktop) would count as layout still owed.
    for (dk, _, handle) in &editors {
        if doc_key.is_none_or(|k| k == *dk) {
            moved |= handle.margin_pass();
        }
    }
    for (dk, id, handle) in editors {
        if doc_key.is_some_and(|k| k != dk) {
            continue;
        }
        if Some(id) == focused {
            moved |= handle.update_caret();
        } else {
            moved |= handle.hide_overlays();
        }
        moved |= handle.reveal_pass();
    }
    moved
}

/// Deliver a remote collaboration `delta` to the editor mounted at `container_id`
/// (design M9). A no-op if no such editor is mounted or it isn't collaborating.
/// **Must be called on the main thread** — each platform runtime supplies its own
/// `Send`-safe `post_remote_delta` that marshals a transport-thread delta onto the
/// main thread and calls this. Returns whether the editor's document changed.
#[cfg(feature = "collaboration")]
pub fn collab_receive_for(container_id: u64, delta: &[u8]) -> bool {
    match editor_for(container_id) {
        Some(handle) => handle.collab_receive(delta),
        None => false,
    }
}

#[cfg(test)]
mod tests;

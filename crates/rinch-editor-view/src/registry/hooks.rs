//! The callbacks the runtime installs (focus, blur, unregister, node-view
//! hosts), and the overlay passes and refreshes editors ask it for.

use super::{
    BLUR_HANDLER, FOCUS_HANDLER, NODE_VIEW_HOST_LISTENER, OVERLAY_PASS_SCHEDULER,
    OVERLAY_PASSES_OWED, OVERLAY_REFRESHER, UNREGISTER_LISTENER,
};
#[cfg(doc)]
use super::{unregister_editor, update_all_carets};
#[cfg(doc)]
use crate::handle::EditorHandle;

/// What [`set_node_view_host_listener`] takes: `(doc_key, container id, the
/// view's host element, mounted)`.
pub type NodeViewHostListener = fn(u64, u64, &rinch_core::dom::NodeHandle, bool);

/// Tell the node-view code whom to notify when an editor's node view is mounted
/// (`true`) or unmounted (`false`) on a host element — after the fact, with no
/// borrow held. The web registers one: it watches each host's box with a
/// `ResizeObserver` and owes the editor an overlay pass when one changes size, so
/// the caret and the selection highlight below a view that grew follow it.
/// Desktop registers none: its post-layout overlay pass compares the hosts'
/// boxes itself.
///
/// An editor's own container is handed over the same way while it has
/// [margin anchors](EditorHandle::set_margin_anchors) (#1677): a resize that
/// rewraps its text then reports where their lines went.
///
/// Per thread, like the rest of this registry; setting it again replaces it.
pub fn set_node_view_host_listener(listener: NodeViewHostListener) {
    NODE_VIEW_HOST_LISTENER.with(|slot| slot.set(Some(listener)));
}

/// Tell the [`set_node_view_host_listener`] listener about a host.
pub(crate) fn notify_node_view_host(
    doc_key: u64,
    container: u64,
    host: &rinch_core::dom::NodeHandle,
    mounted: bool,
) {
    if let Some(listener) = NODE_VIEW_HOST_LISTENER.with(|slot| slot.get()) {
        listener(doc_key, container, host, mounted);
    }
}

/// Owe the editors of document `doc_key` an overlay pass because something
/// outside the document's own changes moved them — a node view's host resized.
/// What a [`set_node_view_host_listener`] listener calls.
pub fn owe_overlay_pass_for(doc_key: u64) {
    owe_overlay_pass(doc_key);
}

/// Tell [`EditorHandle::focus`] how this platform gives an editor the keyboard,
/// given its container id. The web registers one (it focuses its capture
/// textarea at once, as a mousedown does); desktop registers none, and the
/// handle posts a focus request on the container that the runtime applies
/// through its focus arbiter.
///
/// Per thread, like the rest of this registry; setting it again replaces it.
pub fn set_focus_handler(focus: fn(u64)) {
    FOCUS_HANDLER.with(|slot| slot.set(Some(focus)));
}

/// Tell [`EditorHandle::blur`] how this platform takes the keyboard away from
/// an editor, given its container id — [`set_focus_handler`]'s other half. The
/// web registers one (it blurs its capture textarea at once, if that editor
/// holds it); desktop registers none, and the handle posts a release
/// ([`rinch_core::post_release_request`]) that the runtime applies through its
/// focus arbiter, in order with any focus request.
///
/// Per thread, like the rest of this registry; setting it again replaces it.
pub fn set_blur_handler(blur: fn(u64)) {
    BLUR_HANDLER.with(|slot| slot.set(Some(blur)));
}

/// What [`set_unregister_listener`] takes: `(doc_key, container id)`.
pub type UnregisterListener = fn(u64, u64);

/// Tell [`unregister_editor`] whom to notify once an editor has left the
/// registry — `(doc_key, container id)`, after the entry and its link-hover
/// state are gone and with no registry borrow held. The web registers one: its
/// hidden capture textarea mirrors the focused editor's text and would
/// otherwise keep it, focused and selected, after that editor unmounted
/// (issue #1112). Desktop registers none.
///
/// Per thread, like the rest of this registry; setting it again replaces it.
pub fn set_unregister_listener(listener: UnregisterListener) {
    UNREGISTER_LISTENER.with(|slot| slot.set(Some(listener)));
}

/// The registered [`set_focus_handler`], if any.
pub(crate) fn focus_handler() -> Option<fn(u64)> {
    FOCUS_HANDLER.with(|slot| slot.get())
}

/// The registered [`set_blur_handler`], if any.
pub(crate) fn blur_handler() -> Option<fn(u64)> {
    BLUR_HANDLER.with(|slot| slot.get())
}

/// Note that an editor in document `doc_key` is owed an overlay pass
/// ([`update_all_carets`]) that no DOM change will bring: a selection moved by a
/// transaction that changed no DOM (#1001), or a
/// [`scroll_into_view`](EditorHandle::scroll_into_view) waiting for geometry.
///
/// Tells the registered [`set_overlay_pass_scheduler`] when this document goes
/// from owing nothing to owing a pass. May be called with an editor's borrow
/// held: the scheduler only schedules.
pub(crate) fn owe_overlay_pass(doc_key: u64) {
    let newly = OVERLAY_PASSES_OWED.with_mut(|r| {
        if r.contains(&doc_key) {
            false
        } else {
            r.push(doc_key);
            true
        }
    });
    if newly && let Some(schedule) = OVERLAY_PASS_SCHEDULER.with(|slot| slot.get()) {
        schedule();
    }
}

/// Tell the registry how to get an owed overlay pass ([`overlay_pass_owed`])
/// run on a runtime with no frame loop to ask.
///
/// Desktop and embed need none: their frame clock asks [`overlay_pass_owed`]
/// on every turn. The web has no such loop — it refreshes the overlays from its
/// own input handlers — so a selection set from a timer, an effect or a toolbar
/// button's click reached no refresh at all (#1001). It registers a scheduler
/// that queues a microtask, and the microtask runs the pass only if one is
/// still owed ([`any_overlay_pass_owed`]): an input handler that refreshes
/// right after its edit has cleared it by then, so a keystroke pays for one
/// empty microtask and no second geometry read.
///
/// `schedule` is called with an editor's borrow held and must not run the
/// pass itself. Per thread, like the rest of this registry; setting it again
/// replaces it.
pub fn set_overlay_pass_scheduler(schedule: fn()) {
    OVERLAY_PASS_SCHEDULER.with(|slot| slot.set(Some(schedule)));
}

/// Whether any document on this thread is owed an overlay pass — the
/// question a runtime whose pass covers every document at once (the web's
/// `update_all_carets(None, ..)`) asks. See [`overlay_pass_owed`].
pub fn any_overlay_pass_owed() -> bool {
    OVERLAY_PASSES_OWED.with(|r| !r.is_empty())
}

/// Whether an editor in document `doc_key` is owed an overlay pass
/// ([`update_all_carets`]) since that document's last one: its selection moved
/// (`set_selection`, `command("selectAll")`, any local transaction that moved
/// it — #1001), or it asked to
/// [`scroll_into_view`](EditorHandle::scroll_into_view).
///
/// Neither changes any DOM, so a runtime whose frame skips the layout and
/// overlay pass when nothing is dirty (desktop, embed) never runs the pass for
/// them by itself. It runs them when this is `true`, which is what makes a
/// selection set or a scroll asked for outside any input event — from a timer,
/// an effect, a toolbar command — reach the screen. The next pass clears it
/// whether or not a reveal could be fulfilled, so a reveal that has no geometry
/// yet waits for a pass that happens anyway rather than forcing one every
/// frame. An input path that runs the pass itself right after its edit clears
/// it there, and pays nothing more.
pub fn overlay_pass_owed(doc_key: u64) -> bool {
    OVERLAY_PASSES_OWED.with(|r| r.contains(&doc_key))
}

/// [`overlay_pass_owed`] under its first name: it was added for
/// [`scroll_into_view`](EditorHandle::scroll_into_view) alone (#922), and now
/// also answers for a selection change (#1001).
pub fn reveal_owed(doc_key: u64) -> bool {
    overlay_pass_owed(doc_key)
}

/// Tell the editor view how to get its overlays (caret, selection highlight)
/// re-rendered when the document changed *without* an input event.
///
/// A runtime that lays out and then sweeps the overlays on every frame (desktop)
/// needs nothing: changing the document dirties it, and the sweep follows. A
/// runtime that refreshes the overlays from its input handlers (web, where the
/// geometry read is a synchronous reflow) never hears about a change that did
/// not come from input. A remote collaboration delta is exactly that: the peer
/// shortens the line, the DOM follows, and the caret stays painted where the
/// line used to end, out past the text, until the next local keystroke. Such a
/// runtime registers its refresh here and [`EditorHandle::collab_receive`]
/// calls it after a remote change. [`EditorHandle::set_read_only`] calls it too:
/// the switch arrives through no input event either, and the web keeps its
/// capture field's `readonly` in step from the same refresh.
///
/// Per thread, like the rest of this registry; setting it again replaces it.
pub fn set_overlay_refresher(refresh: fn()) {
    OVERLAY_REFRESHER.with(|slot| slot.set(Some(refresh)));
}

/// Run the registered overlay refresh, if any. The caller must not be holding
/// an editor handle's borrow: the refresh reads every mounted editor.
pub(crate) fn request_overlay_refresh() {
    if let Some(refresh) = OVERLAY_REFRESHER.with(|slot| slot.get()) {
        refresh();
    }
}

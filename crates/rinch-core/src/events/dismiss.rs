//! The dismiss stack: who gets Escape, and in what order (issue #474).
//!
//! An overlay that closes on Escape — a `Modal`, a `Drawer`, a `Popover` — has
//! to answer a key nobody focused it to receive. The obvious home for that is
//! [`set_keyboard_interceptor`](super::set_keyboard_interceptor), and it is the
//! wrong shape: that is **one slot per document**, last-registration-wins. Two
//! open modals and the inner one replaces the outer; when the inner unmounts
//! its cleanup *removes* the slot rather than restoring what it displaced, and
//! the outer modal's Escape is dead for the rest of the session.
//!
//! So this is a stack, scanned **back to front**. Each entry answers "is this
//! mine?" at dispatch time by returning `true` (consumed) or `false` (not
//! open — pass it on), and the first `true` wins. Nesting then works by
//! construction: the most recently mounted overlay is asked first.
//!
//! **Except where the DOM says otherwise** (issue #803). An entry may name the
//! overlay's root ([`push_dismiss_handler_within`]; a key entry's owner counts
//! too), and an entry whose root lies **inside** another entry's root is asked
//! before it, wherever the two sit on the stack. Registration order alone is
//! wrong for an overlay *written inside* another: a component renders after its
//! children, so `Modal { Popover { … } }` pushes the popover's entry first and
//! the modal's on top of it, and LIFO would close the whole dialog when the user
//! pressed Escape at the popover. The DOM nesting is the truth about which one
//! is in front; LIFO still orders everything the DOM does not relate (two
//! sibling modals, a runtime popup, an entry with no root).
//!
//! ## The three rules, and why each is here
//!
//! - **The open check happens at dispatch, not at registration.** `Modal::render`
//!   runs *once*; `opened_fn` only toggles a class. A closed modal stays
//!   mounted, so an entry registered "because the modal is open" would go on
//!   swallowing Escape long after it closed. Every handler is asked afresh.
//! - **Liveness beside the callback, checked at dispatch.** This registry is
//!   written repeatedly from live components, which is the shape CLAUDE.md
//!   prescribes the owner-beside-the-callback template for (the one
//!   [`park_main_callback`](crate::main_thread::park_main_callback), `rinch-ws`'s
//!   handler map and the menu registry use) rather than a doc-scoped slot. A
//!   dead owner's handler closes over signals its component already freed, so
//!   it is dropped rather than run. The [`DismissHandle`] is the *eager* release;
//!   liveness is what covers a handle that was leaked or outlived by its state.
//! - **Two *marked* documents do not answer each other's Escape.** Two
//!   `RinchContext`s on one thread share every thread-local here (#134/#139), so
//!   an entry carries the document it was registered against and dispatch
//!   applies [`doc_matches`], whose rule this is: only two `Some` keys that
//!   differ are refused. Everything else is permissive by construction, which
//!   is what keeps a registration made with no document (a test, a headless
//!   host) working, and what keeps `rinch-web` — which marks no dispatching
//!   document at all, so two islands on one page share one stack — working
//!   too.
//!
//! Dispatch is wired into
//! [`dispatch_keyboard_event`](super::dispatch_keyboard_event), *after* the
//! interceptor and only for an Escape **press**. That placement is what makes
//! this backend-agnostic: desktop and rinch-web both already call that function,
//! and neither needed a line changed.
//!
//! ## Key handlers: a popup that owns the keyboard while it is open (#434)
//!
//! [`push_key_handler`] puts a second kind of entry on the **same** stack: one
//! offered *every* key press, not only Escape. It is for a popup that owns the
//! keyboard while it is open — the `Select` component's option list, whose
//! arrows, Home/End, Enter and type-ahead arrive while the focus stays on the
//! combobox trigger rather than moving into the list. It is pushed when the
//! popup opens and released when it closes, so an entry is only ever on the
//! stack while its popup is on screen.
//!
//! **Focus is part of the contract.** An entry names an *owner* node, and is
//! offered a key only while the document's focused element
//! ([`NodeHandle::active_element`]) is the owner or inside it. Focus can move
//! while a popup is open — a "/" shortcut focusing a search box, a script, an
//! `autofocus` — and the keys typed there belong to that field, not to the
//! popup. An unknown focus (`None`: nothing focused, a backend that does not
//! model focus, or, on rinch-web, an element outside the mounted root) is
//! *not* inside any owner, so a key typed into a page `<input>` around a rinch
//! island is never touched. And each backend calls [`notify_focus_moved`]
//! after focus moves, which calls an entry's `on_focus_leave` once focus is
//! no longer inside its owner — so the popup closes when focus leaves it, as a
//! native `<select>` does, rather than at the next key. The window losing the
//! keyboard is told apart ([`notify_window_blurred`], #1171): the focused
//! element stays focused then, but a native `<select>`'s popup still closes,
//! so every key entry's `on_focus_leave` runs.
//!
//! One stack rather than two because the two kinds share every rule above —
//! liveness, the document check, LIFO — and a popup's own Escape is still a
//! dismiss entry pushed beside it, so "which popup is on top" is answered once.
//! Key handlers are asked **before** the dismiss scan, for presses only, and a
//! key one declines goes on to the dismiss scan (for Escape) and then to the
//! backend exactly as before.

use std::cell::Cell;
use std::rc::Rc;

use crate::context::{current_dispatching_doc, doc_identity, doc_matches};
use crate::dom::NodeHandle;
use crate::reactive::{Owner, current_owner};

/// A registered dismiss handler: `true` means "I consumed the key".
type DismissFn = Rc<dyn Fn() -> bool>;

/// A registered key handler ([`push_key_handler`]): `true` means "I consumed
/// the key".
type KeyFn = Rc<dyn Fn(&super::KeyEventData) -> bool>;

/// A key entry's focus-leave callback ([`push_key_handler`]).
type LeaveFn = Rc<dyn Fn()>;

/// What an entry answers: Escape alone, or every key press.
#[derive(Clone)]
enum Handler {
    Dismiss(DismissFn),
    Keys {
        owner: NodeHandle,
        on_key: KeyFn,
        on_focus_leave: LeaveFn,
    },
}

struct Entry {
    id: u64,
    /// The document this handler belongs to, or `None` for one registered
    /// against no document in particular. See [`doc_matches`].
    doc: Option<u64>,
    /// The scope that was rendering when this was registered, if any.
    owner: Option<Owner>,
    /// The overlay's root, when the registration named one: an entry whose
    /// anchor is inside another's is asked first (#803). A key entry's owner.
    anchor: Option<NodeHandle>,
    handler: Handler,
}

crate::doc_keyed! {
    /// Registration order, oldest first. Dispatch reads it backwards. A list,
    /// swept by its entries' documents (#2797), because the order is the
    /// order handlers are asked in.
    static STACK: crate::DocList<Entry> = crate::DocList::new(|e| e.doc);
}

thread_local! {
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

/// A live entry in the dismiss stack. The handler is released when this drops.
///
/// `#[must_use]` because dropping it immediately unregisters the handler that
/// was just pushed, which looks exactly like a working registration and is not
/// one. Store it for as long as the overlay is mounted — a component's
/// [`RenderScope::on_cleanup`](crate::dom::RenderScope::on_cleanup) is the
/// usual home:
///
/// ```ignore
/// let handle = push_dismiss_handler(root.doc_key(), move || { /* ... */ });
/// __scope.on_cleanup(move || drop(handle));
/// ```
#[must_use = "the handler is released the instant this handle drops — store it for as long as \
              the overlay is mounted, e.g. `__scope.on_cleanup(move || drop(handle))`"]
pub struct DismissHandle(u64);

impl std::fmt::Debug for DismissHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DismissHandle").field(&self.0).finish()
    }
}

impl Drop for DismissHandle {
    fn drop(&mut self) {
        remove(self.0);
    }
}

/// Push a dismiss handler onto the top of the stack for `doc_key`'s document.
///
/// `f` is asked, on every Escape press, whether it wants the key: `true`
/// consumes it and stops the scan, `false` passes it to the next handler down
/// and ultimately to the app. An overlay answers `false` while it is closed —
/// see the module docs on why the check cannot be made here instead.
///
/// `doc_key` is the document the handler belongs to, as
/// [`NodeHandle::doc_key`](crate::dom::NodeHandle::doc_key) reports it; `0`
/// (the "no document yet" sentinel) and a document-less dispatch are both read
/// permissively by [`doc_matches`], so a single-document app, a headless test
/// and rinch-web all behave as if the key were not there.
///
/// The handler is additionally tied to the scope that is rendering, if any: it
/// runs *inside* that scope (so a signal it creates belongs to the component)
/// and stops being offered the key once the scope is disposed.
pub fn push_dismiss_handler(doc_key: u64, f: impl Fn() -> bool + 'static) -> DismissHandle {
    push(doc_key, None, Handler::Dismiss(Rc::new(f)))
}

/// [`push_dismiss_handler`] for an overlay whose root is `anchor`, in
/// `anchor`'s document.
///
/// The anchor orders the entry by the DOM as well as by registration (issue
/// #803): at dispatch, an entry whose anchor is a descendant of this one's is
/// asked **before** this one, even when it was pushed earlier. That is what an
/// overlay written inside another needs — `Modal { Popover { … } }` renders the
/// popover first, so its entry sits *below* the modal's, and without the anchor
/// the modal would answer the Escape meant for the popover in front of it.
/// Entries the DOM does not relate keep the LIFO order.
pub fn push_dismiss_handler_within(
    anchor: &NodeHandle,
    f: impl Fn() -> bool + 'static,
) -> DismissHandle {
    push(
        anchor.doc_key(),
        Some(anchor.clone()),
        Handler::Dismiss(Rc::new(f)),
    )
}

/// Push a **key** handler onto the top of the stack, for the document `owner`
/// belongs to: one offered every key *press* (auto-repeat included, releases
/// never) **while the focused element is `owner` or inside it**, ahead of the
/// dismiss scan and of the backend's own key handling. `on_key` answers `true`
/// to consume the key — on rinch-web that also `preventDefault`s it, so a
/// consumed ArrowDown does not scroll the page.
///
/// This is for a popup that owns the keyboard **while it is open** (issue
/// #434, the `Select` option list, whose focus stays on its trigger). Push it
/// when the popup opens and drop the handle when it closes (and on unmount); an
/// entry is never offered a key while focus is outside `owner`, so a key typed
/// into another field goes to that field.
///
/// `on_focus_leave` is called when focus moves and is no longer inside
/// `owner` — see [`notify_focus_moved`] — and when the window loses the
/// keyboard, wherever the focus is — see [`notify_window_blurred`] (#1171). A
/// popup that should close when focus leaves it (a listbox) closes there; pass
/// `|| {}` for one that should not.
///
/// It is offered Escape like any key; a popup whose Escape is a dismiss entry
/// should decline it and let the dismiss scan run.
///
/// Document, owner-scope and liveness rules are exactly
/// [`push_dismiss_handler`]'s; the document is `owner`'s.
pub fn push_key_handler(
    owner: &NodeHandle,
    on_key: impl Fn(&super::KeyEventData) -> bool + 'static,
    on_focus_leave: impl Fn() + 'static,
) -> DismissHandle {
    push(
        owner.doc_key(),
        Some(owner.clone()),
        Handler::Keys {
            owner: owner.clone(),
            on_key: Rc::new(on_key),
            on_focus_leave: Rc::new(on_focus_leave),
        },
    )
}

/// Whether the focused element of `owner`'s document is `owner` or inside it.
/// An unknown focus (`None`) is inside nothing.
fn focus_within(owner: &NodeHandle) -> bool {
    let Some(mut node) = owner.active_element() else {
        return false;
    };
    loop {
        if node.node_id() == owner.node_id() {
            return true;
        }
        match node.parent_node() {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// Whether `node` is a strict descendant of `ancestor` (same document).
fn strictly_inside(node: &NodeHandle, ancestor: &NodeHandle) -> bool {
    if node.doc_key() != ancestor.doc_key() || node.node_id() == ancestor.node_id() {
        return false;
    }
    let mut cur = node.parent_node();
    while let Some(n) = cur {
        if n.node_id() == ancestor.node_id() {
            return true;
        }
        cur = n.parent_node();
    }
    false
}

/// Reorder a topmost-first list of anchors so that every entry comes after
/// the entries whose anchors lie inside its own (#803), keeping the LIFO order
/// otherwise. Returns indices into `anchors`.
fn dom_order(anchors: &[Option<NodeHandle>]) -> Vec<usize> {
    fn visit(i: usize, anchors: &[Option<NodeHandle>], seen: &mut [bool], out: &mut Vec<usize>) {
        seen[i] = true;
        if let Some(outer) = &anchors[i] {
            for j in 0..anchors.len() {
                if !seen[j]
                    && anchors[j]
                        .as_ref()
                        .is_some_and(|a| strictly_inside(a, outer))
                {
                    visit(j, anchors, seen, out);
                }
            }
        }
        out.push(i);
    }
    let mut seen = vec![false; anchors.len()];
    let mut out = Vec::with_capacity(anchors.len());
    for i in 0..anchors.len() {
        if !seen[i] {
            visit(i, anchors, &mut seen, &mut out);
        }
    }
    out
}

fn push(doc_key: u64, anchor: Option<NodeHandle>, handler: Handler) -> DismissHandle {
    let id = NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    let entry = Entry {
        id,
        doc: doc_identity(doc_key),
        owner: current_owner(),
        anchor,
        handler,
    };
    STACK.with_mut(|s| s.push(entry));
    DismissHandle(id)
}

/// Offer "dismiss" to the stack, topmost first. Returns whether a handler took it.
///
/// [`dispatch_keyboard_event`](super::dispatch_keyboard_event) calls this for an
/// Escape press. A shell with another gesture that means *close the topmost
/// overlay* — Android's system Back, say — can call it directly.
///
/// **A direct caller owns whatever its handlers deferred.** A handler that
/// cannot finish the job in an `Fn() -> bool` will park the request somewhere
/// and consume the key, trusting its caller to answer it: the desktop runtime's
/// open-`<select>` entry does exactly that, and `RinchApp::handle_event` drains
/// it the moment this function returns. Call this from somewhere else and that
/// drain does not happen, so the gesture looks inert. Drain the same state the
/// Escape path does.
///
/// Handlers run with **no borrow of the stack held**, because closing an overlay
/// is very likely to unmount it, which drops its [`DismissHandle`] and mutates
/// the stack from inside the handler.
///
/// The scan works from a **snapshot**, and re-checks liveness and the document
/// per candidate but not *"is this entry still registered"*. So a handler that
/// answers `false` and, as a side effect, releases another entry's handle would
/// leave that released handler still reachable from the snapshot for the rest
/// of this scan. No shipped handler can do it — every component's `false` path
/// is a bare `opened_fn()` read with no side effect, and the `true` path stops
/// the scan — but a handler that does real work on its `false` path should know
/// the snapshot is not revalidated.
pub fn dispatch_dismiss() -> bool {
    // A direct call answers no key, even from inside an Escape's own scan
    // (a handler dismissing programmatically): `dismiss_key` reads `None`.
    let _key = super::keyboard::DismissKeyGuard::set(None);
    scan_dismiss()
}

/// The dismiss scan itself, under whatever [`super::dismiss_key`] the caller
/// set: [`dispatch_dismiss`] sets none, the Escape path its press.
pub(super) fn scan_dismiss() -> bool {
    scan(false, None, |handler| match handler {
        Handler::Dismiss(f) => f(),
        Handler::Keys { .. } => false,
    })
}

/// Offer a key press to the key handlers ([`push_key_handler`]), topmost first.
/// Returns whether one consumed it. Dismiss entries, and key entries whose
/// owner does not hold the focus, are passed over.
pub(crate) fn dispatch_key_handlers(key: &super::KeyEventData) -> bool {
    scan(true, None, |handler| match handler {
        Handler::Keys { owner, on_key, .. } => focus_within(owner) && on_key(key),
        Handler::Dismiss(_) => false,
    })
}

/// Tell the key handlers ([`push_key_handler`]) that focus has moved in the
/// document `doc_key` names: every live key entry of that document whose owner
/// no longer holds the focus has its `on_focus_leave` called.
///
/// Called by each backend after a focus transition has completed — the
/// desktop runtime after the focus arbiter's transition (with its blur work),
/// rinch-web from its document `focusin`/`focusout` listeners — so that a popup
/// closes when focus leaves it rather than at the next key. Every entry is
/// visited (it is not a consume-and-stop scan), with no borrow of the stack
/// held, since a callback typically closes its popup and so releases its entry.
pub fn notify_focus_moved(doc_key: u64) {
    scan(true, Some(doc_identity(doc_key)), |handler| {
        if let Handler::Keys {
            owner,
            on_focus_leave,
            ..
        } = handler
            && !focus_within(owner)
        {
            on_focus_leave();
        }
        false
    });
}

/// Tell the key handlers ([`push_key_handler`]) of the document `doc_key`
/// names that the **window** has lost the keyboard: every live key entry of
/// that document has its `on_focus_leave` called, whether or not its owner
/// still holds the document's focus (issue #1171).
///
/// A window blur is not a focus move inside the document: the focused element
/// stays focused (desktop keeps the arbiter's claim, #147/#226; a browser
/// leaves `document.activeElement` alone), so [`notify_focus_moved`] closes
/// nothing for it. But a popup that owns the keyboard while it is open — a
/// native `<select>`'s list, Mantine's `Select` dropdown — closes when the
/// window loses focus, and so does one built on a key entry. Called by the
/// desktop runtime from `PlatformEvent::WindowFocus(false)` and by rinch-web
/// from a `window` `blur`. Nothing is called when the window comes back.
pub fn notify_window_blurred(doc_key: u64) {
    scan(true, Some(doc_identity(doc_key)), |handler| {
        if let Handler::Keys { on_focus_leave, .. } = handler {
            on_focus_leave();
        }
        false
    });
}

/// The scan both dispatches share: topmost first, dead owners pruned, other
/// documents skipped, and only entries of one kind (`keys`) asked. `doc`
/// overrides the dispatching document the entries are matched against.
fn scan(keys: bool, doc: Option<Option<u64>>, ask: impl Fn(&Handler) -> bool) -> bool {
    let caller = doc.unwrap_or_else(current_dispatching_doc);

    // Snapshot topmost-first. Cloning the `Rc`s is what lets user code run
    // outside the borrow; the ids let us prune afterwards even though the stack
    // may have been rearranged in the meantime. Only the entries this scan can
    // ask are kept — the right kind, this document, a live owner — so the
    // reorder below runs over those alone; dead ones are noted for the prune.
    type Candidate = (u64, Option<Owner>, Handler);
    let mut dead: Vec<u64> = Vec::new();
    let (snapshot, anchors): (Vec<Candidate>, Vec<Option<NodeHandle>>) = STACK.with(|s| {
        s.iter()
            .rev()
            .filter(|e| {
                // A disposed component's handler reads freed signals — never
                // run it.
                if e.owner.as_ref().is_some_and(|o| !o.is_alive()) {
                    dead.push(e.id);
                    return false;
                }
                // An entry of the other kind, or of another document, is not
                // asked.
                doc_matches(e.doc, caller) && matches!(e.handler, Handler::Keys { .. }) == keys
            })
            .map(|e| ((e.id, e.owner.clone(), e.handler.clone()), e.anchor.clone()))
            .unzip()
    });
    // The DOM nesting goes ahead of the registration order (#803). Read before
    // any handler runs: a handler may close and detach its overlay. One entry
    // has nothing to reorder (the common case: the walk is O(n² × depth)).
    let candidates: Vec<Candidate> = if snapshot.len() <= 1 {
        snapshot
    } else {
        let mut snapshot: Vec<Option<Candidate>> = snapshot.into_iter().map(Some).collect();
        dom_order(&anchors)
            .into_iter()
            .filter_map(|i| snapshot[i].take())
            .collect()
    };

    let mut consumed = false;
    for (id, owner, handler) in candidates {
        // An earlier handler of this scan may have disposed this one's owner.
        if owner.as_ref().is_some_and(|o| !o.is_alive()) {
            dead.push(id);
            continue;
        }
        // A transaction for the handler (`crate::reactive::batch`). From the
        // Escape path this joins the one `dispatch_keyboard_event` opened; it
        // is a transaction of its own only for a direct `dispatch_dismiss`
        // (Android Back). Untracked (#931): `dispatch_dismiss` is public, so it
        // can be called from inside an effect, and a handler's reads (an
        // overlay's `opened_fn`) must not subscribe that effect.
        let took = crate::reactive::batch(|| {
            crate::reactive::untracked_handler(|| match &owner {
                Some(o) => o.run(|| ask(&handler)),
                None => ask(&handler),
            })
        });
        if took {
            consumed = true;
            break;
        }
    }

    // Prune what we found dead. Entries are moved out and dropped *after* the
    // borrow ends: a handler is arbitrary user state whose `Drop` may re-enter.
    if !dead.is_empty() {
        let reaped = STACK.try_with_mut(|stack| {
            let mut out = Vec::new();
            let mut i = 0;
            while i < stack.len() {
                if dead.contains(&stack[i].id) {
                    out.push(stack.remove(i));
                } else {
                    i += 1;
                }
            }
            out
        });
        drop(reaped);
    }

    consumed
}

/// Remove the entry with `id`, if it is still there.
///
/// The entry is taken out under the borrow and dropped outside it — its handler
/// closes over user state whose `Drop` may itself touch this stack.
/// `try_borrow_mut` because this runs from [`DismissHandle`]'s `Drop`, which a
/// panic can drive while the stack is already borrowed.
fn remove(id: u64) {
    // `try_with`: a handle held in another thread-local (a component's drag
    // state) can be dropped at thread exit, after the stack is gone; there is
    // nothing left to release then (#2091).
    let reaped = STACK.try_with_mut(|stack| {
        stack
            .iter()
            .position(|e| e.id == id)
            .map(|i| stack.remove(i))
    });
    if reaped.is_none() && STACK.is_borrowed() {
        // Unreachable today: every mutable borrow of `STACK` either runs no
        // user code under it (`push`) or moves entries out rather than
        // dropping them under it (the prune). Said out loud anyway, because
        // failing here leaves a *released* handler in the stack, still
        // answering Escape, and a silent no-op in a release path is the
        // family this codebase keeps being bitten by.
        debug_assert!(false, "dismiss stack borrowed while releasing entry {id}");
        tracing::warn!("dismiss stack borrowed while releasing entry {id}; entry leaked");
    }
    drop(reaped.flatten());
}

/// How many handlers are registered on this thread. Diagnostics and tests only.
#[doc(hidden)]
pub fn dismiss_handler_count() -> usize {
    STACK.with(|s| s.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::push_dispatching_doc;
    use crate::reactive::{Scope, Signal};
    use std::cell::{Cell as StdCell, RefCell};

    /// Every test shares one thread-local stack, and `cargo test` reuses
    /// threads. Start from empty so an earlier test's leaked handle cannot
    /// answer this one's Escape.
    fn clear_stack() {
        let reaped = STACK.with_mut(|s| std::mem::take(&mut **s));
        drop(reaped);
    }

    /// A handler that records that it ran and consumes when `open`.
    fn recorder(open: bool) -> (Rc<StdCell<u32>>, impl Fn() -> bool) {
        let hits = Rc::new(StdCell::new(0u32));
        let h = hits.clone();
        (hits, move || {
            h.set(h.get() + 1);
            open
        })
    }

    #[test]
    fn the_topmost_open_handler_consumes_and_the_ones_below_are_not_asked() {
        clear_stack();
        let (outer_hits, outer) = recorder(true);
        let (inner_hits, inner) = recorder(true);
        let _outer = push_dismiss_handler(0, outer);
        let _inner = push_dismiss_handler(0, inner);

        assert!(dispatch_dismiss(), "an open handler consumes Escape");
        assert_eq!(inner_hits.get(), 1, "the topmost handler is asked");
        assert_eq!(
            outer_hits.get(),
            0,
            "a consumed key must not reach the handler below — LIFO, not broadcast"
        );
    }

    /// The fixed point this whole module exists to avoid: ask the stack from the
    /// *front* and the two-modal case still looks right whenever both are open,
    /// because either answer closes *a* modal. It only diverges when the outer
    /// one is closed, which is the case a front-to-back scan gets wrong — and
    /// the case `Modal`'s "stays mounted while closed" makes ordinary.
    #[test]
    fn a_closed_handler_is_passed_over_rather_than_consuming() {
        clear_stack();
        let (closed_hits, closed) = recorder(false);
        let (open_hits, open) = recorder(true);
        let _closed_below = push_dismiss_handler(0, closed);
        let _open_above = push_dismiss_handler(0, open);

        assert!(dispatch_dismiss());
        assert_eq!(open_hits.get(), 1);
        assert_eq!(closed_hits.get(), 0, "the open one above it consumed first");

        clear_stack();
        let (closed_hits, closed) = recorder(false);
        let (open_hits, open) = recorder(true);
        let _open_below = push_dismiss_handler(0, open);
        let _closed_above = push_dismiss_handler(0, closed);

        assert!(dispatch_dismiss());
        assert_eq!(closed_hits.get(), 1, "the closed one is asked first");
        assert_eq!(
            open_hits.get(),
            1,
            "and declining passes the key down to the open one below"
        );
    }

    #[test]
    fn a_stack_of_closed_handlers_leaves_the_key_to_the_app() {
        clear_stack();
        let (hits, closed) = recorder(false);
        let _a = push_dismiss_handler(0, closed);
        let (_hits_b, closed_b) = recorder(false);
        let _b = push_dismiss_handler(0, closed_b);

        assert!(
            !dispatch_dismiss(),
            "nothing consumed it, so the app still sees Escape"
        );
        assert_eq!(hits.get(), 1, "both were asked");
    }

    #[test]
    fn dropping_the_handle_releases_the_handler() {
        clear_stack();
        let (hits, open) = recorder(true);
        let handle = push_dismiss_handler(0, open);
        assert!(dispatch_dismiss());
        assert_eq!(hits.get(), 1);

        drop(handle);
        assert!(!dispatch_dismiss(), "a released handler is not asked");
        assert_eq!(hits.get(), 1);
        assert_eq!(dismiss_handler_count(), 0, "and its entry is gone");
    }

    /// Liveness is not redundant with the handle: a handler whose handle was
    /// leaked (or outlived by its component's state) must still stop being
    /// asked, because it closes over signals the component already freed.
    /// This is the #183 rule, and it is what the handle alone cannot give.
    #[test]
    fn a_handler_whose_scope_was_disposed_is_never_run_and_does_not_block_the_one_below() {
        clear_stack();
        let (below_hits, below) = recorder(true);
        let _below = push_dismiss_handler(0, below);

        let (doomed_hits, doomed) = recorder(true);
        let scope = Scope::new();
        // Leak the handle deliberately: the point is that liveness alone is
        // enough, with nothing eagerly removing the entry.
        let leaked = scope.run(|| push_dismiss_handler(0, doomed));
        std::mem::forget(leaked);
        assert_eq!(dismiss_handler_count(), 2);

        scope.dispose();
        assert!(
            dispatch_dismiss(),
            "the disposed handler must not swallow the key"
        );
        assert_eq!(
            doomed_hits.get(),
            0,
            "a disposed component's handler never runs"
        );
        assert_eq!(
            below_hits.get(),
            1,
            "the key falls through to the one below"
        );
        assert_eq!(
            dismiss_handler_count(),
            1,
            "and the dead entry is reaped as it is passed"
        );
    }

    /// The actual #183 shape: the handler reads a signal its component owns.
    /// Reading a freed signal panics, so "never run again" is load-bearing.
    #[test]
    fn a_disposed_handlers_freed_signal_is_never_read() {
        clear_stack();
        let scope = Scope::new();
        let leaked = scope.run(|| {
            let open = Signal::new(true);
            push_dismiss_handler(0, move || open.get())
        });
        std::mem::forget(leaked);
        scope.dispose();
        assert!(!dispatch_dismiss(), "would panic on a freed signal");
    }

    /// The handler runs inside its own scope, so whatever it allocates belongs
    /// to the component rather than to whatever the event loop was doing.
    #[test]
    fn a_handler_runs_with_its_own_scope_as_the_ambient_owner() {
        clear_stack();
        let scope = Scope::new();
        let seen = Rc::new(StdCell::new(false));
        let s = seen.clone();
        let owner = scope.run(current_owner).expect("a live scope");
        let handle = scope.run(|| {
            push_dismiss_handler(0, move || {
                s.set(current_owner().is_some_and(|o| o == owner));
                true
            })
        });
        assert!(dispatch_dismiss());
        assert!(seen.get(), "the handler's ambient owner is its own scope");
        drop(handle);
    }

    /// #134/#139: two documents on one thread share this stack. One document's
    /// Escape must not close the other's modal.
    #[test]
    fn another_documents_escape_does_not_reach_this_documents_overlay() {
        clear_stack();
        let (doc_one_hits, one) = recorder(true);
        let _one = push_dismiss_handler(1, one);

        {
            let _dispatching = push_dispatching_doc(2);
            assert!(
                !dispatch_dismiss(),
                "document 2's Escape must not close document 1's overlay"
            );
        }
        assert_eq!(doc_one_hits.get(), 0);

        {
            let _dispatching = push_dispatching_doc(1);
            assert!(dispatch_dismiss(), "its own document's Escape does");
        }
        assert_eq!(doc_one_hits.get(), 1);
    }

    /// Both halves of the permissive rule: a handler registered with no document
    /// serves every document (a headless host, a test), and a dispatch with no
    /// document reaches every handler (rinch-web's key on no root, #2811).
    #[test]
    fn a_document_less_registration_or_dispatch_stays_permissive() {
        clear_stack();
        let (hits, open) = recorder(true);
        let _ownerless = push_dismiss_handler(0, open);
        {
            let _dispatching = push_dispatching_doc(7);
            assert!(dispatch_dismiss(), "doc 0 is the no-document sentinel");
        }
        assert_eq!(hits.get(), 1);

        clear_stack();
        let (hits, open) = recorder(true);
        let _in_doc_7 = push_dismiss_handler(7, open);
        assert!(
            dispatch_dismiss(),
            "a dispatch outside any document reaches every handler"
        );
        assert_eq!(hits.get(), 1);
    }

    /// Closing an overlay unmounts it, which drops its handle from *inside* the
    /// handler. A borrow held across the call would make that a `BorrowMutError`.
    #[test]
    fn a_handler_may_release_itself_while_it_runs() {
        clear_stack();
        let slot: Rc<RefCell<Option<DismissHandle>>> = Rc::new(RefCell::new(None));
        let s = slot.clone();
        let handle = push_dismiss_handler(0, move || {
            s.borrow_mut().take();
            true
        });
        *slot.borrow_mut() = Some(handle);

        assert!(dispatch_dismiss());
        assert_eq!(
            dismiss_handler_count(),
            0,
            "the handler released itself from inside its own call"
        );
        assert!(!dispatch_dismiss());
    }

    /// And the other re-entrant direction: a handler that opens a new overlay.
    #[test]
    fn a_handler_may_push_a_new_handler_while_it_runs() {
        clear_stack();
        let slot: Rc<RefCell<Vec<DismissHandle>>> = Rc::new(RefCell::new(Vec::new()));
        let s = slot.clone();
        let first = push_dismiss_handler(0, move || {
            s.borrow_mut().push(push_dismiss_handler(0, || true));
            true
        });
        assert!(dispatch_dismiss());
        assert_eq!(dismiss_handler_count(), 2);
        drop(first);
        drop(slot);
        assert_eq!(dismiss_handler_count(), 0);
    }

    // ------------------------------------------------ key handlers (#434)

    use crate::dom::mock::MockDomDocument;
    use crate::dom::{DomDocument, DomTree, NodeHandle};
    use crate::events::{KeyEventData, KeyEventKind, dispatch_keyboard_event};

    fn press(key: &str) -> KeyEventData {
        KeyEventData::new(key, key)
    }

    /// A mock document holding `body > owner > inner` and `body > other`, with
    /// `inner` focused — the shape of a combobox (owner = the component root,
    /// inner = its trigger) beside another field.
    struct Doc {
        _doc: Rc<RefCell<MockDomDocument>>,
        owner: NodeHandle,
        inner: NodeHandle,
        other: NodeHandle,
    }

    fn doc() -> Doc {
        let doc = Rc::new(RefCell::new(MockDomDocument::new()));
        let dyn_doc: Rc<RefCell<dyn DomDocument>> = doc.clone();
        let weak = Rc::downgrade(&dyn_doc);
        let (owner, inner, other) = {
            let mut d = doc.borrow_mut();
            let body = d.body();
            let owner = d.create_element("div");
            let inner = d.create_element("div");
            let other = d.create_element("input");
            d.append_child(body, owner);
            d.append_child(owner, inner);
            d.append_child(body, other);
            (owner, inner, other)
        };
        let h = |id| NodeHandle::new(id, weak.clone());
        let doc_out = Doc {
            owner: h(owner),
            inner: h(inner),
            other: h(other),
            _doc: doc,
        };
        doc_out.inner.focus();
        doc_out
    }

    /// **#803.** An entry anchored *inside* another entry's anchor is asked
    /// first, even though it was pushed first — `Modal { Popover { … } }`
    /// renders, and registers, the popover before the modal. Both are open, so
    /// the fixture counts which one answered: "something closed" passes
    /// against LIFO too. A third, unrelated entry pushed later (`other`, a
    /// sibling) still goes first: the DOM order replaces LIFO only between
    /// entries it relates.
    #[test]
    fn an_entry_anchored_inside_another_is_asked_before_it_whatever_the_push_order() {
        clear_stack();
        let d = doc();
        let (inner_hits, inner_f) = recorder(true);
        let (outer_hits, outer_f) = recorder(true);
        let _inner = push_dismiss_handler_within(&d.inner, inner_f);
        let _outer = push_dismiss_handler_within(&d.owner, outer_f);

        assert!(dispatch_dismiss());
        assert_eq!(inner_hits.get(), 1, "the overlay inside answers Escape");
        assert_eq!(outer_hits.get(), 0, "and the one around it does not");

        // An unrelated entry pushed later keeps LIFO's place on top.
        let (other_hits, other_f) = recorder(true);
        let _other = push_dismiss_handler_within(&d.other, other_f);
        assert!(dispatch_dismiss());
        assert_eq!(other_hits.get(), 1, "the later, unrelated entry goes first");
        assert_eq!(inner_hits.get(), 1);
        assert_eq!(outer_hits.get(), 0);
    }

    /// The reorder is transitive and leaves equal anchors in LIFO order.
    #[test]
    fn dom_order_puts_descendants_first_and_keeps_lifo_otherwise() {
        let d = doc();
        // Topmost first: owner, other, inner, owner(again).
        let anchors = vec![
            Some(d.owner.clone()),
            Some(d.other.clone()),
            Some(d.inner.clone()),
            None,
            Some(d.owner.clone()),
        ];
        assert_eq!(dom_order(&anchors), vec![2, 0, 1, 3, 4]);
    }

    /// A key handler hears presses — any key, not just Escape — and never a
    /// release; a dismiss entry never hears a non-Escape key.
    #[test]
    fn a_key_handler_is_offered_every_press_and_no_release() {
        clear_stack();
        let d = doc();
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let s = seen.clone();
        let (dismiss_hits, dismiss) = recorder(true);
        let _d = push_dismiss_handler(0, dismiss);
        let _k = push_key_handler(
            &d.owner,
            move |k| {
                s.borrow_mut().push(k.key.clone());
                k.key == "ArrowDown"
            },
            || {},
        );

        assert!(dispatch_keyboard_event(&press("ArrowDown")));
        assert!(
            !dispatch_keyboard_event(&press("x")),
            "declined: not consumed"
        );
        assert!(!dispatch_keyboard_event(
            &press("ArrowDown").with_kind(KeyEventKind::Up)
        ));
        assert_eq!(*seen.borrow(), ["ArrowDown", "x"], "no release reached it");
        assert_eq!(dismiss_hits.get(), 0, "a dismiss entry hears only Escape");

        // Escape: offered to the key handler, declined, then dismissed.
        assert!(dispatch_keyboard_event(&press("Escape")));
        assert_eq!(seen.borrow().last().map(String::as_str), Some("Escape"));
        assert_eq!(dismiss_hits.get(), 1);
    }

    /// LIFO among key handlers, and a released one is asked nothing.
    #[test]
    fn key_handlers_are_topmost_first_and_released_on_drop() {
        clear_stack();
        let d = doc();
        let below = Rc::new(StdCell::new(0u32));
        let b = below.clone();
        let _below = push_key_handler(
            &d.owner,
            move |_| {
                b.set(b.get() + 1);
                true
            },
            || {},
        );
        let above = push_key_handler(&d.owner, |_| true, || {});
        assert!(dispatch_keyboard_event(&press("ArrowUp")));
        assert_eq!(below.get(), 0, "the topmost consumed first");
        drop(above);
        assert!(dispatch_keyboard_event(&press("ArrowUp")));
        assert_eq!(below.get(), 1);
    }

    /// A key handler whose component was disposed is never run.
    #[test]
    fn a_dead_owners_key_handler_is_not_run() {
        clear_stack();
        let d = doc();
        let ran = Rc::new(StdCell::new(false));
        let r = ran.clone();
        let scope = Scope::new();
        let handle = scope.run(|| {
            push_key_handler(
                &d.owner,
                move |_| {
                    r.set(true);
                    true
                },
                || {},
            )
        });
        scope.dispose();
        assert!(!dispatch_keyboard_event(&press("ArrowDown")));
        assert!(!ran.get());
        drop(handle);
    }

    /// The review of PR #1165: an open popup took every key in the document.
    /// A key entry is offered keys only while the focus is inside its owner —
    /// the owner itself or a descendant — and never while focus is elsewhere
    /// or unknown.
    #[test]
    fn a_key_handler_is_offered_keys_only_while_focus_is_inside_its_owner() {
        clear_stack();
        let d = doc();
        let hits = Rc::new(StdCell::new(0u32));
        let h = hits.clone();
        let _k = push_key_handler(
            &d.owner,
            move |_| {
                h.set(h.get() + 1);
                true
            },
            || {},
        );

        assert!(
            dispatch_keyboard_event(&press("a")),
            "focus on a descendant"
        );
        d.owner.focus();
        assert!(dispatch_keyboard_event(&press("a")), "focus on the owner");
        assert_eq!(hits.get(), 2);

        d.other.focus();
        assert!(
            !dispatch_keyboard_event(&press("a")),
            "focus on another field: its key is not the popup's"
        );
        assert_eq!(hits.get(), 2, "and the handler is not even asked");
    }

    /// `notify_focus_moved` calls `on_focus_leave` for an entry whose owner no
    /// longer holds the focus, and not for one whose owner still does.
    #[test]
    fn notify_focus_moved_calls_on_focus_leave_only_when_focus_left() {
        clear_stack();
        let d = doc();
        let left = Rc::new(StdCell::new(0u32));
        let l = left.clone();
        let _k = push_key_handler(&d.owner, |_| true, move || l.set(l.get() + 1));

        d.owner.focus();
        notify_focus_moved(d.owner.doc_key());
        assert_eq!(left.get(), 0, "focus moved within the owner");

        d.other.focus();
        notify_focus_moved(d.owner.doc_key());
        assert_eq!(left.get(), 1, "focus left the owner");
    }

    /// `notify_window_blurred` calls `on_focus_leave` for a key entry whose
    /// owner still holds the focus (#1171), where `notify_focus_moved` does
    /// not; a dismiss entry is not asked, and an entry of another document is
    /// left alone.
    #[test]
    fn notify_window_blurred_calls_on_focus_leave_while_focus_stays_1171() {
        clear_stack();
        let d = doc();
        let left = Rc::new(StdCell::new(0u32));
        let l = left.clone();
        let _k = push_key_handler(&d.owner, |_| true, move || l.set(l.get() + 1));
        let dismissed = Rc::new(StdCell::new(0u32));
        let dm = dismissed.clone();
        let _e = push_dismiss_handler(d.owner.doc_key(), move || {
            dm.set(dm.get() + 1);
            true
        });

        d.owner.focus();
        notify_focus_moved(d.owner.doc_key());
        assert_eq!(left.get(), 0, "control: focus is still in the owner");

        let other = doc();
        notify_window_blurred(other.owner.doc_key());
        assert_eq!(left.get(), 0, "another document's window blur");

        notify_window_blurred(d.owner.doc_key());
        assert_eq!(left.get(), 1, "the window lost the keyboard");
        assert_eq!(dismissed.get(), 0, "a dismiss entry is not asked");
    }
}

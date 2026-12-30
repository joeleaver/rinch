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
//!
//! **An open menu's keys do not depend on the focus** (#3090).
//! [`push_popup_key_handler`] is the same entry without the owner rule: a
//! context menu opened by a right press has no focus inside it, and takes the
//! arrows all the same. Its answer has a third value,
//! [`PopupKeyAnswer::KeepForDefault`]: the key is the popup's, and what it does
//! is the backend's own default (Enter on the focused item), so the app-wide
//! listeners are passed over and the default runs. **Whoever has the keyboard
//! inside the popup comes before it**: a registered widget or a render surface
//! in the popup's `root` is offered the key first, and the popup what it
//! leaves; one outside does not keep the popup from its keys. The backend knows
//! those holders, so the scan has it offer them the key when it reaches the
//! popup's entry ([`offer_popup_key`](super::offer_popup_key)'s `holder`).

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

/// What a popup that owns the keyboard says about a key press
/// ([`push_popup_key_handler`], [`offer_popup_key`](super::offer_popup_key)).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopupKeyAnswer {
    /// Not the popup's: the next entry, the dismiss stack, the app-wide
    /// listeners and the defaults are offered it as if the popup were closed.
    #[default]
    Pass,
    /// Used: nothing else sees it.
    Consume,
    /// The popup's, and its effect is the platform's default action (Enter or
    /// Space activating the focused item, Tab leaving it): no other entry and
    /// no app-wide listener is offered it, and the default runs.
    KeepForDefault,
}

/// A press offered to a [`push_popup_key_handler`] entry.
#[non_exhaustive]
#[derive(Debug, Clone, Copy)]
pub struct PopupKeyPress<'a> {
    /// The key.
    pub key: &'a super::KeyEventData,
    /// An auto-repeat of the key that was going down when the entry was
    /// pushed: the shortcut that opened the popup, still held. Always `false`
    /// under a host that does not report fresh presses
    /// ([`note_fresh_key_press`](super::note_fresh_key_press)).
    pub held_since_open: bool,
}

/// A registered [`push_popup_key_handler`] callback.
type PopupKeyFn = Rc<dyn Fn(PopupKeyPress<'_>) -> PopupKeyAnswer>;

/// What an entry answers: Escape alone, or every key press.
#[derive(Clone)]
enum Handler {
    Dismiss(DismissFn),
    Keys {
        owner: NodeHandle,
        on_key: KeyFn,
        on_focus_leave: LeaveFn,
    },
    /// Every key press, wherever the focus is.
    Popup {
        root: NodeHandle,
        on_key: PopupKeyFn,
        /// The newest fresh key press when it was pushed.
        opened_by: Option<(u64, String)>,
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

/// Push a key handler for an open popup that owns the keyboard **wherever the
/// focus is**: a menu, which a right press opens with no focus inside it
/// (issue #3090). [`push_key_handler`]'s stage, stack and lifetime rules, with
/// these differences:
///
/// - it is offered a press whatever is focused. A registered widget or a
///   render surface that has the keyboard inside `root` is asked first; what a
///   text field or an editor does with a key is a default action, so the
///   handler must itself leave a focused one its keys;
/// - it is not offered a key an input method is composing with;
/// - it answers a [`PopupKeyAnswer`], so it can claim a key and leave its
///   effect to the default action;
/// - it has no focus-leave callback (push a [`push_key_handler`] entry for
///   that).
///
/// `root` is the popup's root: it names the document and orders the entry by
/// the DOM, an entry inside another's root first (#803). Push it at open and
/// drop the handle at close and on unmount. Leave Escape to a dismiss entry
/// ([`push_dismiss_handler_within`]), as with [`push_key_handler`].
pub fn push_popup_key_handler(
    root: &NodeHandle,
    on_key: impl Fn(PopupKeyPress<'_>) -> PopupKeyAnswer + 'static,
) -> DismissHandle {
    push(
        root.doc_key(),
        Some(root.clone()),
        Handler::Popup {
            root: root.clone(),
            on_key: Rc::new(on_key),
            opened_by: super::app_key::last_fresh_key_press(),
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
        Handler::Keys { .. } | Handler::Popup { .. } => false,
    })
}

/// Offer a key press to the key handlers ([`push_key_handler`],
/// [`push_popup_key_handler`]), topmost first, until one claims it. Dismiss
/// entries, and key entries whose owner does not hold the focus, are passed
/// over; so are the focus-free entries while an input method is `composing`.
///
/// `holder` is [`offer_popup_key`](super::offer_popup_key)'s. It is not asked
/// for Escape, which is the dismiss stack's.
pub(crate) fn dispatch_key_handlers(
    key: &super::KeyEventData,
    composing: bool,
    mut holder: impl FnMut(&NodeHandle) -> Option<bool>,
) -> PopupKeyAnswer {
    let fresh = super::app_key::first_offer_of_fresh_press(&key.code);
    let answer = Cell::new(PopupKeyAnswer::Pass);
    let holder_heard = Cell::new(false);
    let first = |handler: &Handler| match handler {
        Handler::Popup { root, .. } if !holder_heard.get() && !composing && key.key != "Escape" => {
            let took = holder(root);
            holder_heard.set(took.is_some());
            if took == Some(true) {
                answer.set(PopupKeyAnswer::Consume);
            }
            took
        }
        _ => None,
    };
    scan_with(true, None, first, |handler| {
        answer.set(match handler {
            Handler::Keys { owner, on_key, .. } if focus_within(owner) && on_key(key) => {
                PopupKeyAnswer::Consume
            }
            Handler::Popup {
                on_key, opened_by, ..
            } if !composing => {
                let answer = on_key(PopupKeyPress {
                    key,
                    held_since_open: opened_by
                        .as_ref()
                        .is_some_and(|(_, code)| *code == key.code)
                        && *opened_by == super::app_key::last_fresh_key_press(),
                });
                if answer == PopupKeyAnswer::Consume && fresh && !holder_heard.get() {
                    super::app_key::note_popup_took(&key.code);
                }
                answer
            }
            _ => PopupKeyAnswer::Pass,
        });
        answer.get() != PopupKeyAnswer::Pass
    });
    answer.get()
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
    scan_with(keys, doc, |_| None, ask)
}

/// [`scan`], with `first` called before each entry is asked, outside the
/// entry's transaction and owner. `Some(true)` consumes. After `Some(false)`
/// it has run code of the app's, so an entry released since is not asked.
fn scan_with(
    keys: bool,
    doc: Option<Option<u64>>,
    mut first: impl FnMut(&Handler) -> Option<bool>,
    ask: impl Fn(&Handler) -> bool,
) -> bool {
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
                doc_matches(e.doc, caller) && matches!(e.handler, Handler::Dismiss(_)) != keys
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
    let mut recheck = false;
    for (id, owner, handler) in candidates {
        match first(&handler) {
            Some(true) => {
                consumed = true;
                break;
            }
            Some(false) => recheck = true,
            None => {}
        }
        if recheck && !STACK.with(|s| s.iter().any(|e| e.id == id)) {
            continue;
        }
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
#[path = "dismiss_tests.rs"]
mod tests;

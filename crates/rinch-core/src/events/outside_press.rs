//! Light dismiss: a pointer press outside an overlay, seen without covering
//! the page (issue #2168).
//!
//! A full-window invisible backdrop is how rinch's overlays have caught an
//! outside click, and for a modal one that is right: the page behind it is
//! inert. For a `Popover` it is not. Chrome's `popover="auto"` closes on a
//! press outside it, and the press and its click **still reach** the element
//! under the pointer; hover keeps working, because nothing covers the page.
//! Mantine's `Popover` does the same (`useClickOutside`, a `mousedown`
//! listener on the document). A backdrop cannot: it is the thing the press
//! lands on.
//!
//! So this is a registry, not a box. An overlay registers its **root** and a
//! callback ([`push_outside_press_handler`]); each backend calls
//! [`dispatch_outside_press`] once per pointer press, of any button, with the
//! node the press landed on, **before** the press is delivered. Every entry
//! whose root does not contain that node is told, and the press then goes on
//! to its target as usual. The callback decides whether it is open: like the
//! dismiss stack's, the check is made at dispatch, because a component renders
//! once and a closed overlay stays mounted.
//!
//! **Inside is the DOM's inside.** An overlay written inside another one's
//! root (a `Select`, a menu, a nested `Popover`), with its own `position:
//! fixed` backdrop or not, is inside the outer root, so a press on it is not
//! outside the outer overlay — as in a browser, where light dismiss keeps
//! every popover that is an ancestor of the press's target.
//!
//! **Every entry, not the topmost.** Two unrelated open popovers both close
//! on a press outside both, as Chrome closes every `auto` popover that is not
//! an ancestor of the target. Nothing is consumed.
//!
//! **When.** On the press, as Mantine does; Chrome decides at the release of
//! a press that started outside, which differs for a drag that starts
//! outside and ends inside, and for a touch that becomes a scroll (Chrome's
//! `pointercancel` keeps the popover; here the press already closed it). Either way the close comes before the target's
//! `click`, so a press on another popover's trigger closes this one and opens
//! that one.
//!
//! **The other side.** [`push_inside_press_handler`] hears the presses that do
//! land in its root, at the same moment: for a widget that must know of any
//! press on it, whatever inside takes the press or stops it (the graph canvas,
//! #4011).
//!
//! Liveness, the owner scope and the document rule are the dismiss stack's
//! (`dismiss.rs`): a dead owner's callback is dropped, not run, and two
//! marked documents do not answer each other's presses.

use std::cell::Cell;
use std::rc::Rc;

use crate::context::{doc_identity, doc_matches};
use crate::dom::{NodeHandle, NodeId};
use crate::reactive::{Owner, current_owner};

struct Entry {
    id: u64,
    doc: Option<u64>,
    owner: Option<Owner>,
    root: NodeHandle,
    /// Which presses it is told of: those inside `root`, or those outside.
    inside: bool,
    on_press: Rc<dyn Fn() -> bool>,
}

crate::doc_keyed! {
    /// Registration order, oldest first. Swept by its entries' documents.
    static ENTRIES: crate::DocList<Entry> = crate::DocList::new(|e| e.doc);
}

thread_local! {
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

/// A live outside-press or inside-press registration. The callback is released when this
/// drops; keep it for as long as the overlay is mounted
/// (`__scope.on_cleanup(move || drop(handle))`).
#[must_use = "the callback is released the instant this handle drops — store it for as long as \
              the overlay is mounted, e.g. `__scope.on_cleanup(move || drop(handle))`"]
pub struct OutsidePressHandle(u64);

impl std::fmt::Debug for OutsidePressHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OutsidePressHandle").field(&self.0).finish()
    }
}

impl Drop for OutsidePressHandle {
    fn drop(&mut self) {
        // `try_with`: a handle can be dropped at thread exit, after the list.
        let reaped = ENTRIES.try_with_mut(|list| {
            list.iter()
                .position(|e| e.id == self.0)
                .map(|i| list.remove(i))
        });
        // Dropped outside the borrow: the callback's captures may re-enter.
        drop(reaped.flatten());
    }
}

/// Call `on_outside` for every pointer press, of any button, that lands
/// outside `root` (neither `root` nor a node inside it), in `root`'s
/// document, before the press is delivered to where it landed.
///
/// `on_outside` runs untracked and batched, inside the scope that was
/// rendering when this was called, and it is not offered a press once that
/// scope is disposed. It is called whether or not the overlay is open: check
/// there, and answer whether the press did anything (closed it) — a backend
/// does the work a close needs (a parked focus restore, a frame) only when
/// one did.
pub fn push_outside_press_handler(
    root: &NodeHandle,
    on_outside: impl Fn() -> bool + 'static,
) -> OutsidePressHandle {
    push(root, false, Rc::new(on_outside))
}

/// Call `on_inside` for every pointer press, of any button, that lands on
/// `root` or a node inside it, before the press is delivered to where it
/// landed: no handler on the way, or one that stops the press, can keep it
/// from being heard. It observes: the press goes on as if nobody had asked.
///
/// Scope, batching and lifetime are [`push_outside_press_handler`]'s.
pub fn push_inside_press_handler(
    root: &NodeHandle,
    on_inside: impl Fn() + 'static,
) -> OutsidePressHandle {
    let on_press = move || {
        on_inside();
        false
    };
    push(root, true, Rc::new(on_press))
}

fn push(root: &NodeHandle, inside: bool, on_press: Rc<dyn Fn() -> bool>) -> OutsidePressHandle {
    let id = NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    let entry = Entry {
        id,
        doc: doc_identity(root.doc_key()),
        owner: current_owner(),
        root: root.clone(),
        inside,
        on_press,
    };
    ENTRIES.with_mut(|l| l.push(entry));
    OutsidePressHandle(id)
}

/// An entry's owner and callback, as a press runs it.
type Told = (Option<Owner>, Rc<dyn Fn() -> bool>);

/// Whether the node `target` names is `root` or inside it, in `root`'s
/// document. A target no node of that document has is outside.
fn contains(root: &NodeHandle, target: NodeId) -> bool {
    let mut cur = Some(root.handle_for(target));
    while let Some(n) = cur {
        if n.node_id() == root.node_id() {
            return true;
        }
        cur = n.parent_node();
    }
    false
}

/// Tell every registered overlay of the document `doc_key` (`0`: any) whose
/// root does not contain `target` that a pointer press landed outside it, and
/// every inside-press handler whose root does.
/// `target` is the node the press landed on, `None` for a press on nothing
/// rinch knows (the page around a `rinch-web` island). Returns how many
/// overlays answered that the press did something (closed them).
///
/// A backend calls this once per press, of any button, before it delivers
/// the press.
pub fn dispatch_outside_press(doc_key: u64, target: Option<NodeId>) -> usize {
    let caller = doc_identity(doc_key);
    let mut dead = Vec::new();
    // A snapshot, so that nothing below runs under the list's borrow: reading
    // the tree can flush effects, and a callback may close and unmount its
    // overlay, either of which can push or drop an entry.
    let snapshot: Vec<(NodeHandle, bool, Told)> = ENTRIES.with(|l| {
        l.iter()
            .filter(|e| {
                if e.owner.as_ref().is_some_and(|o| !o.is_alive()) {
                    dead.push(e.id);
                    return false;
                }
                doc_matches(e.doc, caller)
            })
            .map(|e| {
                (
                    e.root.clone(),
                    e.inside,
                    (e.owner.clone(), e.on_press.clone()),
                )
            })
            .collect()
    });
    // Containment for every entry before any callback runs: the press is
    // judged against the tree it landed on.
    let told: Vec<Told> = snapshot
        .into_iter()
        .filter(|(root, inside, _)| target.is_some_and(|t| contains(root, t)) == *inside)
        .map(|(_, _, told)| told)
        .collect();
    let mut acted = 0;
    for (owner, f) in told {
        // An earlier callback of this press may have disposed this one's
        // owner.
        if owner.as_ref().is_some_and(|o| !o.is_alive()) {
            continue;
        }
        let did = crate::reactive::batch(|| {
            crate::reactive::untracked_handler(|| match &owner {
                Some(o) => o.run(|| f()),
                None => f(),
            })
        });
        acted += usize::from(did);
    }
    if !dead.is_empty() {
        // Moved out under the borrow, dropped after it.
        let reaped = ENTRIES.try_with_mut(|l| {
            let (gone, kept): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut **l)
                .into_iter()
                .partition(|e| dead.contains(&e.id));
            **l = kept;
            gone
        });
        drop(reaped);
    }
    acted
}

/// How many outside-press and inside-press handlers are registered on this thread.
/// Diagnostics and tests only.
#[doc(hidden)]
pub fn outside_press_handler_count() -> usize {
    ENTRIES.with(|l| l.len())
}

#[cfg(test)]
#[path = "outside_press_tests.rs"]
mod tests;

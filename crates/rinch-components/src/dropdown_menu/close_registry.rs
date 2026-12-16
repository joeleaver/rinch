//! The registry a menu's items find its close signal through, at click time.

use rinch_core::Signal;
use rinch_core::dom::NodeHandle;

/// Registry of live menu-close signals, keyed by the id a menu's content root
/// carries for its whole lifetime via [`MENU_CLOSE_ID_ATTR`].
///
/// Issue #714: a `DropdownMenuItem`'s click handler used to resolve its menu's
/// close signal through a thread-local the container set just before its
/// children rendered and cleared right after — a snapshot of "what is
/// rendering right now". An item inside a reactive block
/// (`if clipboard.get().is_some() { DropdownMenuItem { .. } }`) renders again
/// whenever that block's own signal changes, long after the container's own
/// `render` has returned and the thread-local is back to `None`: the item's
/// own `onclick` ran, but the lookup found nothing, and the menu stayed open.
///
/// The fix moves the lookup from render time to **click** time, and keys it
/// off the live DOM rather than off whatever happened to be rendering when the
/// item was built: a menu's content root carries [`MENU_CLOSE_ID_ATTR`] for as
/// long as the menu exists, so [`find_menu_close_signal`] — called from inside the
/// click handler, not baked into it at render — finds it by walking up from
/// whichever button was actually clicked, however late that button arrived.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
thread_local! {
    static MENU_CLOSE_REGISTRY: RefCell<HashMap<u64, Signal<bool>>> =
        RefCell::new(HashMap::new());
    /// Monotonic id source for [`MENU_CLOSE_REGISTRY`]. Never reused, so a
    /// stale id left on a long-discarded node never resolves to some other
    /// menu's entry.
    static NEXT_MENU_CLOSE_ID: Cell<u64> = const { Cell::new(1) };
}

/// The attribute a menu's content root carries for its whole lifetime, naming
/// its entry in [`MENU_CLOSE_REGISTRY`]. See the registry's doc comment for
/// why this replaced a thread-local set only around the container's own
/// render.
pub(crate) const MENU_CLOSE_ID_ATTR: &str = "data-rinch-menu-close-id";

/// Register `signal` as a menu's close signal and return the id to stamp on
/// its content root via [`MENU_CLOSE_ID_ATTR`]. Pair with
/// [`unregister_menu_close_signal`] on the menu's own cleanup, or the registry
/// accumulates one dead entry per menu built over the session.
pub(crate) fn register_menu_close_signal(signal: Signal<bool>) -> u64 {
    let id = NEXT_MENU_CLOSE_ID.with(|c| {
        let id = c.get();
        c.set(id + 1);
        id
    });
    MENU_CLOSE_REGISTRY.with(|r| r.borrow_mut().insert(id, signal));
    id
}

/// Drop `id`'s registry entry. The `Signal` itself is freed by whatever scope
/// owns it regardless of this call; this only stops the registry holding a
/// copy of it once the menu that named it is gone.
pub(crate) fn unregister_menu_close_signal(id: u64) {
    MENU_CLOSE_REGISTRY.with(|r| {
        r.borrow_mut().remove(&id);
    });
}

/// The close signal of the menu whose content root is `node` or its nearest
/// ancestor carrying [`MENU_CLOSE_ID_ATTR`], if that menu is still registered.
///
/// An item resolves this **before** running its own callback: the callback may
/// queue a write that removes the clicked button itself (a Paste item inside an
/// `if` its own action flips), and the walk's first `NodeHandle` access flushes
/// that write — leaving a detached button with no menu above it.
pub(crate) fn find_menu_close_signal(node: &NodeHandle) -> Option<Signal<bool>> {
    let mut current = Some(node.clone());
    while let Some(here) = current {
        if let Some(raw) = here.get_attribute(MENU_CLOSE_ID_ATTR) {
            let id = raw.parse::<u64>().ok()?;
            return MENU_CLOSE_REGISTRY.with(|r| r.borrow().get(&id).copied());
        }
        current = here.parent_node();
    }
    None
}

/// Close the menu `signal` belongs to. A freed signal — the item's callback
/// disposed the scope that owns it — is a no-op: there is nothing left to close.
pub(crate) fn close_menu_signal(signal: Option<Signal<bool>>) {
    if let Some(signal) = signal
        && signal.is_alive()
    {
        signal.set(false);
    }
}

/// How many menus are registered on this thread (tests: a leak shows as growth).
#[cfg(test)]
pub(crate) fn registered_menu_count() -> usize {
    MENU_CLOSE_REGISTRY.with(|r| r.borrow().len())
}

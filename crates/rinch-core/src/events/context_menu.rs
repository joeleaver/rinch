//! What a `contextmenu` handler can learn about, and ask of, the event that
//! reached it (issue #2170).
//!
//! - [`context_menu_from_keyboard`]: the event came from the menu key or
//!   Shift+F10 (#3342) rather than a right press. A menu opened from the
//!   keyboard selects its first item, as Chrome's does; one opened with the
//!   pointer selects nothing.
//! - [`repeat_press`]: a handler that took an overlay down (a context menu
//!   closing on a right press outside it) asks for the press to be delivered
//!   again once the document is laid out without it, so it reaches what was
//!   under the overlay: Chrome re-opens a context menu at the new point, on
//!   the new target, when one is right-clicked elsewhere.
//! - [`ContextMenuOpenCallback`]: a context menu's `on_open` hook, which can
//!   cancel the open.

use std::cell::Cell;
use std::rc::Rc;

/// A context menu's `on_open` hook (issue #2170): called with the point an
/// open was asked for, before the menu opens. `false` cancels the open, as
/// `preventDefault()` cancels a browser's `contextmenu`.
///
/// `rsx!` converts a closure `move |x: f32, y: f32| -> bool` to it.
#[derive(Clone)]
pub struct ContextMenuOpenCallback(pub Rc<dyn Fn(f32, f32) -> bool>);

impl ContextMenuOpenCallback {
    /// Create one from a function.
    pub fn new<F: Fn(f32, f32) -> bool + 'static>(f: F) -> Self {
        Self(Rc::new(f))
    }

    /// Ask the hook about an open at `(x, y)`; `true` lets it open.
    ///
    /// Runs untracked (issue #285), like every other app callback.
    pub fn invoke(&self, x: f32, y: f32) -> bool {
        crate::reactive::untracked_handler(|| (self.0)(x, y))
    }
}

impl std::fmt::Debug for ContextMenuOpenCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ContextMenuOpenCallback(...)")
    }
}

impl crate::element::IntoEventHandler<ContextMenuOpenCallback> for ContextMenuOpenCallback {
    fn into_event_handler(self) -> ContextMenuOpenCallback {
        self
    }
}

impl<F: Fn(f32, f32) -> bool + 'static> crate::element::IntoEventHandler<ContextMenuOpenCallback>
    for F
{
    fn into_event_handler(self) -> ContextMenuOpenCallback {
        ContextMenuOpenCallback::new(self)
    }
}

thread_local! {
    static FROM_KEYBOARD: Cell<bool> = const { Cell::new(false) };
    static REPEAT_PRESS: Cell<bool> = const { Cell::new(false) };
}

/// After a cut on the web ([`crate::leftovers`]): no `contextmenu` or press is
/// being dispatched.
pub(super) fn reset_leftovers() {
    FROM_KEYBOARD.with(|c| c.set(false));
    REPEAT_PRESS.with(|c| c.set(false));
}

/// Whether the `contextmenu` event being dispatched came from the keyboard
/// (the menu key or Shift+F10) rather than a pointer press. `false` outside
/// a `contextmenu` dispatch.
///
/// The desktop knows, since it sends the event itself. The web reads it from
/// the event where the event says (a mouse button held is a pointer's;
/// Chrome's key sends `button` -1), and otherwise from the menu key's press
/// just before the event with no pointer press or other key in between
/// (issues #3386, #3491; `rinch-web`'s `event_delegation/context_menu.rs`).
pub fn context_menu_from_keyboard() -> bool {
    FROM_KEYBOARD.with(Cell::get)
}

/// Set by the runtime around a keyboard-sourced `contextmenu` dispatch, and
/// cleared after it.
#[doc(hidden)]
pub fn set_context_menu_from_keyboard(on: bool) {
    FROM_KEYBOARD.with(|c| c.set(on));
}

/// Ask for the pointer press being handled to be delivered again once its
/// handlers have run and the document has been laid out again.
///
/// For a handler on an overlay that the press itself took away (a
/// `ContextMenu`'s, on a right press outside it). The runtime repeats a press
/// once at most, and only a **secondary** (right or middle) press: a primary
/// press delivered twice would count as a double click. A key, a move, a
/// release or a primary press asks nothing.
///
/// - **Desktop:** the whole press is delivered again after a layout, with
///   everything a press does where it lands (focus, `onmousedown`,
///   `contextmenu`, the built-in text menu).
/// - **Web** (#3488): the overlay's handler runs on the press's `pointerdown`,
///   so the overlay is gone before the browser hit-tests the point again for
///   its `contextmenu`, which then reaches what was under it as a real event
///   (its handler, or the browser's own menu there). The `pointerdown` and
///   `mousedown` are delivered again to that element as copies, and the focus
///   and caret move as the browser's own `mousedown` would move them. A
///   script cannot send a trusted press, so a page listener sees untrusted
///   copies of those two.
///
/// A `contextmenu` from the keyboard is never repeated
/// ([`context_menu_from_keyboard`]).
pub fn repeat_press() {
    REPEAT_PRESS.with(|c| c.set(true));
}

/// Whether a handler asked for the press to be repeated, clearing the
/// request. The runtime's side of [`repeat_press`].
#[doc(hidden)]
pub fn take_repeat_press() -> bool {
    REPEAT_PRESS.with(|c| c.replace(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeat_request_is_taken_once() {
        assert!(!take_repeat_press());
        repeat_press();
        assert!(take_repeat_press());
        assert!(!take_repeat_press());
    }

    #[test]
    fn the_keyboard_flag_reads_what_was_set() {
        assert!(!context_menu_from_keyboard());
        set_context_menu_from_keyboard(true);
        assert!(context_menu_from_keyboard());
        set_context_menu_from_keyboard(false);
        assert!(!context_menu_from_keyboard());
    }
}

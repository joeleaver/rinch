//! Which pointer a [`Drag`](super::Drag) belongs to, on a backend that tells
//! fingers, a pen and the mouse apart (desktop).

use std::cell::Cell;

use super::ACTIVE_DRAG;

thread_local! {
    /// The pointer of the last press reported through [`note_press_pointer`],
    /// while it is down.
    static LAST_PRESS_POINTER: Cell<Option<u64>> = const { Cell::new(None) };
}

/// The pointer a drag started now belongs to.
pub(super) fn last_press_pointer() -> Option<u64> {
    LAST_PRESS_POINTER.with(Cell::get)
}

/// Record which pointer (a finger, the mouse) the press being reported to
/// [`note_pointer_press`](super::note_pointer_press) came from. A drag started
/// from now on belongs to it. `None`: the backend does not tell pointers apart.
#[doc(hidden)]
pub fn note_press_pointer(pointer: Option<u64>) {
    LAST_PRESS_POINTER.with(|p| p.set(pointer));
}

/// `pointer` is up again (`None`: whichever was down). A drag started with
/// nothing held (a timer, a shortcut) then belongs to no pointer rather than
/// to a finger that is gone, and any may drive it.
#[doc(hidden)]
pub fn forget_press_pointer(pointer: Option<u64>) {
    LAST_PRESS_POINTER.with(|p| {
        if pointer.is_none() || p.get() == pointer {
            p.set(None);
        }
    });
}

/// Whether the live drag may be driven and ended by `pointer`: it armed the
/// drag, or one of the two is unnamed. `true` with no drag live. A backend
/// that names pointers asks before [`update_drag`](super::update_drag) and
/// [`finish_drag`](super::finish_drag), so a second finger neither moves nor
/// commits the first one's drag.
#[doc(hidden)]
pub fn drag_follows_pointer(pointer: Option<u64>) -> bool {
    ACTIVE_DRAG.with(|drag| {
        let armed = drag.borrow().as_ref().and_then(|state| state.pointer);
        armed.is_none() || pointer.is_none() || armed == pointer
    })
}

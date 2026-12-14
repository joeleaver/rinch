//! `ContextMenuHandle`: opening a `ContextMenu` from code (#2170).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The `on_open` hook: called with the point an open was asked for, before
/// the menu opens; `false` cancels it, as `preventDefault()` cancels a
/// browser's `contextmenu`. `rsx!` converts a `move |x, y| -> bool` closure.
pub type ContextMenuOpenHook = rinch_core::events::ContextMenuOpenCallback;

/// What a rendered menu lends its handle.
pub(crate) struct Bound {
    /// The menu's render that lent it, so a newer render's binding is not
    /// taken away by an older one's cleanup.
    pub id: u64,
    /// An open request at `(x, y)` in a `vw` by `vh` viewport; `true` when
    /// it opened.
    pub open: Rc<dyn Fn(f32, f32, f32, f32) -> bool>,
    pub close: Rc<dyn Fn()>,
    pub is_open: Rc<dyn Fn() -> bool>,
}

thread_local! {
    static NEXT_BINDING: Cell<u64> = const { Cell::new(1) };
}

pub(crate) fn next_binding_id() -> u64 {
    NEXT_BINDING.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    })
}

/// Opens and closes a `ContextMenu` from code: from a row's own
/// `oncontextmenu`, a toolbar's "⋯" button, a long press.
///
/// Make one, pass it as the menu's `handle` prop, and keep a clone:
///
/// ```ignore
/// let menu = ContextMenuHandle::new();
/// rsx! {
///     ContextMenu { handle: menu.clone(),
///         ContextMenuDropdown { DropdownMenuItem { "Rename" } }
///     }
///     for row in rows() {
///         div { key: row.id, oncontextmenu: {
///             let menu = menu.clone();
///             move || {
///                 let ctx = get_click_context();
///                 menu.open_at(ctx.mouse_x, ctx.mouse_y);
///             }
///         } }
///     }
/// }
/// ```
///
/// One menu then serves every row: it needs no `ContextMenuTarget`. An open
/// through the handle is an open request like a right press on the target:
/// `disabled` refuses it, `on_open` may cancel it, and a controlled menu
/// (`opened_fn`) opens only when the app's state says so.
#[derive(Clone, Default)]
pub struct ContextMenuHandle {
    pub(crate) bound: Rc<RefCell<Option<Bound>>>,
}

impl std::fmt::Debug for ContextMenuHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextMenuHandle")
            .field("bound", &self.bound.borrow().is_some())
            .finish()
    }
}

impl ContextMenuHandle {
    /// A handle bound to no menu yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the menu to open with its top-left corner at `(x, y)` (logical
    /// viewport px, a click context's `mouse_x`/`mouse_y`), flipped and
    /// shifted to stay inside the viewport. Called from a keyboard-sent
    /// `contextmenu` (the menu key, Shift+F10), the menu selects its first
    /// item. Re-asked while open, it moves there.
    ///
    /// `true` when the request was granted: `false` before the menu is
    /// rendered, after it is gone, when it is `disabled`, or when `on_open`
    /// cancelled it.
    pub fn open_at(&self, x: f32, y: f32) -> bool {
        let open = self.bound.borrow().as_ref().map(|b| b.open.clone());
        let Some(open) = open else {
            return false;
        };
        let ctx = rinch_core::events::get_click_context();
        open(x, y, ctx.viewport_width, ctx.viewport_height)
    }

    /// Ask the menu to close (through `on_close`, as any close is). Nothing
    /// when it is not open.
    pub fn close(&self) {
        let close = self.bound.borrow().as_ref().map(|b| b.close.clone());
        if let Some(close) = close {
            close();
        }
    }

    /// Whether the menu is open. Read in an effect, it subscribes to the
    /// menu's open state.
    pub fn is_open(&self) -> bool {
        let is_open = self.bound.borrow().as_ref().map(|b| b.is_open.clone());
        is_open.is_some_and(|f| f())
    }

    /// Lend the handle to the render `id`.
    pub(crate) fn bind(&self, bound: Bound) {
        *self.bound.borrow_mut() = Some(bound);
    }

    /// Take the binding back, when it is still `id`'s.
    pub(crate) fn unbind(&self, id: u64) {
        let mut b = self.bound.borrow_mut();
        if b.as_ref().is_some_and(|b| b.id == id) {
            *b = None;
        }
    }
}

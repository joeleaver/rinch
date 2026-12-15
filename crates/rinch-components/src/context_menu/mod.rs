//! ContextMenu component.
//!
//! A right-click context menu that opens at the pointer, as Chrome's native
//! one does (#2170): Escape closes it, the arrows, Home/End and first letters
//! move among its items (`menu_nav`, shared with `DropdownMenu`), the menu key
//! and Shift+F10 open it from the keyboard with its first item selected, and a
//! right press elsewhere while it is open re-opens it there. Uses
//! `DropdownMenuItem` for menu items.
//!
//! # Example
//!
//! ```ignore
//! ContextMenu {
//!     ContextMenuTarget {
//!         div { "Right-click me" }
//!     }
//!     ContextMenuDropdown {
//!         DropdownMenuItem { onclick: || println!("Edit"), "Edit" }
//!         DropdownMenuDivider {}
//!         DropdownMenuItem { onclick: || println!("Delete"), "Delete" }
//!     }
//! }
//! ```

mod handle;
mod placement;
mod render;
#[cfg(test)]
mod tests;

use rinch_core::Signal;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{Callback, Component};

pub use handle::{ContextMenuHandle, ContextMenuOpenHook};
pub use placement::DEFAULT_COLLISION_PADDING;

use crate::dropdown_menu::ReactiveBool;

/// A context menu component that shows on right-click.
///
/// Children should be a `ContextMenuTarget` followed by a `ContextMenuDropdown`.
/// The target gets an `oncontextmenu` handler wired up automatically, and the
/// dropdown opens at the click's point. With a [`ContextMenuHandle`] the
/// target is optional: the menu opens wherever `open_at` asks.
pub struct ContextMenu {
    /// Internal opened state — set automatically, not a user prop.
    #[doc(hidden)]
    pub opened: Signal<bool>,
    /// Controlled mode: the menu is open while this answers `true`. An open
    /// request (a right press on the target, the menu key, `open_at`) then
    /// opens nothing itself: it records its point and calls `on_open`, where
    /// the app sets the state this reads; every close calls `on_close`.
    pub opened_fn: Option<ReactiveBool>,
    /// Called with the point before the menu opens; `false` cancels the open,
    /// as `preventDefault()` cancels a browser's `contextmenu`.
    pub on_open: Option<ContextMenuOpenHook>,
    /// Called on every close: Escape, a press outside, an item, a re-open
    /// elsewhere, `ContextMenuHandle::close`.
    pub on_close: Option<Callback>,
    /// The menu does not open: the target takes no `contextmenu`, so a right
    /// press on it goes on to whatever else would answer it (an outer menu,
    /// a text field's built-in menu), and `open_at` is refused.
    pub disabled: bool,
    /// Opens the menu from code (`open_at`, `close`, `is_open`).
    pub handle: Option<ContextMenuHandle>,
    /// The menu key and Shift+F10 open the menu, with its first item
    /// selected, when the target or something in it holds the focus (Chrome:
    /// they fire `contextmenu` on the focused element). `false` still takes
    /// the key's `contextmenu` (the target keeps its handler for the right
    /// press), so it opens nothing: no outer menu, no text field's menu.
    pub open_on_menu_key: bool,
    /// A right press elsewhere while the menu is open closes it and goes on
    /// to what is under the point, which opens a menu there — this one, at
    /// the new point, when it lands on the target again (Chrome on Windows
    /// and Linux). Off, that press only closes the menu. A press of another
    /// button outside closes it and goes no further either way.
    pub reopen_on_context_click: bool,
    /// The menu's stacking level, published as
    /// `--rinch-context-menu-z-index` (default 400 in the stylesheet: above
    /// `Modal`, `Drawer` and `Notification`, as a native menu is above the
    /// page).
    pub z_index: Option<i32>,
    /// The space kept between the menu and the viewport's edges, in px
    /// (default [`DEFAULT_COLLISION_PADDING`]); published as
    /// `--rinch-context-menu-collision-padding`.
    pub collision_padding: Option<f32>,
    /// The menu's minimum width in px (default 180 in the stylesheet);
    /// published as `--rinch-context-menu-min-width`.
    pub min_width: Option<f32>,
    /// Escape closes the menu and returns the focus to the element that held
    /// it when the menu opened (#2170). An open `DropdownMenuSub` takes
    /// Escape first and closes only itself.
    pub close_on_escape: bool,
    /// ArrowUp/ArrowDown/Home/End and type-ahead move the focus among the
    /// items while the menu is open (#2170); with the focus outside the menu,
    /// ArrowDown picks the first item and ArrowUp the last.
    pub keyboard_nav: bool,
    /// The arrows wrap at the ends (Chrome: `arrow_key_selection_wraps`).
    pub loop_focus: bool,
    /// A letter or digit moves to the next item whose label starts with it;
    /// a single match is activated (Chrome's `SelectByChar`).
    pub typeahead: bool,
    /// Escape hatch: offered each key press the open menu would answer,
    /// before it; `true` consumes the key. Escape included: with
    /// `close_on_escape`, the menu closes only when the hook declines it
    /// (#3442). See [`MenuKeyHook`](crate::MenuKeyHook) for the keys it is
    /// not offered.
    pub on_key: Option<crate::menu_nav::MenuKeyHook>,
}

impl std::fmt::Debug for ContextMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextMenu")
            .field("opened_fn", &self.opened_fn.as_ref().map(|_| "<reactive>"))
            .field("disabled", &self.disabled)
            .field("open_on_menu_key", &self.open_on_menu_key)
            .field("reopen_on_context_click", &self.reopen_on_context_click)
            .field("z_index", &self.z_index)
            .field("collision_padding", &self.collision_padding)
            .field("min_width", &self.min_width)
            .finish_non_exhaustive()
    }
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self {
            opened: Signal::new(false),
            opened_fn: None,
            on_open: None,
            on_close: None,
            disabled: false,
            handle: None,
            open_on_menu_key: true,
            reopen_on_context_click: true,
            z_index: None,
            collision_padding: None,
            min_width: None,
            close_on_escape: true,
            keyboard_nav: true,
            loop_focus: true,
            typeahead: true,
            on_key: None,
        }
    }
}

impl Component for ContextMenu {
    fn render(&self, scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        self.render_menu(scope, children)
    }
}

/// Wrapper for the right-clickable target element.
#[derive(Debug, Default)]
pub struct ContextMenuTarget;

impl Component for ContextMenuTarget {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let target = rinch_macros::rsx! { div { class: "rinch-context-menu__target" } };

        for child in children {
            target.append_child(child);
        }

        target
    }
}

/// Container for the context menu items.
///
/// Children are typically `DropdownMenuItem`, `DropdownMenuDivider`, etc.
#[derive(Debug, Default)]
pub struct ContextMenuDropdown;

impl Component for ContextMenuDropdown {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let dropdown = rinch_macros::rsx! { div { class: "rinch-context-menu__dropdown-inner" } };

        for child in children {
            dropdown.append_child(child);
        }

        dropdown
    }
}

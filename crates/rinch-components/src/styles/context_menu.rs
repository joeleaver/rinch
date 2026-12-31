//! CSS styles for the ContextMenu component.

pub fn styles() -> String {
    r#"
.rinch-context-menu {
    display: contents;
}

.rinch-context-menu__target {
    display: contents;
}

/* #2170: the portal's stacking level is a custom property, published by
   `ContextMenu { z_index }`. 400 is above Modal (200), Drawer (200) and
   Notification (300): a native context menu is above every page overlay.
   A closed portal is hidden inline (`display: none`), so an app without this
   sheet gets no overlay over its page. */
.rinch-context-menu__portal {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: var(--rinch-context-menu-z-index, 400);
}

.rinch-context-menu__overlay {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
}

/* #1761: the frame the dropdown is shifted inside of, the viewport less the
   collision padding (`ContextMenu { collision_padding }`; the spacers' sizes,
   written inline per open, subtract the same number). It takes no pointer
   events, so a press beside the menu reaches the overlay under it; the
   dropdown takes them back. */
.rinch-context-menu__frame {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    padding: var(--rinch-context-menu-collision-padding, 4px);
    display: flex;
    flex-direction: column;
    overflow-x: hidden;
    overflow-y: auto;
    pointer-events: none;
}

.rinch-context-menu__line {
    display: flex;
    flex-direction: row;
    flex: none;
}

/* #1761: the spacers placing the dropdown are physical, so a right-to-left
   page must not mirror the row holding them; the dropdown's own content keeps
   the page's direction. */
.rinch-context-menu__line:dir(rtl) {
    direction: ltr;
}

.rinch-context-menu__dropdown:dir(rtl) {
    direction: rtl;
}

.rinch-context-menu__dropdown {
    flex: none;
    pointer-events: auto;
    min-width: var(--rinch-context-menu-min-width, 180px);
    padding: var(--rinch-spacing-xs, 4px) 0;
    background-color: var(--rinch-color-body, #ffffff);
    border: 1px solid var(--rinch-color-default-border, #dee2e6);
    border-radius: var(--rinch-radius-default, 4px);
    box-shadow: var(--rinch-shadow-md, 0 1px 3px rgba(0,0,0,.1), 0 4px 6px rgba(0,0,0,.08));
}

/* Focused by a press on its plain parts (`menu_nav::hold_press_focus`). */
.rinch-context-menu__dropdown:focus {
    outline: none;
}

/* A submenu's flyout in a context menu looks like the context menu (#2214). */
.rinch-context-menu__dropdown .rinch-dropdown-menu__sub-dropdown {
    min-width: var(--rinch-context-menu-min-width, 180px);
    padding: var(--rinch-spacing-xs, 4px) 0;
    border: 1px solid var(--rinch-color-default-border, #dee2e6);
    border-radius: var(--rinch-radius-default, 4px);
    box-shadow: var(--rinch-shadow-md, 0 1px 3px rgba(0,0,0,.1), 0 4px 6px rgba(0,0,0,.08));
}
"#
    .into()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-context-menu"];

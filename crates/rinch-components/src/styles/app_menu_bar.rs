pub fn styles() -> String {
    r#"
/* App menu bar wrapper - relative container for absolute bar */
.rinch-app-menu-bar-wrapper {
    position: relative;
    width: 100%;
    height: 100vh;
}

/* Menu bar row - positioned via inline style (top offset varies by window type) */
.rinch-app-menu-bar {
    display: flex;
    flex-direction: row;
    align-items: center;
    background: var(--rinch-color-body);
    border-bottom: 1px solid var(--rinch-color-border, var(--rinch-color-gray-3));
    padding: 0 var(--rinch-spacing-xs);
}

/* Top-level menu item container */
.rinch-app-menu-item {
    position: relative;
}

/* Label button.
   line-height is pinned rather than inherited so the bar's rendered height is
   exactly MENU_BAR_HEIGHT (4 + 19 + 4 padding/line + 1px bar border = 28px).
   Inheriting it from `body` (--rinch-line-height-md, 1.55) made the bar render
   ~31px against 28px of reserved space, so content sat under the bar — and it
   would silently desync again whenever the theme's line-height changed. */
.rinch-app-menu-item__label {
    padding: 4px 8px;
    font-size: var(--rinch-font-size-sm);
    line-height: 19px;
    cursor: pointer;
    border-radius: var(--rinch-radius-sm);
    color: var(--rinch-color-text);
    user-select: none;
}

.rinch-app-menu-item__label:hover {
    background: var(--rinch-color-default);
}

/* Dropdown panel (hidden by default). Submenus are rendered as sibling flyouts
   so overflow-y here does NOT clip them. */
.rinch-app-menu-item__dropdown {
    position: absolute;
    top: 100%;
    left: 0;
    min-width: 220px;
    max-height: 95vh;
    overflow-y: auto;
    background: var(--rinch-color-body);
    border: 1px solid var(--rinch-color-border, var(--rinch-color-gray-3));
    border-radius: var(--rinch-radius-md);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.15);
    padding: 4px;
    z-index: 200;
    display: none;
}

/* Show dropdown for the opened menu (toggled by active_menu signal) */
.rinch-app-menu-item__dropdown--visible {
    display: block;
}

/* Highlight the label of the currently opened menu item */
.rinch-app-menu-item--opened > .rinch-app-menu-item__label {
    background: var(--rinch-color-default);
}

/* Menu entries */
.rinch-app-menu-entry {
    display: flex;
    align-items: center;
    gap: var(--rinch-spacing-sm);
    width: 100%;
    padding: 4px 10px;
    font-size: var(--rinch-font-size-sm);
    color: var(--rinch-color-text);
    cursor: pointer;
    border-radius: var(--rinch-radius-sm);
}

.rinch-app-menu-entry:hover {
    background: var(--rinch-color-default);
}

.rinch-app-menu-entry--disabled {
    opacity: 0.5;
    cursor: not-allowed;
}

.rinch-app-menu-entry__label {
    flex: 1;
}

/* Check mark of a checkbox or radio item (#1520): always takes its room, so
   checked and unchecked rows line up; shown only while the item is on. */
.rinch-app-menu-entry__check {
    width: 1em;
    text-align: center;
    visibility: hidden;
}

.rinch-app-menu-entry__check--on {
    visibility: visible;
}

.rinch-app-menu-entry__shortcut {
    margin-left: auto;
    color: var(--rinch-color-dimmed);
    font-size: var(--rinch-font-size-xs);
}

/* Separator */
.rinch-app-menu-separator {
    height: 1px;
    background: var(--rinch-color-border, var(--rinch-color-gray-3));
    margin: 4px 0;
}

/* Click-outside overlay.

   `fixed`, so it covers the window whatever its containing block happens to be
   — and there are three of them, one per menu-bar layout. That is the whole
   reason this is not `absolute`: an absolutely positioned overlay is measured
   from a box that starts wherever its layout put it, so the below-titlebar one
   had to be handed a `top: -TITLEBAR_HEIGHT` to climb back to the window's top
   edge. `build_overlay` in `rinch/src/menu/app_menu_bar/mod.rs` takes no such
   offset now, and must not grow one back: a viewport-anchored box that is also
   offset lands off the top of the window.

   It sits *below* the menu row (199 against its 201), which works because
   `z-index` orders boxes within one stacking context and both are now in one.
   Between PR #534 and #324's stage C it was `absolute` for exactly that
   reason: rinch used to make a stacking context of every clipping box, so
   `BorderlessWindow`'s `overflow: hidden` container trapped the menus at its
   own `z == 0` while a fixed overlay escaped to the viewport at 199 and covered
   them — every entry click and every hover merely dismissed the menu (#527).

   Two fixes were needed to undo that, not one. #324 stage B took `overflow` out
   of `Node::creates_stacking_context`; #545 then stopped a fixed box being
   hoisted past its nearest ancestor stacking context out to the body, which is
   what the inline layout needs — its `.rinch-app-menu-bar__inline-layer` parent
   is `position: absolute; z-index: 200`, a stacking context of its own, so a
   body-hoisted overlay's 199 would never have met the row's 201. It is not
   arithmetic that changed: 199 against the layer's own 200 orders the same way,
   which is why the tests were green throughout.

   `menu::app_menu_bar`'s tests cover all three layouts against this
   stylesheet. */
.rinch-app-menu-bar__overlay {
    position: fixed;
    top: 0;
    left: 0;
    width: 100vw;
    height: 100vh;
    z-index: 199;
    pointer-events: auto;
}

/* Submenu (nested) */
.rinch-app-menu-submenu {
    position: relative;
    cursor: pointer;
}

.rinch-app-menu-submenu__trigger {
    display: flex;
    align-items: center;
    width: 100%;
    padding: 4px 10px;
    font-size: var(--rinch-font-size-sm);
    color: var(--rinch-color-text);
    border-radius: var(--rinch-radius-sm);
}

.rinch-app-menu-submenu__trigger:hover {
    background: var(--rinch-color-default);
}

.rinch-app-menu-submenu__label {
    flex: 1;
}

.rinch-app-menu-submenu__arrow {
    margin-left: auto;
    color: var(--rinch-color-dimmed);
    font-size: var(--rinch-font-size-xs);
}

/* Legacy nested submenu dropdown (kept for backwards compatibility) */
.rinch-app-menu-submenu__dropdown {
    position: absolute;
    left: 100%;
    top: 0;
    min-width: 200px;
    background: var(--rinch-color-body);
    border: 1px solid var(--rinch-color-border, var(--rinch-color-gray-3));
    border-radius: var(--rinch-radius-md);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.15);
    padding: 4px;
    z-index: 200;
    display: none;
}

.rinch-app-menu-submenu:hover > .rinch-app-menu-submenu__dropdown {
    display: block;
}

/* Flyout panel — rendered as sibling of dropdown to escape overflow clip.
   Visibility and position controlled via inline style + signals. */
.rinch-app-menu-submenu__flyout {
    position: absolute;
    min-width: 200px;
    max-height: 95vh;
    overflow-y: auto;
    background: var(--rinch-color-body);
    border: 1px solid var(--rinch-color-border, var(--rinch-color-gray-3));
    border-radius: var(--rinch-radius-md);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.15);
    padding: 4px;
    z-index: 200;
    display: none;
}

/* Content padding-top is set via inline style (varies by window type) */

/* ── Inline titlebar layout (VS Code style) ───────────────────────────── */

/* Floating layer overlapping the titlebar — LAST child for hit testing */
.rinch-app-menu-bar__inline-layer {
    position: absolute;
    top: 0;
    left: 0;
    width: 100%;
    height: 0;
    overflow: visible;
    pointer-events: none;
    z-index: 200;
}

/* Row of menu items inside the titlebar */
.rinch-app-menu-bar__inline-row {
    position: absolute;
    top: 0;
    left: 0;
    height: var(--rinch-titlebar-height, 36px);
    display: flex;
    align-items: center;
    padding: 0 var(--rinch-spacing-xs);
    gap: 2px;
    pointer-events: auto;
    z-index: 201;
}

/* ActionIcons in the inline row use titlebar colors */
.rinch-app-menu-bar__inline-row {
    --rinch-action-icon-color: var(--rinch-titlebar-icon);
    color: var(--rinch-titlebar-icon);
}

.rinch-app-menu-bar__inline-row .rinch-action-icon--subtle:hover,
.rinch-app-menu-bar__inline-row .rinch-action-icon--transparent:hover {
    background-color: var(--rinch-titlebar-hover);
}

/* Menu items container within the inline row */
.rinch-app-menu-bar__inline-items {
    display: flex;
    align-items: center;
    padding: 0;
}

/* Titlebar-themed colors for inline menu labels */
.rinch-app-menu-bar__inline-row .rinch-app-menu-item__label {
    color: var(--rinch-titlebar-text);
}

.rinch-app-menu-bar__inline-row .rinch-app-menu-item__label:hover,
.rinch-app-menu-bar__inline-row .rinch-app-menu-item--opened > .rinch-app-menu-item__label {
    background: var(--rinch-titlebar-hover);
}
"#
    .to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &[
    "rinch-app-menu-bar",
    "rinch-app-menu-bar-wrapper",
    "rinch-app-menu-entry",
    "rinch-app-menu-item",
    "rinch-app-menu-separator",
    "rinch-app-menu-submenu",
];

//! Tree component styles.

pub fn styles() -> String {
    r#"
/* Tree container */
.rinch-tree {
    --tree-level-offset: var(--rinch-spacing-md);
    /* Where a guide sits in its level: the middle of the chevron above it.
       A stylesheet that resizes the chevron moves this with it. */
    --tree-guide-offset: 0.625rem;
    list-style: none;
    margin: 0;
    padding: 0;
    font-size: var(--rinch-font-size-sm);
}

/* Tree node */
.rinch-tree__node {
    list-style: none;
    margin: 0;
    padding: 0;
}

/* Node content wrapper */
.rinch-tree__node-content {
    display: flex;
    align-items: center;
    padding: var(--rinch-spacing-xs) var(--rinch-spacing-sm);
    padding-left: 0;
    cursor: pointer;
    border-radius: var(--rinch-radius-sm);
    user-select: none;
}

/* Row states paint the theme's scheme-aware option tokens, as Select does:
   palette shades (gray-1, primary-1) are the light scheme's and showed
   near-white rows in the dark scheme (#2871). */
.rinch-tree__node-content:hover {
    background-color: var(--rinch-color-option-hover);
}

.rinch-tree__node-content--selected {
    background-color: var(--rinch-color-option-selected);
    color: var(--rinch-primary-color);
}

.rinch-tree__node-content--selected:hover {
    background-color: var(--rinch-color-option-selected-hover);
}

.rinch-tree__node-content--disabled {
    opacity: 0.5;
    cursor: not-allowed;
    pointer-events: none;
}

/* Chevron icon */
.rinch-tree__chevron {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 1.25rem;
    height: 1.25rem;
    margin-right: var(--rinch-spacing-xs);
    color: var(--rinch-color-dimmed);
    transition: transform 200ms ease;
    flex-shrink: 0;
}

.rinch-tree__chevron svg {
    width: 1rem;
    height: 1rem;
}

.rinch-tree__chevron--expanded {
    transform: rotate(90deg);
}

/* Spacer for leaf nodes (alignment) */
.rinch-tree__spacer {
    width: 1.25rem;
    height: 1.25rem;
    margin-right: var(--rinch-spacing-xs);
    flex-shrink: 0;
}

/* Node icon */
.rinch-tree__icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 1.25rem;
    height: 1.25rem;
    margin-right: var(--rinch-spacing-xs);
    color: var(--rinch-color-dimmed);
    flex-shrink: 0;
}

.rinch-tree__icon svg {
    width: 1rem;
    height: 1rem;
}

/* Node label */
.rinch-tree__label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

/* Subtree container */
.rinch-tree__subtree {
    list-style: none;
    margin: 0;
    padding: 0;
}

/* Focus styles */
.rinch-tree__node-content:focus-visible {
    outline: var(--rinch-focus-ring-width, 2px) solid var(--rinch-primary-color);
    outline-offset: 2px;
}

/* Selected node icon color */
.rinch-tree__node-content--selected .rinch-tree__icon {
    color: var(--rinch-primary-color);
}

/* Drag and drop: the row under the pointer draws where the drop lands, a
   line before or after it at the indent of --tree-drop-level, or an outline
   for "inside". Only a draggable tree's rows are positioned: a row's own
   absolutely positioned content (a badge, an action) keeps resolving against
   whatever it did in a tree that does not drag. */
.rinch-tree--draggable .rinch-tree__node-content {
    position: relative;
}
/* The dragged row's contents fade, not the row: a drop line drawn on the
   row itself (its own edge, when it is dragged out of its group) stays
   bright. */
.rinch-tree__node-content--dragging > * {
    opacity: 0.4;
}
.rinch-tree__node-content--drop-before::after,
.rinch-tree__node-content--drop-after::after {
    content: "";
    position: absolute;
    left: calc(var(--tree-level-offset) * var(--tree-drop-level, 0));
    right: 0;
    pointer-events: none;
    z-index: 2;
}
.rinch-tree__node-content--drop-before::after,
.rinch-tree__node-content--drop-after::after {
    height: 2px;
    border-radius: 1px;
    background-color: var(--rinch-primary-color);
}
.rinch-tree__node-content--drop-before::after {
    top: -1px;
}
.rinch-tree__node-content--drop-after::after {
    bottom: -1px;
}
/* "Inside" outlines the row itself: a full-height positioned box over the
   row hid the row's contents when painted. */
.rinch-tree .rinch-tree__node-content.rinch-tree__node-content--drop-inside {
    outline: 2px solid var(--rinch-primary-color);
    outline-offset: -2px;
}
.rinch-tree__node-content--drop-refused::after {
    background-color: var(--rinch-color-red-6);
}
.rinch-tree .rinch-tree__node-content--drop-inside.rinch-tree__node-content--drop-refused {
    outline-color: var(--rinch-color-red-6);
}

/* Keyboard: the cursor row carries a ring while the tree has the keyboard,
   in place of the browser's own focus outline. The ring is an inset shadow,
   not an outline, so a row that is the cursor and the target of an "inside"
   drop shows both: the drop's outline above, and the ring. The focus outline
   is taken off every row but the "inside" drop target, whose outline is the
   drop indicator. */
.rinch-tree--keyboard .rinch-tree__node-content:focus-visible:not(.rinch-tree__node-content--drop-inside) {
    outline: none;
}
.rinch-tree--focused .rinch-tree__node-content--cursor {
    box-shadow: inset 0 0 0 1px var(--rinch-primary-color);
}

/* Indent guides: one line down each expanded row's children */
.rinch-tree__subtree-wrap {
    position: relative;
}
.rinch-tree__guide {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background-color: var(--rinch-color-border);
    pointer-events: none;
}

/* A windowed tree (`Tree::virtualize`) scrolls itself: its rows are boxes of
   one height, absolutely positioned in a box as tall as every row shown, and
   only those near the view are drawn. Each row's box is given its height and
   its place inline; its guides sit in it, one per ancestor. The tree is
   positioned so that it is the window's offset parent: the window's place is
   measured in the tree's padding box, where its scroll starts
   (`virtual_render.rs` `origin`). */
.rinch-tree--virtual {
    overflow-y: auto;
    position: relative;
}
.rinch-tree__window {
    list-style: none;
    position: relative;
    margin: 0;
    padding: 0;
}
.rinch-tree--virtual .rinch-tree__node {
    position: absolute;
    left: 0;
    right: 0;
}
.rinch-tree--virtual .rinch-tree__node-content {
    box-sizing: border-box;
    height: 100%;
}

/* Selected node chevron color */
.rinch-tree__node-content--selected .rinch-tree__chevron {
    color: var(--rinch-primary-color);
}
"#
    .to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-tree"];

//! Sortable list styles (#2091).
//!
//! Every value an app may want to change is a custom property read with a
//! fallback, never defined here, so it inherits: set it inline on a
//! `SortableList` (or any ancestor) — the one lever a sandboxed plugin guest,
//! which cannot add a stylesheet, has.

pub fn styles() -> String {
    r#"
/* A sortable list lays its items out along its axis. Override with class:
   or style: (a grid, a wrap) — the drag reads positions along the axis. */
.rinch-sortable {
    position: relative;
    display: flex;
    gap: var(--rinch-sortable-gap, var(--rinch-spacing-xs));
}
.rinch-sortable--vertical {
    flex-direction: column;
}
.rinch-sortable--horizontal {
    flex-direction: row;
}

/* Items are positioned: the caret and the reason are drawn against them. */
.rinch-sortable__item {
    position: relative;
}
.rinch-sortable__item--grab,
.rinch-sortable__handle {
    cursor: grab;
}
.rinch-sortable--disabled .rinch-sortable__item--grab,
.rinch-sortable--disabled .rinch-sortable__handle {
    cursor: default;
}
/* What a drag carries fades; a keyboard lift is ringed. */
.rinch-sortable__item--dragging {
    opacity: var(--rinch-sortable-dragging-opacity, 0.4);
}
/* SortSource::Hide and ::Collapse: the item is not drawn (a collapsed one's
   followers slide over its space). Not hit either, so a drag over its place
   finds what is drawn there. */
.rinch-sortable__item--drag-hidden,
.rinch-sortable__item--collapsed {
    visibility: hidden;
}
/* SortIndicator::Gap and SortSource::Collapse: items slide by a shift the
   component writes as --rinch-sortable-shift-x / -y. The transition is on
   only while a drag is (the list's --reflowing class), so the drop's
   re-render does not slide from a stale offset. 0ms turns it off. */
.rinch-sortable__item--shifted {
    transform: translate(
        var(--rinch-sortable-shift-x, 0px),
        var(--rinch-sortable-shift-y, 0px)
    );
}
.rinch-sortable--reflowing .rinch-sortable__item {
    transition: transform var(--rinch-sortable-reflow-duration, 150ms)
        var(--rinch-sortable-reflow-easing, ease);
}
/* SortableList::slot (with a gap): a box the size of what is carried, where
   the drop lands. Always the list's own pseudo-element, never an item's, so
   an item's overflow cannot clip it. Between items (and in the room a
   collapsed item left at the end of its own list) it is the list's absolute
   ::before over the box the component writes as --rinch-sortable-slot-x /
   -y / -width / -height, measured from the items as laid out (physical
   offsets of a measured box, so right to left and reversed rows are placed
   as laid out), and it moves nothing; at the end of a list it is the list's
   in-flow ::after, --rinch-sortable-slot-size along the axis, so the list
   grows to hold it. It shows only as the app styles it:
   --rinch-sortable-slot-background, -border, -radius. */
.rinch-sortable--slot::before {
    content: "";
    position: absolute;
    left: var(--rinch-sortable-slot-x, 0px);
    top: var(--rinch-sortable-slot-y, 0px);
    width: var(--rinch-sortable-slot-width, 0px);
    height: var(--rinch-sortable-slot-height, 0px);
}
.rinch-sortable--slot-into::after {
    content: "";
    flex: none;
    align-self: stretch;
    height: var(--rinch-sortable-slot-size, 0px);
}
.rinch-sortable--horizontal.rinch-sortable--slot-into::after {
    height: auto;
    width: var(--rinch-sortable-slot-size, 0px);
}
.rinch-sortable--slot::before,
.rinch-sortable--slot-into::after {
    box-sizing: border-box;
    pointer-events: none;
    background: var(--rinch-sortable-slot-background, transparent);
    border: var(--rinch-sortable-slot-border, none);
    border-radius: var(--rinch-sortable-slot-radius, 0px);
}

/* SortPreview::Clone and ::Custom: a `.rinch-sortable__ghost` wrapper on
   <body> holding `display: contents` stand-ins for the item's ancestors, so
   the preview's body inherits and matches selectors as the item does. The
   body is the one box. The component writes --rinch-sortable-ghost-x / -y
   (where the body goes), -width / -height (the item's layout size) and -fit
   (its ancestors' scale) on the wrapper; everything else here is a
   --rinch-sortable-ghost-* property, read where the body is: set it on the
   list, an ancestor of it, the item, or with a selector on the body. */
.rinch-sortable__ghost {
    display: contents;
}
.rinch-sortable__ghost .rinch-sortable__ghost-body {
    position: fixed;
    left: 0;
    top: 0;
    margin: 0;
    box-sizing: border-box;
    z-index: var(--rinch-sortable-ghost-z-index, 1000);
    pointer-events: none;
    opacity: var(--rinch-sortable-ghost-opacity, 0.75);
    transform: translate(
            var(--rinch-sortable-ghost-x, 0px),
            var(--rinch-sortable-ghost-y, 0px)
        )
        scale(var(--rinch-sortable-ghost-fit, 1))
        rotate(var(--rinch-sortable-ghost-tilt, 0deg))
        scale(var(--rinch-sortable-ghost-scale, 1));
    transition: transform var(--rinch-sortable-ghost-duration, 0ms)
        var(--rinch-sortable-ghost-easing, ease);
}
.rinch-sortable__ghost .rinch-sortable__ghost-body--clone {
    width: var(--rinch-sortable-ghost-width, auto);
    height: var(--rinch-sortable-ghost-height, auto);
    box-shadow: var(--rinch-sortable-ghost-shadow, none);
}
.rinch-sortable__item--lifted {
    outline: 2px solid var(--rinch-sortable-caret-color, var(--rinch-primary-color));
    outline-offset: 2px;
}

/* The caret: a line along the item's edge, inside its box. A line hanging
   into the gap would be clipped at a scrolling list's edge (before its first
   item) and would grow its scrollable overflow (after its last). */
.rinch-sortable__item--drop-before::after,
.rinch-sortable__item--drop-after::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    height: var(--rinch-sortable-caret-size, 2px);
    border-radius: 1px;
    background-color: var(--rinch-sortable-caret-color, var(--rinch-primary-color));
    pointer-events: none;
    z-index: 2;
}
.rinch-sortable__item--drop-before::after {
    top: 0;
}
.rinch-sortable__item--drop-after::after {
    bottom: 0;
}
.rinch-sortable__item--drop-horizontal::after {
    top: 0;
    bottom: 0;
    left: auto;
    right: auto;
    height: auto;
    width: var(--rinch-sortable-caret-size, 2px);
}
.rinch-sortable__item--drop-horizontal.rinch-sortable__item--drop-before::after {
    left: 0;
}
.rinch-sortable__item--drop-horizontal.rinch-sortable__item--drop-after::after {
    right: 0;
}
/* In a list that runs backward (right to left, `*-reverse`), before an item
   is its right or bottom edge. The horizontal rules come last and set every
   side. */
.rinch-sortable__item--drop-reversed.rinch-sortable__item--drop-before::after {
    top: auto;
    bottom: 0;
}
.rinch-sortable__item--drop-reversed.rinch-sortable__item--drop-after::after {
    top: 0;
    bottom: auto;
}
.rinch-sortable__item--drop-horizontal.rinch-sortable__item--drop-reversed.rinch-sortable__item--drop-before::after {
    top: 0;
    bottom: 0;
    left: auto;
    right: 0;
}
.rinch-sortable__item--drop-horizontal.rinch-sortable__item--drop-reversed.rinch-sortable__item--drop-after::after {
    top: 0;
    bottom: 0;
    left: 0;
    right: auto;
}
.rinch-sortable__item--refused::after {
    background-color: var(--rinch-sortable-refused-color, var(--rinch-color-red-6));
}
/* A drop into an empty list outlines the list. */
.rinch-sortable--drop-into {
    outline: var(--rinch-sortable-caret-size, 2px) dashed
        var(--rinch-sortable-caret-color, var(--rinch-primary-color));
    outline-offset: -2px;
}
.rinch-sortable--drop-into.rinch-sortable--refused {
    outline-color: var(--rinch-sortable-refused-color, var(--rinch-color-red-6));
}

/* Why a drop is refused, at the caret's edge of the item, inside its box: a
   box hanging outside it would grow a scrolling list's scrollable overflow and
   scroll it. Shown and hidden by an inline `display`; everything else here is
   a --rinch-sortable-reason-* property. */
.rinch-sortable__reason--shown {
    position: absolute;
    right: var(--rinch-sortable-reason-inset, 4px);
    bottom: var(--rinch-sortable-reason-inset, 4px);
    z-index: 3;
    pointer-events: none;
    max-width: var(--rinch-sortable-reason-max-width, calc(100% - 8px));
    padding: var(--rinch-sortable-reason-padding, 2px 6px);
    border-radius: var(--rinch-sortable-reason-radius, var(--rinch-radius-sm));
    background-color: var(
        --rinch-sortable-reason-bg,
        var(--rinch-sortable-refused-color, var(--rinch-color-red-6))
    );
    color: var(--rinch-sortable-reason-color, var(--rinch-color-white, #ffffff));
    font-size: var(--rinch-sortable-reason-font-size, var(--rinch-font-size-xs));
    line-height: 1.4;
    white-space: var(--rinch-sortable-reason-white-space, nowrap);
    overflow: hidden;
    text-overflow: ellipsis;
}
.rinch-sortable__reason--above {
    bottom: auto;
    top: var(--rinch-sortable-reason-inset, 4px);
}
.rinch-sortable > .rinch-sortable__reason--shown {
    bottom: auto;
    top: var(--rinch-sortable-reason-inset, 4px);
}

/* The keyboard flow's announcements: read, not shown (the element carries the
   same rules inline, for a document without this stylesheet). */
.rinch-sortable__live {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
}
"#
    .to_string()
}

/// Classes that make this sheet needed (`super::CATALOG`, #3315).
pub const TRIGGERS: &[&str] = &["rinch-sortable"];

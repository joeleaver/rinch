//! Scrolling a box into view: every scrolling ancestor, innermost first (#842).
//!
//! What CSSOM View's "scroll an element into view" does, and so what the
//! browser's `scrollIntoView({block: "nearest", inline: "nearest"})` — the
//! call `rinch-web` makes for the same request — does:
//!
//! - **Every** ancestor that scrolls is adjusted, innermost first and the page
//!   scroller (`<body>`, the UA sheet's `overflow-y: auto`) last. Each one
//!   brings the target's painted box, *as the scrollers inside it have just
//!   placed it*, into its scrollport. Desktop used to move the nearest
//!   `overflow-y` scroller and stop, so a target in a scroller below the fold
//!   of a scrolling page stayed below the fold.
//! - What an outer scroller brings into view is the target **clipped to the
//!   scrollports it is in**, as Chrome does (`ScrollRectToVisible` intersects
//!   the rect with each scroller it leaves): not the scroller around the
//!   target, whose box may be taller than the window.
//! - A scrollport is the **padding box** (`clientTop`/`clientHeight`): a
//!   padded scroller used to be measured from its border-box top against its
//!   content-box height and moved by its top padding for nothing (#1367).
//! - Both axes, each `nearest`: an edge already inside moves nothing, a box
//!   larger than the scrollport that covers it moves nothing, otherwise the
//!   near edge is aligned (the start edge for a box larger than the scrollport
//!   that sticks out past the end).
//! - The walk stops above a `position: fixed` box: the viewport holds it, and
//!   no scroller outside it can move it.
//! - What `nearest` brings into a scrollport is the target's border box
//!   grown by its `scroll-margin`, and the scrollport it is brought into is
//!   reduced by the scroller's `scroll-padding` (css-scroll-snap-1 §5, the
//!   "optimal viewing region"), percentages of the scrollport's own size, as
//!   Chrome's `scrollIntoView` does. A scrollport padded to less than nothing
//!   leaves an empty region at its start padding, and the target's start is
//!   aligned there. The page scroller's `scroll-padding` is `<html>`'s, as the
//!   viewport's is (`taffy_sync::root_element` in rinch-dom). The scrollports
//!   that clip what an outer scroller brings into view are not reduced.
//!
//! A scroller whose `scroll-behavior` is `smooth` (#2291) is not moved here:
//! every scroller's new offset is worked out as if it jumped (an outer one
//! needs the inner ones placed), then each smooth one is put back where it
//! was and its new offset queued as a smooth request, which the app animates
//! — Chrome animates a scroll-into-view, the caret reveal of typing included,
//! in a smooth scroller.
//!
//! Every scroller moved at once queues its `onscroll`
//! (`NodeTree::queue_scroll_event`), which the frame fires after its layout
//! (`dispatch_scroll_clamp_events`): a browser fires `scroll` at each box a
//! `scrollIntoView` moves, and a list that draws only the rows in view keeps
//! its window on that event.
//!
//! A placed request (`NodeHandle::scroll_to_fraction`) places the target in
//! the nearest scroller that scrolls vertically and is then `nearest` in every
//! other scroller and on the other axis — what the web backend does by setting
//! that scroller's `scrollTop` and then having `scrollIntoView` do the rest
//! without moving it again (#3631, `rinch-web`'s `placed_scroll.rs`). The
//! placed axis reads neither `scroll-padding` nor `scroll-margin`, as that
//! `scrollTop` write does not.
//!
//! The on-screen keyboard covers the bottom of the window without changing the
//! layout (`app/keyboard_inset.rs`), so a scroller's region ends where the
//! keyboard starts. An inner scroller with too little left above the keyboard
//! for the target keeps its whole region: the page, moved after it, is what
//! brings them both clear.
use peniko::kurbo::Rect;
use rinch_core::dom::{DomScroll, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::PositionValue;
use rinch_dom::scroll_snap::{SnapStrategy, rect_in_box, scroll_area_rect};

/// How far inside a scrollport an edge may stray and still be called inside:
/// layout's float sums put an edge that is exactly at the scrollport's edge a
/// hair past it, and the device-pixel round-up below would turn that hair into
/// a whole pixel of scroll.
const EDGE_SLOP: f64 = 1e-3;

/// Bring `target` into view of every scroller it is in. `placement` is
/// `Some((fraction, margin))` for a placed request. Returns whether any
/// scroller moved now (a smooth one moves from the next frame).
pub(super) fn reveal(d: &mut RinchDocument, target: u64, placement: Option<(f32, f32)>) -> bool {
    reveal_part(d, target, None, placement)
}

/// Bring `part` of `target`, a rectangle in its border box, clear of the
/// on-screen keyboard: vertically only, at once in a smooth scroller too, and
/// with [`KEYBOARD_GAP`] to spare. Returns whether any scroller moved.
#[cfg(any(feature = "windowing", test))]
pub(super) fn reveal_above_keyboard(d: &mut RinchDocument, target: u64, part: Rect) -> bool {
    reveal_part(d, target, Some(part), None)
}

/// What is left between a field brought clear of the keyboard and the
/// keyboard. One already clear by less stays where it is.
pub(super) const KEYBOARD_GAP: f64 = 8.0;

fn reveal_part(
    d: &mut RinchDocument,
    target: u64,
    part: Option<Rect>,
    placement: Option<(f32, f32)>,
) -> bool {
    let mut moved = false;
    // The smooth scrollers moved below, with where they were.
    let mut smooth: Vec<(u64, (f64, f64))> = Vec::new();
    let mut placement = placement;
    // The scrollers already adjusted: their scrollports clip what the next one
    // out brings into view.
    let mut passed: Vec<u64> = Vec::new();
    let mut below = target;
    while let Some(node) = d.tree.nodes.get(below) {
        // Nothing outside a fixed box can move it.
        if node.box_position() == PositionValue::Fixed {
            break;
        }
        let Some(scroller) = node.parent else { break };
        below = scroller;
        let Some(s) = d.tree.nodes.get(scroller) else {
            break;
        };
        // `scrolls_*`, not `overflow_*`: a `display: contents` ancestor has no
        // box to scroll (#1038).
        let (on_x, on_y) = match part {
            None => (s.scrolls_x(), s.scrolls_y()),
            // A page that hides its overflow still makes way.
            Some(_) => (
                false,
                s.scrolls_y() || (scroller == d.tree.body_id && s.is_scroll_container()),
            ),
        };
        if !on_x && !on_y {
            continue;
        }
        // `nearest` brings in the area its `scroll-margin` grows; a placed
        // scroll places the border box, as the web's does (a `scrollTop`
        // write from `getBoundingClientRect`).
        let mut area = match part {
            None => scroll_area_rect(&d.tree, target),
            Some(p) => {
                let local = (p.x0, p.y0, p.width(), p.height());
                let (x, y, w, h) =
                    rinch_dom::paint::rect_from_painted_box(&d.tree, target, 1.0, local);
                Rect::new(x, y, x + w, y + h)
            }
        };
        let mut border_box = rinch_dom::paint::painted_border_box(&d.tree, target, 1.0);
        for &inner in &passed {
            let port = scrollport_in_window(d, inner);
            area = area.intersect(port);
            border_box = border_box.intersect(port);
        }
        let place = if on_y { placement.take() } else { None };
        let before = d.tree.nodes[scroller].scroll_offset;
        let gap = if part.is_some() { KEYBOARD_GAP } else { 0.0 };
        match scroll_one(d, scroller, area, border_box, (on_x, on_y), place, gap) {
            Some(true) if part.is_none() && d.tree.scroll_behavior_smooth(scroller) => {
                smooth.push((scroller, before));
            }
            Some(changed) => {
                // The scroller hears its `scroll` event, as in a browser:
                // a list that draws only what is in view (a windowed `Tree`)
                // must learn it moved. Queued, so it fires after the frame's
                // layout with no borrow held; a smooth one is heard from the
                // animator instead.
                if changed {
                    d.tree.queue_scroll_event(scroller);
                    // A snap container rests where it was snapped.
                    d.snap_gesture_ended(scroller);
                }
                moved |= changed;
            }
            // A non-invertible transform on the chain: the subtree paints to
            // zero area, so no scroll position makes it visible.
            None => break,
        }
        passed.push(scroller);
    }
    // Each smooth scroller goes back to where it was, and animates to where
    // the walk put it.
    let now = d.animation_now_ms();
    for (scroller, before) in smooth {
        let after = d.tree.nodes[scroller].scroll_offset;
        d.tree.nodes[scroller].scroll_offset = before;
        d.tree.mark_scrolled(scroller);
        if after.0 != before.0 {
            d.tree.request_smooth_scroll(scroller, false, after.0, now);
        }
        if after.1 != before.1 {
            d.tree.request_smooth_scroll(scroller, true, after.1, now);
        }
    }
    moved
}

/// `scroller`'s scrollport — its padding box — where it is painted, in window
/// space.
fn scrollport_in_window(d: &RinchDocument, scroller: u64) -> Rect {
    let (left, top, width, height) = scrollport(d, scroller);
    let (x, y, w, h) =
        rinch_dom::paint::rect_from_painted_box(&d.tree, scroller, 1.0, (left, top, width, height));
    Rect::new(x, y, x + w, y + h)
}

/// `scroller`'s padding box in its own border-box space: `(left, top, width,
/// height)`.
/// That is the DOM's `clientLeft`, `clientTop`, `clientWidth` and
/// `clientHeight` (#3212).
fn scrollport(d: &RinchDocument, scroller: u64) -> (f64, f64, f64, f64) {
    let id = NodeId(scroller);
    (
        d.client_left(id),
        d.client_top(id),
        d.client_width(id),
        d.client_height(id),
    )
}

/// Adjust one scroller so `area` (window space, the target grown by its
/// `scroll-margin`) is in its scrollport's optimal viewing region, or, on
/// the vertical axis of a placed scroll, `border_box` (window space) is at
/// `placement`. An `area` that has to move vertically gets `gap` to spare.
/// `None` when either cannot be mapped into the scroller's
/// space; otherwise whether its offset changed.
fn scroll_one(
    d: &mut RinchDocument,
    scroller: u64,
    area: Rect,
    border_box: Rect,
    (on_x, on_y): (bool, bool),
    placement: Option<(f32, f32)>,
    gap: f64,
) -> Option<bool> {
    let Rect { x0, y0, x1, y1 } = rect_in_box(&d.tree, scroller, area)?;
    let placed = rect_in_box(&d.tree, scroller, border_box)?;

    let (left, top, width, height) = scrollport(d, scroller);
    let id = NodeId(scroller);
    let (cur_x, cur_y) = d.tree.nodes[scroller].scroll_offset;
    // `-range..=0` horizontally for a container that scrolls from its right
    // edge (#2546).
    let (min_x, max_x) = rinch_dom::paint::scrollbar::scroll_bounds(
        &d.tree,
        scroller,
        rinch_dom::paint::scrollbar::ScrollbarAxis::Horizontal,
    );
    let max_y = (d.scroll_height(id) - d.client_height(id)).max(0.0);
    let from_right = rinch_dom::paint::scrollbar::scrolls_from_right(&d.tree, scroller);
    // The optimal viewing region `nearest` aims for: the scrollport less
    // the scroller's `scroll-padding`, never less than empty.
    let [pad_top, pad_right, pad_bottom, pad_left] = d.tree.nodes[scroller]
        .computed_style
        .scroll_padding
        .resolve(width, height);
    let region_width = (width - pad_left - pad_right).max(0.0);
    let covered = keyboard_over(d, scroller, top + height).min(height);
    let clear = (height - pad_top - pad_bottom - covered).max(0.0);
    // The page is the last that can move: it goes by the keyboard whatever
    // is left.
    let covered = if clear >= y1 - y0 || scroller == d.tree.body_id {
        covered
    } else {
        0.0
    };
    let height = height - covered;
    let region_height = (height - pad_top - pad_bottom).max(0.0);

    let new_x = if !on_x {
        cur_x
    } else if from_right {
        // Mirrored: an rtl scrollport's start is its right edge, which a
        // target larger than it aligns to (CSSOM View's `nearest`).
        let end = left + width - pad_right;
        cur_x - nearest(end - x1, end - x0, region_width)
    } else {
        let start = left + pad_left;
        cur_x + nearest(x0 - start, x1 - start, region_width)
    };
    let new_y = if !on_y {
        cur_y
    } else if let Some((fraction, margin)) = placement {
        // The target's top at `fraction` of the scrollport's height, at least
        // `margin` inside either edge (the top edge wins when the target is
        // too tall for both).
        let (fraction, margin) = (f64::from(fraction), f64::from(margin));
        let at = (fraction * height)
            .min(height - margin - placed.height())
            .max(margin);
        cur_y + (placed.y0 - top) - at
    } else {
        let start = top + pad_top;
        match nearest(y0 - start, y1 - start, region_height) {
            0.0 => cur_y,
            _ => cur_y + nearest(y0 - gap - start, y1 + gap - start, region_height),
        }
    };

    // A snap container's scroll into view ends at the snap position nearest
    // where it aligned the target, as Chrome's does (`block: end` on an area
    // can snap to the one before it), on the axes it moved.
    let (new_x, new_y) = d
        .snap_choose(
            scroller,
            (cur_x, cur_y),
            (new_x, new_y),
            SnapStrategy::End,
            (on_x, on_y),
        )
        .unwrap_or((new_x, new_y));
    let scale = d.tree.device_scale;
    let new_x = settle(new_x, cur_x, (min_x, max_x), scale);
    let new_y = settle(new_y, cur_y, (0.0, max_y), scale);
    if new_x == cur_x && new_y == cur_y {
        return Some(false);
    }
    d.tree.nodes[scroller].scroll_offset = (new_x, new_y);
    // A scroll moves every box inside the scroller: repaint it, as the wheel
    // does (which also tells the hit cache).
    d.tree.mark_scrolled(scroller);
    Some(true)
}

/// How much of `scroller`'s scrollport, whose bottom edge is at `bottom` in its
/// own box, is behind the on-screen keyboard.
fn keyboard_over(d: &RinchDocument, scroller: u64, bottom: f64) -> f64 {
    let inset = d.tree.scroll.keyboard_inset;
    if inset <= 0.0 {
        return 0.0;
    }
    let Some((width, height)) = rinch_core::dom::DomLayout::viewport_size(d) else {
        return 0.0;
    };
    let clear = Rect::new(0.0, 0.0, f64::from(width), f64::from(height) - inset);
    rect_in_box(&d.tree, scroller, clear).map_or(0.0, |clear| (bottom - clear.y1).max(0.0))
}

/// The scroll delta that brings the edges `start..end` (from the scrollport's
/// start) into a scrollport `len` long, CSSOM View's `nearest`.
fn nearest(start: f64, end: f64, len: f64) -> f64 {
    let before = start < -EDGE_SLOP;
    let after = end > len + EDGE_SLOP;
    let larger = end - start > len;
    match (before, after) {
        // Inside, or covering the whole scrollport: nothing to gain.
        (false, false) | (true, true) => 0.0,
        (true, false) if !larger => start,
        (false, true) if larger => start,
        _ => end - len,
    }
}

/// Clamp a new offset to `min..=max`. `mark_scrolled` rounds the offset
/// toward 0 on the device pixel grid (#1543); scrolling away from 0 to reveal
/// a box — forward, or leftward in an rtl container whose `scrollLeft` is
/// negative (#2546) — that would stop up to a device pixel short of its far
/// edge, so that one is rounded away from 0 — as far as the range allows,
/// where the rounding toward 0 takes over again.
fn settle(new: f64, current: f64, (min, max): (f64, f64), scale: f64) -> f64 {
    let mut clamped = new.clamp(min, max);
    if scale.is_finite() && scale > 0.0 {
        if clamped > current && clamped > 0.0 {
            clamped = ((clamped * scale - 1e-6).ceil() / scale).clamp(clamped, max);
        } else if clamped < current && clamped < 0.0 {
            clamped = ((clamped * scale + 1e-6).floor() / scale).clamp(min, clamped);
        }
    }
    clamped
}

//! Which rows of a [`virtual_list`](super::virtual_list) are in view: from
//! the container's scroll offset and its height as laid out (issue #4009).
//!
//! The height counted is the box's own, below its top border, whether or not
//! a horizontal scrollbar covers part of it. A browser's classic scrollbar
//! comes with a row wider than the list, so counting only what it leaves
//! would make the rows depend on themselves: the row brings the bar, the bar
//! takes the room the row was in, the row goes and the bar with it, for ever
//! (issue #4021). Counted this way, at most the rows under the bar and the
//! bottom border are drawn unseen.

use std::ops::Range;

use crate::dom::NodeHandle;

/// The rows a list builds before its container has ever had a height.
pub(super) const UNMEASURED: Range<usize> = 0..20;

/// The rows in view, `overscan` more on each side, not yet held to the number
/// of items. `None` while the container has no height (not laid out, hidden,
/// or squeezed to nothing): there is nothing to measure, and the caller keeps
/// the rows it has.
///
/// A container taller than the window (one sized by its content, which is as
/// tall as the whole list) shows only what of it is inside the window, so its
/// rows are those: all of them would be the whole list.
pub(super) fn rows_in_view(
    container: &NodeHandle,
    scroll_top: f64,
    item_height: f64,
    overscan: usize,
) -> Option<Range<usize>> {
    let client = container.client_height();
    if client <= 0.0 {
        return None;
    }
    // The border box, and how far below its top edge the content starts. A
    // host that lays nothing out has only the client height.
    let (outer, border) = container.layout_size().map_or((client, 0.0), |(_, h)| {
        (f64::from(h), container.client_top())
    });
    let height = (outer - border).max(client);
    let (mut top, mut bottom) = (0.0, height);
    if let Some((_, window)) = container.viewport_size()
        && height > f64::from(window)
        && let Some(rect) = container.bounding_rect()
        && rect.height > 0.0
    {
        // The rect is the painted border box, which a transform may have
        // scaled.
        let scale = f64::from(rect.height) / (height + border);
        top = (f64::from(-rect.y) / scale - border).clamp(0.0, height);
        bottom = (f64::from(window - rect.y) / scale - border).clamp(0.0, height);
    }
    let first = ((scroll_top + top) / item_height).floor() as usize;
    let end = ((scroll_top + bottom) / item_height).ceil() as usize;
    Some(first.saturating_sub(overscan)..end.saturating_add(overscan))
}

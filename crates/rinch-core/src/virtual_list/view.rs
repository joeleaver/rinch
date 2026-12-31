//! Which rows of a [`virtual_list`](super::virtual_list) are in view: from
//! the container's scroll offset and its height as laid out (issue #4009).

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
    let height = container.client_height();
    if height <= 0.0 {
        return None;
    }
    let (mut top, mut bottom) = (0.0, height);
    if let Some((_, window)) = container.viewport_size()
        && height > f64::from(window)
        && let Some(rect) = container.bounding_rect()
        && rect.height > 0.0
    {
        // The rect is the painted box, which a transform may have scaled.
        let scale = f64::from(rect.height) / height;
        top = (f64::from(-rect.y) / scale).clamp(0.0, height);
        bottom = (f64::from(window - rect.y) / scale).clamp(0.0, height);
    }
    let first = ((scroll_top + top) / item_height).floor() as usize;
    let end = ((scroll_top + bottom) / item_height).ceil() as usize;
    Some(first.saturating_sub(overscan)..end.saturating_add(overscan))
}

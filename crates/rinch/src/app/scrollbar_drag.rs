//! A scrollbar thumb drag and the axis it moves along.

/// Which of a scroll container's two scrollbars an interaction is about.
///
/// One enum rather than a vertical and a horizontal copy of everything: the
/// thumb arithmetic is identical once you name the axis, and a single pointer
/// can only ever be dragging one bar, which a pair of parallel `Option` fields
/// would let the type system forget (#178).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ScrollAxis {
    /// The bar down the right-hand edge, moving `scroll_offset.1`.
    Vertical,
    /// The bar along the bottom edge, moving `scroll_offset.0`.
    Horizontal,
}

impl ScrollAxis {
    /// The component of a pointer position that moves this bar's thumb.
    pub(crate) fn along(self, x: f32, y: f32) -> f32 {
        match self {
            ScrollAxis::Vertical => y,
            ScrollAxis::Horizontal => x,
        }
    }
}

/// State for an active scrollbar drag operation.
///
/// Axis-generic: `start_pos` and every distance in [`ScrollbarDrag::track`] are
/// read along [`ScrollbarDrag::axis`].
pub(crate) struct ScrollbarDrag {
    /// The node ID of the scroll container being scrolled.
    pub node_id: u64,
    /// Which bar is being dragged.
    pub axis: ScrollAxis,
    /// The pointer coordinate along `axis` where the drag started, in the
    /// container's **own** space (`hit_testing::pointer_in_node`) — the space
    /// `ScrollbarDrag::container_size` and the painted thumb live in, so a
    /// drag inside a transformed container tracks the thumb (#203). See also
    /// the coordinate-space note on [`ScrollbarHit`](super::ScrollbarHit) for the DPI question
    /// (#299), which is unrelated and still open.
    pub start_pos: f32,
    /// The scroll offset along `axis` when the drag started.
    pub start_scroll: f64,
    /// The bar's geometry along `axis`, captured at the press — the *paint
    /// pass's* own numbers, so the thumb moves exactly as far as the pointer
    /// does (#400).
    pub track: rinch_dom::paint::scrollbar::ScrollbarTrack,
}

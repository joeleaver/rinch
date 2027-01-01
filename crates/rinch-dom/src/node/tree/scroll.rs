//! [`ScrollState`], the `NodeTree::scroll` group of per-document state.

use crate::computed_style::{
    OverflowValue, ScrollPaddingValue, ScrollSnapTypeValue, ScrollbarColorValue,
    ScrollbarWidthValue,
};
use crate::node::RawNodeId;
use crate::node::SmoothScrollRequest;

/// Scrolling requests and locks: smooth scrolls, scroll-into-view and
/// fraction requests, clamps, and the `lock_scroll` roots.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.scroll`.
pub struct ScrollState {
    /// Moved by every [`NodeTree::mark_scrolled`](crate::NodeTree::mark_scrolled): a scroll offset written,
    /// which moves the scroller's content without a layout. With
    /// [`Invalidation::layout_epoch`](crate::Invalidation::layout_epoch) it makes [`NodeTree::geometry_epoch`](crate::NodeTree::geometry_epoch).
    pub(in crate::node) scroll_epoch: u64,
    /// The programmatic scrolls a `scroll-behavior: smooth` box asked for
    /// (#2291), one per (box, axis), newest wins: a `scroll_top` /
    /// `scroll_left` write to such a box lands here instead of on its offset,
    /// and the app animates it (`rinch::app::smooth_wheel`). A host with no
    /// animator ([`NodeTree::take_smooth_scroll_requests`](crate::NodeTree::take_smooth_scroll_requests) never called) can call
    /// [`NodeTree::flush_smooth_scroll_requests`](crate::NodeTree::flush_smooth_scroll_requests) to land them at once.
    pub smooth_scroll_requests: Vec<SmoothScrollRequest>,
    /// The roots of every overlay currently holding a **scroll lock** (#474) —
    /// `Modal`/`Drawer`'s `lock_scroll`, arriving through
    /// [`DomScroll::set_scroll_locked`](rinch_core::dom::DomScroll::set_scroll_locked).
    ///
    /// A `Vec` rather than a flag or a count because it has to answer two
    /// questions at once: *is* the page locked (non-empty), and *which* subtrees
    /// are exempt — the dialog's own `overflow: auto` body still scrolls. It is
    /// counted by construction: each open overlay pushes its own root and
    /// removes one occurrence when it closes, so an inner modal closing leaves
    /// the outer one's entry behind and the page stays locked.
    ///
    /// Read through [`NodeTree::scroll_locked_out`](crate::NodeTree::scroll_locked_out). Not a `HashSet`: the same
    /// root can legitimately appear twice only through a double-lock bug, and a
    /// `Vec` of at most a handful of entries is cheaper to scan than to hash.
    pub scroll_lock_roots: Vec<RawNodeId>,
    /// Subtrees a scroll lock must **not** reach, whatever
    /// [`Self::scroll_lock_roots`] says (#474).
    ///
    /// A lock exempts its own overlay by naming its root, which works because an
    /// overlay's scrollable parts are its descendants. A **body portal** breaks
    /// that: the runtime's native `<select>` popup appends its option list to
    /// `<body>` on purpose (`select_widget.rs` — so it reuses layout, paint,
    /// theming, scrolling and hit testing), so a popup opened *inside* a locking
    /// `Modal` is not a descendant of the modal's root and the lock refuses its
    /// wheel and its thumb. `lock_scroll` defaults to `true`, so that reached
    /// every app with a long `<select>` in a dialog.
    ///
    /// It is a **second list rather than another entry in the first** because
    /// the first one is also the count: pushing the popup there would exempt it
    /// and *take a lock*, freezing the page whenever any `<select>` was open.
    ///
    /// This list is the runtime's own, for a node it builds with the concrete
    /// document in hand. A scroll container built through `RenderScope` /
    /// `NodeHandle` — a component's, or an app's — says the same thing with
    /// the `data-scroll-lock-exempt` attribute (#701), which
    /// [`NodeTree::scroll_locked_out`](crate::NodeTree::scroll_locked_out) reads on the same walk and which needs
    /// no release: it goes with its node. `ContextMenu` (`rinch-components`'
    /// `context_menu.rs`) is the other body portal today and carries neither:
    /// its dropdown declares no `overflow` and no `max-height`, so it is not a
    /// scroll container. Give it either and it needs the attribute.
    pub scroll_lock_exempt: Vec<RawNodeId>,
    /// Nodes that have requested scroll-into-view (deferred until after layout).
    pub scroll_into_view_requests: Vec<RawNodeId>,
    /// Nodes that have requested a scroll to a fraction of their scroll
    /// container's height, as `(node, fraction, margin)` (deferred until after
    /// layout, applied after `scroll_into_view_requests`).
    pub scroll_to_fraction_requests: Vec<(RawNodeId, f32, f32)>,
    /// Scroll offsets clamped by the layout engine, pending event dispatch.
    /// Layout must not mutate observable scroll state silently (#144), but it
    /// also can't fire handlers mid-resolve (the facade holds the document
    /// borrow), so `clamp_scroll_offsets` queues (node, clamped offset) pairs
    /// here — coalesced per node, last value wins, since layout may resolve
    /// more than once per frame — for the facade to drain after layout.
    /// Every programmatic scroll that moves a box queues here too
    /// ([`NodeTree::queue_scroll_event`](crate::NodeTree::queue_scroll_event)):
    /// a `scrollTop` write, a scroll into view, a caret reveal.
    pub pending_scroll_clamps: Vec<(RawNodeId, f64)>,
    /// `<html>`'s computed `overflow-x` and `overflow-y`, which belong to the
    /// viewport (CSS Overflow 3 §3.3, #3501): `<html>` stores `visible` as
    /// its own used value, and the page scroller (`<body>`, which stands for
    /// the viewport) takes these when either is not `visible`. Written by
    /// each sync of `<html>`'s style (`store_root_element_style`).
    pub root_overflow: (OverflowValue, OverflowValue),
    /// The rest of `<html>`'s style that belongs to the viewport (#3512):
    /// the page scroller takes it unless it is a scroll container of its
    /// own (`RinchDocument::apply_viewport_style`). Written with
    /// [`Self::root_overflow`].
    pub root_scroll_style: RootScrollStyle,
    /// The snap containers (`crate::scroll_snap`), listed as their style is
    /// assigned and dropped by the re-snap after layout once they no longer
    /// snap. Empty in a document with none, which is all the snapping costs
    /// it (`docs/design/scroll-snap.md` §4).
    pub snap: Vec<SnapRecord>,
    /// A snap style changed (a container's type or padding, an area's
    /// alignment, stop or margin) since the last re-snap: the next
    /// `resolve_layout` re-snaps even when it moves no box, as such a change
    /// moves none.
    pub snap_owed: bool,
    /// The scroll snap events owed to the app (#3694), in the order they
    /// happened: drained with [`crate::RinchDocument::drain_snap_events`]
    /// after the layout, beside the `onscroll`s. Empty in a document with
    /// no snap container.
    pub snap_events: Vec<SnapEventRecord>,
    /// Offsets written while a layout was owed, for the next `resolve_layout`
    /// to hold to their range (`crate::scroll_range`).
    pub(crate) unsettled: Vec<crate::scroll_range::UnsettledScroll>,
    /// Where the elements that stopped being scroll containers were scrolled
    /// to, for when they are again (`NodeTree::put_offset_by`).
    pub(crate) put_by: Vec<(RawNodeId, (f64, f64))>,
    /// The scroll extents read while a layout was owed: a write of one means
    /// the end that layout will find (`crate::scroll_range`).
    pub(crate) stale_extents: std::cell::RefCell<crate::scroll_range::StaleExtents>,
    /// How much of the viewport's bottom edge the on-screen keyboard covers,
    /// in CSS pixels: a scroll into view keeps its target above it. The
    /// layout is the same with the keyboard up.
    pub keyboard_inset: f64,
    /// How far past its content's end the page scroller can go, for a field
    /// the keyboard covers and the page's own range cannot bring clear. 0
    /// but while one is held up that way.
    pub keyboard_pan: f64,
}

/// Which scroll snap event a [`SnapEventRecord`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapEventKind {
    /// `scrollsnapchanging`: the targets a scroll is headed for changed.
    Changing,
    /// `scrollsnapchange`: a scroll came to rest on new targets.
    Change,
}

/// One scroll snap event owed to a snap container (#3694).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapEventRecord {
    /// The snap container it fires at.
    pub node: RawNodeId,
    /// Which event.
    pub kind: SnapEventKind,
    /// The areas it names, `[x, y]` (inline, block): `None` on an axis where
    /// nothing is snapped.
    pub areas: [Option<RawNodeId>; 2],
}

/// What a snap container was last snapped to (`crate::scroll_snap`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapRecord {
    pub node: RawNodeId,
    /// The offset its last snap left it at, after `mark_scrolled`; `None`
    /// until it has been snapped once.
    pub rest: Option<(f64, f64)>,
    /// The areas it rests on, `[x, y]`: `None` on an axis where it did not
    /// snap.
    pub areas: [Option<RawNodeId>; 2],
    /// A gesture or glide is moving it, which snaps it when it ends; the
    /// re-snap after layout leaves it alone until then.
    pub busy: bool,
    /// The areas its last `scrollsnapchange` named (#3694), `[x, y]`; `None`
    /// on both until its first snap, which reports what it found.
    pub reported: [Option<RawNodeId>; 2],
    /// The areas its last `scrollsnapchanging` named, or its last snap rested
    /// on: what a scroll is headed for, compared with each new heading.
    pub heading: [Option<RawNodeId>; 2],
    /// Not snapped yet: its first snap fires `scrollsnapchange` alone, as
    /// Chrome's first snap of a container does.
    pub fresh: bool,
}

/// The properties besides `overflow` that CSS applies to the viewport from
/// the root element, never from `<body>` (#3512), as `<html>` computes
/// them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RootScrollStyle {
    /// `scroll-behavior: smooth` (CSSOM View §12.1).
    pub scroll_behavior_smooth: bool,
    /// The real `scrollbar-width` (css-scrollbars-1 §3), `None` for `auto`.
    pub scrollbar_width: Option<ScrollbarWidthValue>,
    /// The real `scrollbar-color` (css-scrollbars-1 §2), `None` for `auto`,
    /// its colours resolved against `<html>`'s `color`.
    pub scrollbar_color: Option<ScrollbarColorValue>,
    /// `scroll-padding` (css-scroll-snap-1 §5.1, which applies the root
    /// element's to the viewport).
    pub scroll_padding: ScrollPaddingValue,
    /// `scroll-snap-type` (css-scroll-snap-1 §6.1, which applies the root
    /// element's to the viewport).
    pub scroll_snap_type: Option<ScrollSnapTypeValue>,
}

impl ScrollState {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            scroll_epoch: 0,
            smooth_scroll_requests: Vec::new(),
            scroll_lock_roots: Vec::new(),
            scroll_lock_exempt: Vec::new(),
            scroll_into_view_requests: Vec::new(),
            scroll_to_fraction_requests: Vec::new(),
            pending_scroll_clamps: Vec::new(),
            root_overflow: (OverflowValue::Visible, OverflowValue::Visible),
            root_scroll_style: RootScrollStyle::default(),
            snap: Vec::new(),
            snap_owed: false,
            snap_events: Vec::new(),
            unsettled: Vec::new(),
            put_by: Vec::new(),
            stale_extents: Default::default(),
            keyboard_inset: 0.0,
            keyboard_pan: 0.0,
        }
    }
}

impl Default for ScrollState {
    fn default() -> Self {
        Self::new()
    }
}

//! State a stacking-context sequence holds while it paints: the scroll
//! containers whose bars it draws itself, the [`paint_subtree`] snapshot
//! marker, and the bars it paints after their last contained entry.

use super::*;

thread_local! {
    /// Scroll containers whose bars the stacking-context sequence being
    /// painted draws itself, after their last contained entry (#1717): their
    /// own `paint_node` skips them. A stack, since sequences nest; each
    /// sequence pushes its [`crate::stacking::PaintOrder::bars`] and truncates
    /// on the way out.
    static DEFERRED_BARS: RefCell<Vec<RawNodeId>> = const { RefCell::new(Vec::new()) };

    /// A [`paint_subtree`] is running. Its scene is appended at the drag's
    /// offset, which is fractional, so the device pixels
    /// [`PaintOrder::grouped_by_clip`](crate::stacking::PaintOrder::grouped_by_clip)
    /// would judge are not the ones it lands on: clips meeting on a whole pixel
    /// here can share one there. A ghost keeps the true sequence.
    pub(super) static SNAPSHOT_PAINT: Cell<bool> = const { Cell::new(false) };
    /// The root of the [`paint_subtree`] being painted, if any.
    static SNAPSHOT_ROOT: Cell<Option<RawNodeId>> = const { Cell::new(None) };
}

/// Whether the sequence being painted draws `node_id`'s bars itself.
pub(super) fn bars_deferred(node_id: RawNodeId) -> bool {
    DEFERRED_BARS.with(|d| d.borrow().contains(&node_id))
}

/// Marks a [`paint_subtree`] for the length of its paint.
pub(super) struct SnapshotPaintScope;

impl SnapshotPaintScope {
    pub(super) fn enter(root: RawNodeId) -> Self {
        SNAPSHOT_PAINT.set(true);
        SNAPSHOT_ROOT.set(Some(root));
        PAINTED_HIGHLIGHTS.with(|h| h.borrow_mut().clear());
        Self
    }
}

impl Drop for SnapshotPaintScope {
    fn drop(&mut self) {
        SNAPSHOT_PAINT.set(false);
        SNAPSHOT_ROOT.set(None);
    }
}

/// Whether the entry of `span`, a relative inline element or atomic inline
/// (#3956), is painted by the paint under way (#2819): always in a document paint; in a
/// [`paint_subtree`] only when the stacking context whose sequence holds it
/// is the snapshot's root or inside it. A drag ghost of a plain box holding
/// such a span has no sequence to draw it, so its IFC root draws it. An
/// inline element that is a stacking context holds a sequence only where its
/// own entry is painted, so the walk goes on above it; one split around a
/// block (#513) holds none, its boxes being its container's.
pub(super) fn layered_entry_is_painted(tree: &NodeTree, span: &Node) -> bool {
    let Some(snapshot) = SNAPSHOT_ROOT.get() else {
        return true;
    };
    let mut cur = span.parent;
    while let Some(id) = cur {
        let Some(n) = tree.get_live(id) else {
            return true;
        };
        if id == snapshot {
            return id == tree.body_id || (n.creates_stacking_context() && !n.is_split_inline());
        }
        if id == tree.body_id
            || (n.creates_stacking_context()
                && !n.is_flowed_inline_element()
                && !n.is_split_inline())
        {
            return true;
        }
        cur = n.parent;
    }
    true
}

/// Pushes a sequence's deferred scrollers and takes them back off on drop.
pub(super) struct DeferredBarsScope(usize);

impl DeferredBarsScope {
    pub(super) fn enter(bars: &[crate::stacking::DeferredBars]) -> Self {
        DEFERRED_BARS.with(|d| {
            let mut d = d.borrow_mut();
            let len = d.len();
            d.extend(bars.iter().map(|b| b.node_id));
            Self(len)
        })
    }
}

impl Drop for DeferredBarsScope {
    fn drop(&mut self) {
        DEFERRED_BARS.with(|d| d.borrow_mut().truncate(self.0));
    }
}

/// Draw `node_id`'s overlay scrollbars, its border box at device-space
/// `(x, y)` under `transform`.
///
/// Both axes, from one set of metrics (#178): thickness 6, margin 2, minimum
/// thumb 20, 40% black, fully rounded — the numbers the vertical bar has
/// always used, so the two read as one feature.
///
/// The geometry itself lives in `paint::scrollbar`, shared with the desktop
/// input path, because the two used to derive it separately and had drifted
/// apart (#400): a drag did not move the thumb the distance the pointer
/// moved. Anything about *where* a bar is belongs there; what is left here is
/// how it is drawn.
///
/// Called from the container's own `paint_node`, or — when the container's
/// positioned descendants are hoisted past it — from the stacking-context
/// sequence after the last of them (#1717).
pub(super) fn paint_scrollbars(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    x: f64,
    y: f64,
    node_transform: Affine,
) {
    let Some(node) = tree.get(node_id) else {
        return;
    };
    let w = node.layout.width as f64 * scale;
    let h = node.layout.height as f64 * scale;
    let bars = scrollbar::scrollbars(tree, node_id, scale);
    let thickness = bars.thickness;
    let margin = bars.margin;

    // The thumb's colour follows `scrollbar-color` (or
    // `--rinch-scrollbar-color`), or the container's own palette when that
    // says `auto` (#416, #3512). `scrollbar-width: none` reaches here as
    // "no bars", so nothing below runs for it.
    let mut fill_rounded = |rect: Rect, colour: AlphaColor<Srgb>| {
        let shape = RoundedRect::from_rect(rect, thickness * 0.5);
        painter.fill(
            Fill::NonZero,
            node_transform,
            &Brush::Solid(colour),
            &shape.into(),
        );
    };

    if let Some(track) = bars.vertical {
        let scrollbar_x = x + w - thickness - margin;
        // A track is only painted when asked for: rinch's bar is an
        // overlay, and a track under it would change the look of
        // every existing app.
        if let Some(track_color) = bars.track_color {
            fill_rounded(
                Rect::new(
                    scrollbar_x,
                    y + track.track_start,
                    scrollbar_x + thickness,
                    y + track.track_start + track.track_len,
                ),
                track_color,
            );
        }
        let thumb_y = y + track.thumb_start(node.scroll_offset.1 * scale);
        fill_rounded(
            Rect::new(
                scrollbar_x,
                thumb_y,
                scrollbar_x + thickness,
                thumb_y + track.thumb_len,
            ),
            bars.thumb_color,
        );
    }

    if let Some(track) = bars.horizontal {
        let scrollbar_y = y + h - thickness - margin;
        if let Some(track_color) = bars.track_color {
            fill_rounded(
                Rect::new(
                    x + track.track_start,
                    scrollbar_y,
                    x + track.track_start + track.track_len,
                    scrollbar_y + thickness,
                ),
                track_color,
            );
        }
        let thumb_x = x + track.thumb_start(node.scroll_offset.0 * scale);
        fill_rounded(
            Rect::new(
                thumb_x,
                scrollbar_y,
                thumb_x + track.thumb_len,
                scrollbar_y + thickness,
            ),
            bars.thumb_color,
        );
    }
}

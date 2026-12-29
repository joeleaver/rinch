//! Lines beside floats.
//!
//! An IFC root is a Taffy leaf, and Taffy hands a leaf in a block formatting
//! context that has floats the context itself (rinch's Taffy fork,
//! `TaffyTree::compute_layout_with_block_measure`). [`FloatBands::of`] reads
//! from it how much of the root's content box the floats leave free at each
//! height, and the line breaker gives each line the room beside the floats
//! its whole height overlaps (`parley`'s per-line `line_x` and
//! `line_max_advance`). A line that cannot hold even its first piece of
//! content beside a float is moved down to where there is more room (CSS 2.2
//! §9.5: "the line box is shifted downward until either some content fits or
//! there are no more floats present"), and lines below the floats get the
//! full width again.

/// How far a float intrudes into an IFC root's content box over one span of
/// its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    /// The top and bottom of the span, from the content box's top.
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    /// How far in from the content box's left and right edges lines start
    /// and end over the span.
    pub(crate) left: f32,
    pub(crate) right: f32,
}

/// Where an IFC root's lines may go beside the floats of its block
/// formatting context, from its content box's top down. Empty when no float
/// is beside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FloatBands {
    bands: Vec<Band>,
    /// The content-box width the bands were read at: where a right float's
    /// room ends is measured from it, not from the width a line is broken
    /// at (paint breaks an auto-width root a pixel wider).
    width: f32,
}

/// More bands than any real float context has; a guard against a slot that
/// does not move down.
const MAX_BANDS: usize = 4096;

impl FloatBands {
    /// The bands a leaf whose content box starts `content_left` and
    /// `content_top` in from its border box, and is `content_width` wide,
    /// sees in `ctx`.
    pub(crate) fn of(
        ctx: &taffy::BlockContext<'_>,
        content_left: f32,
        content_top: f32,
        content_width: f32,
    ) -> Self {
        let mut bands = Vec::new();
        let mut y = content_top;
        while bands.len() < MAX_BANDS {
            let slot = ctx.find_content_slot(y, taffy::Clear::None, None);
            if slot.segment_id.is_none() || !slot.height.is_finite() || slot.height <= 0.0 {
                break;
            }
            let left = (slot.x - content_left).max(0.0);
            let right = (content_left + content_width - (slot.x + slot.width)).max(0.0);
            let top = slot.y.max(y) - content_top;
            let bottom = slot.y + slot.height - content_top;
            if left > 0.0 || right > 0.0 {
                bands.push(Band {
                    top,
                    bottom,
                    left,
                    right,
                });
            }
            y = slot.y + slot.height;
        }
        Self {
            bands,
            width: content_width,
        }
    }

    /// The bands a leaf with `style`, laid out with `inputs`, sees in `ctx`.
    /// Empty when the leaf's width is not known yet.
    pub(crate) fn of_leaf(
        ctx: &taffy::BlockContext<'_>,
        inputs: &taffy::LayoutInput,
        style: &taffy::Style,
    ) -> Self {
        match LeafBox::of(inputs, style) {
            Some(leaf) if ctx.has_active_floats(0.0) => leaf.bands(ctx),
            _ => Self::default(),
        }
    }

    /// The content-box width the bands were read at.
    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// The left inset and width of a line from `top` to `bottom` broken at
    /// `full`: the room left beside every band the line overlaps. A line
    /// overlaps the band it starts in, whatever its height (one of no height
    /// too). That is tested as such: `bottom.max(top + f32::EPSILON)` did not
    /// make a line of no height reach a band starting at its top, since
    /// `20.0 + f32::EPSILON == 20.0` in `f32`, and a line starting on a
    /// band's top was given the whole width (review of #2374).
    pub(crate) fn room(&self, top: f32, bottom: f32, full: f32) -> (f32, f32) {
        let (mut left, mut right) = (0.0f32, 0.0f32);
        for b in &self.bands {
            if (b.top < bottom || b.top <= top) && top < b.bottom {
                left = left.max(b.left);
                right = right.max(b.right);
            }
        }
        let end = if right > 0.0 {
            (self.width - right).min(full)
        } else {
            full
        };
        (left, (end - left).max(0.0))
    }

    /// [`Self::room`] for breaking a line in: with [`crate::ifc::fit_noise`]
    /// to spare, for a box sized to hold the floats and the text beside them,
    /// whose width less the floats' is a float step short of the text's
    /// (#3922).
    pub(crate) fn room_to_break(&self, top: f32, bottom: f32, full: f32) -> (f32, f32) {
        let (left, width) = self.room(top, bottom, full);
        (left, width + crate::ifc::fit_noise(full))
    }

    /// The first height below `y` where the room changes: the bottom of a
    /// band that a line starting at `y` overlaps, or `None` when no band
    /// reaches below `y`.
    pub(crate) fn next_change_below(&self, y: f32) -> Option<f32> {
        self.bands
            .iter()
            .map(|b| b.bottom)
            .filter(|&bottom| bottom > y + 0.001)
            .reduce(f32::min)
    }
}

/// Where a leaf's content box is in its border box, and how wide it is: what
/// turns the block context's coordinates into the lines'.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LeafBox {
    left: f32,
    top: f32,
    width: f32,
}

impl LeafBox {
    /// The content box of a leaf with `style`, laid out with `inputs`;
    /// `None` when its width is not known yet.
    pub(crate) fn of(inputs: &taffy::LayoutInput, style: &taffy::Style) -> Option<Self> {
        use taffy::{CoreStyle, ResolveOrZero};
        let cb = inputs.parent_size.width;
        let padding = style.padding().resolve_or_zero(cb, |_, _| 0.0);
        let border = style.border().resolve_or_zero(cb, |_, _| 0.0);
        let width = inputs
            .known_dimensions
            .width
            .or(match inputs.available_space.width {
                taffy::AvailableSpace::Definite(w) => Some(w),
                _ => None,
            })?;
        let left = padding.left + border.left;
        Some(Self {
            left,
            top: padding.top + border.top,
            width: (width - left - padding.right - border.right).max(0.0),
        })
    }

    /// The room the floats in `ctx` leave this leaf's lines.
    pub(crate) fn bands(&self, ctx: &taffy::BlockContext<'_>) -> FloatBands {
        FloatBands::of(ctx, self.left, self.top, self.width)
    }
}

/// Whether Taffy leaf `leaf` is an IFC root's measure leaf: the leaf an IFC
/// root lays its lines out in when it keeps out-of-flow children (floats
/// among them) as Taffy children. The floats right before such a leaf are
/// its root's own, which its line breaker places at the lines they stand in;
/// an IFC root that is its own leaf has no float children, so the floats
/// before it are its siblings, placed where they stand.
///
/// It reads only the box's id and context, never the tree: Taffy calls it
/// while the layout tree is borrowed for the compute. A leaf whose root was
/// freed would still answer `true`, but there is none: freeing a root frees
/// its leaf (`NodeTree::remove_subtree`), and the tree check's
/// `L freed` names one that survived.
pub(crate) fn is_measure_leaf(
    leaf: taffy::NodeId,
    context: Option<&crate::node::NodeContext>,
) -> bool {
    matches!(context, Some(crate::node::NodeContext::InlineRoot(_)))
        && matches!(
            crate::node::LayoutBoxId::of_view_node(leaf).kind(),
            crate::node::LayoutBoxKind::MeasureLeaf(_)
        )
}

/// The id a pending float of node `float` carries
/// (`taffy::PendingFloat::node_id`): Taffy's algorithms run over rinch's
/// layout tree, which names a box to them by its [`LayoutBoxId`]
/// (`LayoutBoxId::view_node`), and a node's box by the node's id. A node
/// with no box is no pending float, so no float carries the id.
///
/// [`LayoutBoxId`]: crate::node::LayoutBoxId
fn pending_float_id(float: crate::node::RawNodeId) -> taffy::NodeId {
    crate::node::LayoutBoxId::node(float).view_node()
}

/// [`crate::ifc::PlaceFloats`] over the block context a paragraph is laid
/// out in: its pending floats (`BlockContext::pending_floats`, the floats
/// right before its measure leaf, which rinch's Taffy fork leaves for the
/// leaf to place) are placed where the line breaker reaches them.
pub(crate) struct BlockFloats<'c, 'b> {
    pub(crate) ctx: &'c mut taffy::BlockContext<'b>,
    pub(crate) leaf: LeafBox,
}

impl BlockFloats<'_, '_> {
    /// The pending float for node `float`, if it is one and still waits.
    fn waiting(&self, float: crate::node::RawNodeId) -> Option<usize> {
        let id = pending_float_id(float);
        self.ctx
            .pending_floats()
            .iter()
            .position(|p| p.node_id == id && p.placed().is_none())
    }
}

impl crate::ifc::PlaceFloats for BlockFloats<'_, '_> {
    fn width(&self, float: crate::node::RawNodeId) -> Option<f32> {
        let index = self.waiting(float)?;
        Some(self.ctx.pending_floats()[index].size.width)
    }

    fn place(&mut self, float: crate::node::RawNodeId, y: f32) -> Option<FloatBands> {
        let index = self.waiting(float)?;
        self.ctx.place_pending_float(index, y + self.leaf.top);
        Some(self.leaf.bands(self.ctx))
    }
}

/// The width of a paragraph asked only its intrinsic width beside its own
/// floats (`BlockContext::is_intrinsic`, #2326). The floats share the lines
/// they stand in (CSS 2.2 §9.5), so at max-content a line is as wide as its
/// `text-indent` (which may be negative, #3943), its content and its floats
/// together (Blink's `NGInlineNode::ComputeMinMaxSizes`):
/// an auto table cell or a float holding `<float> text` is as wide as both,
/// not the wider of the two.
///
/// `max_layout` is the paragraph broken at max-content with no float placed,
/// and `max_measured` the width of its lines. Each line's floats are the float
/// boxes in it ([`crate::ifc::FLOAT_BOX`]), with the widths the container
/// measured (`pending_floats`); a float that clears a side starts that side's
/// sum again, as the container sums its own floats. Asked at a definite room
/// (a fit-content question: a float holding the paragraph), `at_room` is that
/// room and the width of the lines broken in it, and the answer is CSS's
/// `min(max-content, max(min-content, room))`: the max-content width with the
/// floats, no wider than the room, unless the lines broken in it or a float
/// alone are wider (#2339 review: lines broken in the room before the floats
/// were added made a float holding `<float 100> 90 120` 190 wide in 200,
/// where Chrome makes it 200).
pub(crate) fn intrinsic_width_beside_floats(
    ctx: &taffy::BlockContext<'_>,
    max_layout: &parley::Layout<peniko::Brush>,
    max_measured: f32,
    at_room: Option<(f32, f32)>,
) -> f32 {
    let pending = ctx.pending_floats();
    let float_of = |id: u64| {
        let id = pending_float_id(crate::ifc::float_box_node(id)?);
        pending.iter().find(|p| p.node_id == id)
    };
    let mut widest = max_measured;
    for line in max_layout.lines() {
        let (mut sides, mut most) = ([0.0f32; 2], 0.0f32);
        for item in line.items() {
            let parley::PositionedLayoutItem::InlineBox(b) = item else {
                continue;
            };
            let Some(float) = float_of(b.id) else {
                continue;
            };
            if matches!(float.clear, taffy::Clear::Left | taffy::Clear::Both) {
                sides[0] = 0.0;
            }
            if matches!(float.clear, taffy::Clear::Right | taffy::Clear::Both) {
                sides[1] = 0.0;
            }
            sides[float.direction as usize] += float.size.width;
            most = most.max(sides[0] + sides[1]);
        }
        if most > 0.0 {
            let m = line.metrics();
            widest = widest.max(m.indent + m.advance - m.hanging_advance + most);
        }
    }
    match at_room {
        Some((room, measured)) => {
            let widest_float = pending.iter().map(|p| p.size.width).fold(0.0, f32::max);
            widest.min(room).max(measured).max(widest_float)
        }
        None => widest,
    }
}

/// Where `cluster` starts, from the content box's left edge.
///
/// parley (0.11.1, and 0.12 still) places a line's glyph runs and inline boxes from the line's
/// start (`LineMetrics::inline_min_coord`, its `line_x`), and so do its hit
/// test and selection rectangles, but `Cluster::visual_offset` (and
/// `Cursor::geometry`, which uses it) leave the start out. It is `0` but for a
/// line beside a float, where it is where the line starts.
pub(crate) fn cluster_x(cluster: &parley::layout::Cluster<'_, peniko::Brush>) -> Option<f32> {
    Some(cluster.visual_offset()? + cluster.line().metrics().inline_min_coord)
}

/// `cursor`'s caret box in `layout`, with its line's start counted
/// ([`cluster_x`]): `Cursor::geometry` at no width, moved to the line its top
/// is the top of (since parley 0.12 the higher of the line box's top and its
/// content's).
pub(crate) fn caret_box(
    layout: &parley::layout::Layout<peniko::Brush>,
    cursor: &parley::editing::Cursor,
) -> parley::BoundingBox {
    let mut geom = cursor.geometry(layout, 0.0);
    // parley 0.12's caret top is the higher of the line box's top and its
    // content's (`cursor_rect`), so the line is found by that.
    if let Some(line) = layout.lines().find(|l| {
        let m = l.metrics();
        f64::from(m.block_min_coord.min(m.content_block_min_coord)) == geom.y0
    }) {
        let start = f64::from(line.metrics().inline_min_coord);
        geom.x0 += start;
        geom.x1 += start;
    }
    geom
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bands(b: &[(f32, f32, f32, f32)]) -> FloatBands {
        FloatBands {
            bands: b
                .iter()
                .map(|&(top, bottom, left, right)| Band {
                    top,
                    bottom,
                    left,
                    right,
                })
                .collect(),
            width: 300.0,
        }
    }

    #[test]
    fn a_line_gets_the_room_beside_every_band_it_overlaps() {
        let b = bands(&[(0.0, 50.0, 100.0, 0.0), (40.0, 80.0, 0.0, 60.0)]);
        assert_eq!(b.room(0.0, 20.0, 300.0), (100.0, 200.0));
        assert_eq!(b.room(30.0, 50.0, 300.0), (100.0, 140.0));
        assert_eq!(b.room(50.0, 70.0, 300.0), (0.0, 240.0));
        assert_eq!(b.room(80.0, 100.0, 300.0), (0.0, 300.0));
        // Broken a pixel wider: the right float's edge stays where it is.
        assert_eq!(b.room(50.0, 70.0, 301.0), (0.0, 240.0));
        assert_eq!(b.room(80.0, 100.0, 301.0), (0.0, 301.0));
    }

    #[test]
    fn the_room_changes_at_the_bottom_of_a_band() {
        let b = bands(&[(0.0, 50.0, 100.0, 0.0), (40.0, 80.0, 0.0, 60.0)]);
        assert_eq!(b.next_change_below(0.0), Some(50.0));
        assert_eq!(b.next_change_below(50.0), Some(80.0));
        assert_eq!(b.next_change_below(80.0), None);
    }
}

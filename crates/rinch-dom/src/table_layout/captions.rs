//! Captions: their margins and the bands they take out of the table's box.
//! See the `table_layout` module docs, *Captions*.

use super::structure::is_host;
use crate::RinchDocument;
use crate::computed_style::values::DimensionValue;
use crate::computed_style::values::DisplayValue;
use crate::computed_style::values::TablePart;
use crate::node::NodeTree;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Whether caption `node`'s margins wait on a compute: one is a
    /// percentage or a `calc()`, which resolve against the table's width, or
    /// a side margin is `auto` beside a `width`, which shares the room the
    /// table leaves it. [`Self::patch_caption_margins`] resolves them.
    pub(crate) fn caption_margins_need_layout(node: &crate::node::Node) -> bool {
        use crate::computed_style::values::LengthPercentageAutoValue as M;
        let Some(c) = &node.table_cell else {
            return false;
        };
        if c.outside == [0.0; 4] || node.computed_style.table_part != TablePart::Caption {
            return false;
        }
        let cs = &node.computed_style;
        let relative = |m: M| matches!(m, M::Percent(_) | M::Calc { .. });
        relative(cs.margin_top)
            || relative(cs.margin_right)
            || relative(cs.margin_bottom)
            || relative(cs.margin_left)
            || (caption_is_sized(cs)
                && (matches!(cs.margin_left, M::Auto) || matches!(cs.margin_right, M::Auto)))
    }

    /// Write caption `id`'s margins into its Taffy style `ts`, resolved
    /// against the table's border-box width from the last compute (CSS: a
    /// caption's containing block is the table wrapper, as wide as the
    /// table). A percentage side margin resolves only when the table has a
    /// width of its own; in a table as wide as its content it would feed its
    /// own basis, and it is taken as zero (Chrome resolves it against the
    /// final width). A top or bottom one always resolves: it sizes no width.
    pub(crate) fn patch_caption_margins(
        &self,
        id: RawNodeId,
        taffy_id: taffy::NodeId,
        ts: &mut taffy::Style,
    ) {
        let node = &self.tree.nodes[id];
        let Some(c) = &node.table_cell else {
            return;
        };
        let Some(table) = self.tree.taffy.parent(taffy_id) else {
            return;
        };
        let (Ok(t), Ok(own)) = (
            self.tree.taffy.layout(table),
            self.tree.taffy.layout(taffy_id),
        ) else {
            return;
        };
        let definite = node
            .parent
            .and_then(|p| Self::table_of(&self.tree, p))
            .and_then(|t| self.tree.nodes[t].table_box.as_ref())
            .is_some_and(|b| b.definite);
        let basis = CaptionBasis {
            full: t.size.width,
            percent: definite.then_some(t.size.width),
            // A caption is outside the table's border too (#2394).
            table: t.size.width,
            caption: own.size.width,
        };
        let [top, right, bottom, left] =
            caption_margins(&node.computed_style, c.outside, Some(basis));
        ts.margin = taffy::Rect {
            top: taffy::LengthPercentageAuto::length(top),
            right: taffy::LengthPercentageAuto::length(right),
            bottom: taffy::LengthPercentageAuto::length(bottom),
            left: taffy::LengthPercentageAuto::length(left),
        };
    }
}

/// How far table `node`'s captions reach into its box, above its rows and
/// below them, in CSS px: the bands its own background, border and shadows
/// leave out (its outline does not), since a caption is outside the table box (CSS 2.2
/// §17.4, #2394). `None` for a box with no caption, and for a block standing
/// for an anonymous table, which keeps its captions inside its own border.
pub(crate) fn caption_bands(tree: &NodeTree, node: &crate::node::Node) -> Option<(f32, f32)> {
    let b = node.table_box.as_ref()?;
    if is_host(node) || (b.first_row <= 1 && b.bottom_captions == 0) {
        return None;
    }
    let (mut top, mut bottom) = (0.0f32, node.layout.height);
    for &id in &b.placed {
        let Some(n) = tree.nodes.get(id) else {
            continue;
        };
        let (Some(c), Some(t)) = (&n.table_cell, tree.taffy.taffy_of_node(n.id)) else {
            continue;
        };
        if n.computed_style.table_part != TablePart::Caption
            || n.computed_style.display == DisplayValue::None
        {
            continue;
        }
        let Ok(l) = tree.taffy.layout(t) else {
            continue;
        };
        // Its margin box, less what its margins take back from the table.
        if (c.row as usize) < b.first_row {
            top = top.max(n.layout.y + n.layout.height + l.margin.bottom - c.outside[2]);
        } else {
            bottom = bottom.min(n.layout.y - (l.margin.top - c.outside[0]));
        }
    }
    let bottom = (node.layout.height - bottom).max(0.0);
    (top > 0.0 || bottom > 0.0).then_some((top, bottom))
}

/// A length margin's px; anything else is 0 here.
pub(super) fn margin_px(m: crate::computed_style::LengthPercentageAutoValue) -> f32 {
    match m {
        crate::computed_style::LengthPercentageAutoValue::Length(v) => v,
        _ => 0.0,
    }
}

/// What a caption's margins resolve against, from the last compute.
#[derive(Debug, Clone, Copy)]
pub(super) struct CaptionBasis {
    /// The table's border-box width, for a percentage top or bottom margin.
    full: f32,
    /// The same for a percentage side margin, when the table has a width of
    /// its own: in a table as wide as its content, a side margin would feed
    /// its own basis.
    percent: Option<f32>,
    /// The table's width inside its border, where the caption is.
    table: f32,
    /// The caption's border-box width.
    caption: f32,
}

/// Whether a caption has a `width` of its own, which `auto` side margins
/// share the rest of the table's width around.
fn caption_is_sized(cs: &crate::computed_style::ComputedStyle) -> bool {
    matches!(
        cs.width,
        DimensionValue::Length(_) | DimensionValue::Percent(_) | DimensionValue::Calc { .. }
    )
}

/// A caption's Taffy margins (top, right, bottom, left): its own, resolved
/// against the table's width, plus `outside`, which takes it out of the
/// table's padding (#2350; module docs, *Captions*). With no `basis` (before
/// the first compute) a margin that needs one is seeded: a percentage as
/// zero, a `calc()` as its length, an `auto` as zero. `auto` is zero
/// vertically, and beside an `auto` width (the caption fills the table); beside
/// a `width`, the side margins share what the table's width leaves.
pub(super) fn caption_margins(
    cs: &crate::computed_style::ComputedStyle,
    outside: [f32; 4],
    basis: Option<CaptionBasis>,
) -> [f32; 4] {
    use crate::computed_style::values::LengthPercentageAutoValue as M;
    let resolve_in = |m: M, width: Option<f32>| -> Option<f32> {
        match m {
            M::Auto => None,
            M::Length(v) => Some(v),
            M::Percent(p) => Some(width.map_or(0.0, |w| p * w)),
            M::Calc { px, pct } => Some(px + width.map_or(0.0, |w| pct * w)),
        }
    };
    let (full, side) = (basis.map(|b| b.full), basis.and_then(|b| b.percent));
    let top = resolve_in(cs.margin_top, full).unwrap_or(0.0);
    let bottom = resolve_in(cs.margin_bottom, full).unwrap_or(0.0);
    let (l, r) = (
        resolve_in(cs.margin_left, side),
        resolve_in(cs.margin_right, side),
    );
    let (left, right) = match (l, r, basis) {
        (Some(l), Some(r), _) => (l, r),
        (l, r, Some(b)) if caption_is_sized(cs) => {
            let free = b.table - b.caption;
            match (l, r) {
                (Some(l), None) => (l, free - l),
                (None, Some(r)) => (free - r, r),
                _ => {
                    let half = (free / 2.0).max(0.0);
                    (half, half)
                }
            }
        }
        (l, r, _) => (l.unwrap_or(0.0), r.unwrap_or(0.0)),
    };
    [
        top + outside[0],
        right + outside[1],
        bottom + outside[2],
        left + outside[3],
    ]
}

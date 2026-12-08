//! A column's declared track, from its cells and `<col>`s. See the
//! `table_layout` module docs, *Column widths*.

use super::Track;
use crate::computed_style::values::DimensionValue;
use crate::computed_style::values::TablePart;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// A cell's or column's contribution to its column: `width`, grown to the
/// border box when it declares a content box. A cell's is capped at its
/// `max-width` (#2264; Blink's `CreateCellInlineConstraint`): `width: 300px;
/// max-width: 120px` asks 120 of the column, in either table layout, and
/// with `min-width: 200px` as well, 200.
pub(super) fn declared_track(tree: &NodeTree, id: RawNodeId) -> Track {
    let cs = &tree.nodes[id].computed_style;
    match cs.width {
        DimensionValue::Length(w) => {
            let extra = if cs.box_sizing_border_box {
                0.0
            } else {
                cs.padding_left.to_px()
                    + cs.padding_right.to_px()
                    + cs.border_left_width.to_px()
                    + cs.border_right_width.to_px()
            };
            // `min-width` wins over `max-width`, as everywhere in CSS.
            let w = match (cs.max_width, cs.min_width) {
                (DimensionValue::Length(m), min) if cs.table_part == TablePart::Cell => {
                    let w = w.min(m);
                    match min {
                        DimensionValue::Length(n) => w.max(n),
                        _ => w,
                    }
                }
                _ => w,
            };
            Track::Px(w + extra)
        }
        DimensionValue::Percent(p) => Track::Percent(p),
        _ => Track::Auto,
    }
}

/// Percentage columns adding up past 100% in an automatic-layout table
/// (#2334): each, in column order, gets at most what the earlier ones left of
/// 100%, so a later one can be left with `0%` (Chrome 156: `70%` and `60%`
/// resolve as 70 and 30). A fixed table is left as it is: Blink shares one's
/// width otherwise, which rinch does not model.
pub(super) fn cap_percent_tracks(tracks: &mut [Track]) {
    let mut left = 1.0f32;
    for t in tracks {
        if let Track::Percent(p) = t {
            let q = p.max(0.0).min(left);
            left -= q;
            *p = q;
        }
    }
}

pub(super) fn merge_track(a: Track, b: Track) -> Track {
    match (a, b) {
        (Track::Percent(x), Track::Percent(y)) => Track::Percent(x.max(y)),
        (Track::Percent(x), _) | (_, Track::Percent(x)) => Track::Percent(x),
        (Track::Px(x), Track::Px(y)) => Track::Px(x.max(y)),
        (Track::Px(x), Track::Auto) | (Track::Auto, Track::Px(x)) => Track::Px(x),
        (Track::Auto, Track::Auto) => Track::Auto,
    }
}

//! Where a snap container's areas ask it to rest (css-scroll-snap-1 §6.2).
//!
//! Positions are scroll offsets of the container. An area is measured where
//! it is painted, mapped into the container's own box (so a transform on
//! either is followed), and moved into **content space** by adding the
//! container's offset: `content = local + offset`. In that space an area
//! does not move when the container scrolls, and a snap position is the
//! content coordinate of the area's aligned edge less the snapport's.

use peniko::kurbo::Rect;
use rinch_core::dom::{DomScroll, NodeId};

use crate::RinchDocument;
use crate::computed_style::{DisplayValue, PositionValue, SnapAlign};
use crate::node::{NodeTree, RawNodeId};
use crate::paint::scrollbar::{ScrollbarAxis, scroll_bounds, scrolls_from_right};

/// One place an area offers its container on one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Candidate {
    /// The area's aligned position, clamped into the scroll range.
    pub pos: f64,
    /// For an area larger than the snapport, the offsets at which it covers
    /// the snapport (css-scroll-snap-1 §6.2.1), clamped into the range.
    pub covering: Option<(f64, f64)>,
    /// The element whose area this is.
    pub area: RawNodeId,
    /// `scroll-snap-stop: always`.
    pub stop: bool,
    /// The area's extent on the other axis, in content space.
    pub cross: (f64, f64),
}

/// The snapport on one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Port {
    /// Where the snapport starts in the container's box, less nothing: the
    /// scrollport's start plus `scroll-padding`.
    pub start: f64,
    /// Its length: the scrollport's less `scroll-padding`.
    pub len: f64,
    /// The scroll range on this axis (negative for an `rtl` container's x).
    pub bounds: (f64, f64),
}

impl Port {
    /// How far from where a scroll would end a `proximity` container still
    /// snaps: a third of the snapport (Chrome 159: 66 px of a 200 px one
    /// snaps, 67 does not).
    pub fn proximity(&self) -> f64 {
        self.len / 3.0
    }

    /// Whether `extent` (content space) strictly overlaps this snapport with
    /// the container at `offset`.
    pub fn sees(&self, offset: f64, extent: (f64, f64)) -> bool {
        let start = offset + self.start;
        extent.0 < start + self.len && extent.1 > start
    }
}

/// A snap container's areas on one axis.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AxisGeometry {
    pub port: Port,
    pub candidates: Vec<Candidate>,
}

/// A snap container's geometry: the axes it snaps on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Geometry {
    pub x: Option<AxisGeometry>,
    pub y: Option<AxisGeometry>,
    pub mandatory: bool,
}

impl Geometry {
    pub fn axis(&self, vertical: bool) -> Option<&AxisGeometry> {
        if vertical {
            self.y.as_ref()
        } else {
            self.x.as_ref()
        }
    }
}

/// A box's scroll area, where it is painted (window space): its border box
/// grown by its `scroll-margin` (css-scroll-snap-1 §5.2), both for a scroll
/// into view and for snapping. An inline element's margin grows the union of
/// its fragments; a box's grows its layout box before the transforms apply.
pub fn scroll_area_rect(tree: &NodeTree, target: RawNodeId) -> Rect {
    let border_box = crate::paint::painted_border_box(tree, target, 1.0);
    let Some(node) = tree.get(target) else {
        return border_box;
    };
    let margin = node.computed_style.scroll_margin;
    if margin.is_zero() {
        return border_box;
    }
    let [top, right, bottom, left] = margin.px();
    if node.is_flowed_inline_element() {
        return Rect::new(
            border_box.x0 - left,
            border_box.y0 - top,
            border_box.x1 + right,
            border_box.y1 + bottom,
        );
    }
    let (width, height) = (f64::from(node.layout.width), f64::from(node.layout.height));
    let (x, y, w, h) = crate::paint::rect_from_painted_box(
        tree,
        target,
        1.0,
        (-left, -top, width + left + right, height + top + bottom),
    );
    Rect::new(x, y, x + w, y + h)
}

/// `rect` (window space) in `scroller`'s own box: the bounding box of its
/// corners mapped through the scroller's transforms, `None` where one is not
/// invertible.
pub fn rect_in_box(tree: &NodeTree, scroller: RawNodeId, rect: Rect) -> Option<Rect> {
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (px, py) in [
        (rect.x0, rect.y0),
        (rect.x1, rect.y0),
        (rect.x0, rect.y1),
        (rect.x1, rect.y1),
    ] {
        let (lx, ly) = crate::paint::point_in_painted_box(tree, scroller, 1.0, px, py)?;
        x0 = x0.min(lx);
        y0 = y0.min(ly);
        x1 = x1.max(lx);
        y1 = y1.max(ly);
    }
    Some(Rect::new(x0, y0, x1, y1))
}

/// The elements whose nearest scroll container is `container` and that ask
/// to be snapped to (css-scroll-snap-1 §6.2): the walk does not enter a
/// nested scroll container (which is an area itself, if it asks), a
/// `position: fixed` box, or a box that is not rendered. A `display:
/// contents` element has no box, so it is no area, but its children are
/// walked.
fn areas(tree: &NodeTree, container: RawNodeId) -> Vec<RawNodeId> {
    let mut out = Vec::new();
    let Some(c) = tree.get(container) else {
        return out;
    };
    let mut stack: Vec<RawNodeId> = c.children.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(node) = tree.get(id) else { continue };
        if !node.is_element() {
            continue;
        }
        let style = &node.computed_style;
        if style.display == DisplayValue::None || node.box_position() == PositionValue::Fixed {
            continue;
        }
        let has_box = style.display != DisplayValue::Contents;
        if has_box && !style.scroll_snap_align.is_none() {
            out.push(id);
        }
        if has_box && (node.scrolls_x() || node.scrolls_y()) {
            continue;
        }
        stack.extend(node.children.iter().rev().copied());
    }
    out
}

impl RinchDocument {
    /// The geometry of `container` as it is laid out now, `None` if it is not
    /// a snap container (no `scroll-snap-type`, or not a scroll container).
    pub(crate) fn snap_geometry(&self, container: RawNodeId) -> Option<Geometry> {
        let tree = &self.tree;
        let node = tree.get(container)?;
        let snap = node.computed_style.scroll_snap_type?;
        let (on_x, on_y) = (snap.x && node.scrolls_x(), snap.y && node.scrolls_y());
        if !on_x && !on_y {
            return None;
        }
        let id = NodeId(container);
        let (left, top) = (self.client_left(id), self.client_top(id));
        let (width, height) = (self.client_width(id), self.client_height(id));
        let [pad_top, pad_right, pad_bottom, pad_left] =
            node.computed_style.scroll_padding.resolve(width, height);
        let port_x = Port {
            start: left + pad_left,
            len: (width - pad_left - pad_right).max(0.0),
            bounds: scroll_bounds(tree, container, ScrollbarAxis::Horizontal),
        };
        let port_y = Port {
            start: top + pad_top,
            len: (height - pad_top - pad_bottom).max(0.0),
            bounds: scroll_bounds(tree, container, ScrollbarAxis::Vertical),
        };
        let rtl = scrolls_from_right(tree, container);
        let offset = node.scroll_offset;
        let mut x = on_x.then(|| AxisGeometry {
            port: port_x,
            candidates: Vec::new(),
        });
        let mut y = on_y.then(|| AxisGeometry {
            port: port_y,
            candidates: Vec::new(),
        });
        for area in areas(tree, container) {
            let Some(local) = rect_in_box(tree, container, scroll_area_rect(tree, area)) else {
                continue;
            };
            let content = Rect::new(
                local.x0 + offset.0,
                local.y0 + offset.1,
                local.x1 + offset.0,
                local.y1 + offset.1,
            );
            let style = &tree.nodes[area].computed_style;
            let stop = style.scroll_snap_stop_always;
            if let Some(g) = y.as_mut() {
                let align = style.scroll_snap_align.on(true);
                if let Some(c) = candidate(&g.port, (content.y0, content.y1), align, false) {
                    g.candidates.push(Candidate {
                        area,
                        stop,
                        cross: (content.x0, content.x1),
                        ..c
                    });
                }
            }
            if let Some(g) = x.as_mut() {
                let align = style.scroll_snap_align.on(false);
                if let Some(c) = candidate(&g.port, (content.x0, content.x1), align, rtl) {
                    g.candidates.push(Candidate {
                        area,
                        stop,
                        cross: (content.y0, content.y1),
                        ..c
                    });
                }
            }
        }
        Some(Geometry {
            x,
            y,
            mandatory: snap.strictness == crate::computed_style::SnapStrictness::Mandatory,
        })
    }
}

/// The candidate an area at `extent` (content space) aligned `align` makes on
/// `port`'s axis; `rtl` swaps `start` and `end` (an `rtl` container's x
/// starts at its right edge).
pub(crate) fn candidate(
    port: &Port,
    extent: (f64, f64),
    align: SnapAlign,
    rtl: bool,
) -> Option<Candidate> {
    let (a0, a1) = extent;
    let at_start = a0 - port.start;
    let at_end = a1 - port.start - port.len;
    let pos = match (align, rtl) {
        (SnapAlign::None, _) => return None,
        (SnapAlign::Start, false) | (SnapAlign::End, true) => at_start,
        (SnapAlign::End, false) | (SnapAlign::Start, true) => at_end,
        (SnapAlign::Center, _) => (a0 + a1) / 2.0 - port.start - port.len / 2.0,
    };
    let (min, max) = port.bounds;
    let covering = (a1 - a0 > port.len).then(|| (at_start.clamp(min, max), at_end.clamp(min, max)));
    Some(Candidate {
        pos: pos.clamp(min, max),
        covering,
        area: 0,
        stop: false,
        cross: (0.0, 0.0),
    })
}

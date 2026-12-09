//! Where an image layer's tiles go: the positioning area, the tile size,
//! and the tiles that cover the painting area.

use super::*;

pub(super) fn same_rect(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < 1e-6
        && (a.y0 - b.y0).abs() < 1e-6
        && (a.x1 - b.x1).abs() < 1e-6
        && (a.y1 - b.y1).abs() < 1e-6
}

/// Where an image layer's tiles go: the positioned tile's origin and
/// size, in the same (scaled) space as the border box, and which axes repeat.
pub(in crate::paint) struct LayerGeometry {
    pub origin: (f64, f64),
    pub size: (f64, f64),
    pub repeats_x: bool,
    pub repeats_y: bool,
}

/// `None` when there is nothing to draw (a zero-sized tile). `intrinsic` is
/// the image's size in the border box's space; `None` for a gradient.
pub(in crate::paint) fn layer_geometry(
    cs: &ComputedStyle,
    g: BackgroundLayerGeometry,
    scale: f64,
    rect: Rect,
    intrinsic: Option<(f64, f64)>,
) -> Option<LayerGeometry> {
    let area = positioning_area(cs, g.origin, scale, rect);
    let (aw, ah) = (area.width(), area.height());
    let (tw, th) = tile_size(g.size, scale, aw, ah, intrinsic);
    if !(tw > 0.0 && th > 0.0 && tw.is_finite() && th.is_finite()) {
        return None;
    }
    Some(LayerGeometry {
        origin: (
            area.x0 + resolve_lp(g.position_x, scale, aw - tw),
            area.y0 + resolve_lp(g.position_y, scale, ah - th),
        ),
        size: (tw, th),
        repeats_x: !matches!(g.repeat_x, BackgroundRepeatValue::NoRepeat),
        repeats_y: !matches!(g.repeat_y, BackgroundRepeatValue::NoRepeat),
    })
}

impl LayerGeometry {
    /// The start of the first tile, along one axis, whose far edge is past
    /// `lo` — the tile covering `lo` when the axis repeats.
    fn first_start(origin: f64, size: f64, lo: f64, repeat: bool) -> f64 {
        if repeat {
            origin - ((origin - lo) / size).ceil() * size
        } else {
            origin
        }
    }

    /// The one tile when it alone covers all of `rect`, snapped on an axis
    /// that does not repeat (one that does keeps its fraction, #1151).
    pub(super) fn covering_tile(&self, rect: Rect, snap: DeviceSnap) -> Option<Rect> {
        let (tw, th) = self.size;
        let (rx, ry) = (self.repeats_x, self.repeats_y);
        let x = Self::first_start(self.origin.0, tw, rect.x0, rx);
        let y = Self::first_start(self.origin.1, th, rect.y0, ry);
        let tile = Rect::new(
            snap.x_unless(x, rx),
            snap.y_unless(y, ry),
            snap.x_unless(x + tw, rx),
            snap.y_unless(y + th, ry),
        );
        (tile.x0 <= rect.x0 && tile.y0 <= rect.y0 && tile.x1 >= rect.x1 && tile.y1 >= rect.y1)
            .then_some(tile)
    }

    /// Every tile that touches `visible` (shape space), each edge **snapped to
    /// device pixels** (#468's review, F1/N2): two neighbours share one
    /// whole-pixel edge. Filled as two antialiased rects meeting mid-pixel,
    /// each covered that pixel by half and they composited to 75% — a
    /// page-coloured seam at every tile boundary.
    pub(super) fn tiles(&self, visible: Rect, snap: DeviceSnap) -> Vec<Rect> {
        let (tw, th) = self.size;
        if visible.width() <= 0.0 || visible.height() <= 0.0 {
            return Vec::new();
        }
        let starts = |origin: f64, size: f64, lo: f64, hi: f64, repeat: bool| {
            let first = Self::first_start(origin, size, lo, repeat);
            if !repeat {
                return vec![first];
            }
            let count = ((hi - first) / size).ceil().max(0.0) as usize;
            (0..count)
                .map(|i| first + i as f64 * size)
                .collect::<Vec<_>>()
        };
        let xs = starts(self.origin.0, tw, visible.x0, visible.x1, self.repeats_x);
        let ys = starts(self.origin.1, th, visible.y0, visible.y1, self.repeats_y);
        let mut tiles = Vec::with_capacity(xs.len() * ys.len());
        for &y in &ys {
            for &x in &xs {
                let tile = Rect::new(snap.x(x), snap.y(y), snap.x(x + tw), snap.y(y + th));
                if tile.width() > 0.0
                    && tile.height() > 0.0
                    && tile.x1 > visible.x0
                    && tile.x0 < visible.x1
                    && tile.y1 > visible.y0
                    && tile.y0 < visible.y1
                {
                    tiles.push(tile);
                }
            }
        }
        tiles
    }
}

/// The `background-origin` box. Border widths count only where the side has a
/// style (a `none` border is 0 wide); padding percentages resolve to 0, as in
/// the rest of paint (they need the containing block).
pub(super) fn positioning_area(
    cs: &ComputedStyle,
    origin: BackgroundOriginValue,
    scale: f64,
    rect: Rect,
) -> Rect {
    if matches!(origin, BackgroundOriginValue::BorderBox) {
        return rect;
    }
    let bw = |w: &LengthPercentageValue, s: BorderStyleValue| {
        if matches!(s, BorderStyleValue::None | BorderStyleValue::Hidden) {
            0.0
        } else {
            w.to_px().max(0.0) as f64 * scale
        }
    };
    let mut l = bw(&cs.border_left_width, cs.border_left_style);
    let mut t = bw(&cs.border_top_width, cs.border_top_style);
    let mut r = bw(&cs.border_right_width, cs.border_right_style);
    let mut b = bw(&cs.border_bottom_width, cs.border_bottom_style);
    if matches!(origin, BackgroundOriginValue::ContentBox) {
        l += cs.padding_left.to_px().max(0.0) as f64 * scale;
        t += cs.padding_top.to_px().max(0.0) as f64 * scale;
        r += cs.padding_right.to_px().max(0.0) as f64 * scale;
        b += cs.padding_bottom.to_px().max(0.0) as f64 * scale;
    }
    let x0 = rect.x0 + l;
    let y0 = rect.y0 + t;
    Rect::new(x0, y0, (rect.x1 - r).max(x0), (rect.y1 - b).max(y0))
}

/// css-backgrounds-3 §3.9 for one layer.
pub(super) fn tile_size(
    size: BackgroundSizeValue,
    scale: f64,
    aw: f64,
    ah: f64,
    intrinsic: Option<(f64, f64)>,
) -> (f64, f64) {
    let ratio = intrinsic.and_then(|(w, h)| (w > 0.0 && h > 0.0).then_some(w / h));
    match size {
        BackgroundSizeValue::Cover | BackgroundSizeValue::Contain => match ratio {
            None => (aw, ah),
            Some(r) => {
                let by_width = (aw, aw / r);
                let by_height = (ah * r, ah);
                let cover = matches!(size, BackgroundSizeValue::Cover);
                // `cover` takes the larger of the two fits, `contain` the smaller.
                if (by_width.1 >= ah) == cover {
                    by_width
                } else {
                    by_height
                }
            }
        },
        BackgroundSizeValue::Explicit { width, height } => {
            let w = resolve_lpa(width, scale, aw);
            let h = resolve_lpa(height, scale, ah);
            match (w, h, intrinsic, ratio) {
                (Some(w), Some(h), _, _) => (w, h),
                (Some(w), None, _, Some(r)) => (w, w / r),
                (None, Some(h), _, Some(r)) => (h * r, h),
                (None, None, Some((iw, ih)), _) => (iw, ih),
                // No ratio to keep (a gradient): the auto axis is the area's.
                (w, h, _, _) => (w.unwrap_or(aw), h.unwrap_or(ah)),
            }
        }
    }
}

pub(super) fn resolve_lp(v: LengthPercentageValue, scale: f64, basis: f64) -> f64 {
    match v {
        LengthPercentageValue::Zero => 0.0,
        LengthPercentageValue::Length(px) => px as f64 * scale,
        LengthPercentageValue::Percent(p) => p as f64 * basis,
        LengthPercentageValue::Calc { px, pct } => px as f64 * scale + pct as f64 * basis,
    }
}

pub(super) fn resolve_lpa(v: LengthPercentageAutoValue, scale: f64, basis: f64) -> Option<f64> {
    match v {
        LengthPercentageAutoValue::Auto => None,
        LengthPercentageAutoValue::Length(px) => Some(px as f64 * scale),
        LengthPercentageAutoValue::Percent(p) => Some(p as f64 * basis),
        LengthPercentageAutoValue::Calc { px, pct } => Some(px as f64 * scale + pct as f64 * basis),
    }
}

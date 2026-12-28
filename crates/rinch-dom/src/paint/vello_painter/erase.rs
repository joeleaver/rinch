//! [`Painter::erase`] through the clips open around it (#3927).
//!
//! Vello draws a clip, in every 16px tile its outline crosses, as a layer:
//! the backdrop is set aside, the clip's content is drawn from transparent,
//! and the two are composited when the clip closes (`fine.wgsl`,
//! `CMD_BEGIN_CLIP`/`CMD_END_CLIP`). In a tile the clip covers whole it does
//! nothing, and the content is drawn on the backdrop. So an erase drawn inside
//! a clip reaches what is beneath the clip everywhere but in the tiles along
//! the clip's edges, and there the clipping box's own background stayed, in
//! a band as wide as the partly covered tile.
//!
//! What is beneath a clip can be erased only before the clip opens. While a
//! paint may erase (`viewport_frames::erases_expected`), each clip therefore
//! opens in a scene of its own ([`Beneath`]), and is appended to the scene
//! beneath it when it closes. An erase is drawn where it is, as ever, and also
//! at the end of each scene beneath, in the tiles that clip's outline crosses
//! and in no other: each pixel of each backdrop is erased once.
//!
//! No clip is closed and opened again for it. That composites the clip's
//! content in two halves, which shows along its whole anti-aliased edge
//! (#1866).

use peniko::kurbo::{Affine, BezPath, Rect, Shape};
use peniko::{Brush, Color, Fill};
use vello::Scene;

#[cfg(doc)]
use super::super::painter::Painter;
use super::{
    VELLO_TILE_PX, VelloPainter, fill_into, push_clip_into, push_layer_into, shape_bounds,
    tile_cost,
};
use crate::paint::painter::{BlendMode, PaintShape};

/// One open clip, and the scene it opened on.
pub(super) struct Beneath {
    /// Everything painted before the clip, up to the clip around it.
    scene: Scene,
    /// The clip's index in `VelloPainter::open`.
    at: usize,
    fill: Fill,
    transform: Affine,
    shape: PaintShape,
}

impl VelloPainter {
    /// Set aside the scene beneath a clip about to be pushed, already recorded
    /// in `open`. Nothing on a paint that erases nothing.
    pub(super) fn keep_beneath(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        if !crate::paint::viewport_frames::erases_expected() {
            return;
        }
        if let Some(slicing) = &mut self.slicing {
            slicing.close_inverse(&mut self.scene);
        }
        self.beneath.push(Beneath {
            scene: std::mem::take(&mut self.scene),
            at: self.open.len() - 1,
            fill,
            transform,
            shape: shape.clone(),
        });
    }

    /// Put a closed clip's scene on the one beneath it. Call once the entry
    /// has left `open` and its pop is in the scene.
    pub(super) fn join_beneath(&mut self) {
        if self.beneath.last().is_none_or(|b| b.at != self.open.len()) {
            return;
        }
        if let Some(below) = self.beneath.pop() {
            let clip = std::mem::replace(&mut self.scene, below.scene);
            self.scene.append(&clip, None);
        }
    }

    /// Erase `shape` from what is beneath each open clip, cut to that clip and
    /// the ones inside it, in the tiles its outline crosses. Down to the
    /// innermost layer: a group's erase stops at the group.
    pub(super) fn erase_beneath(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        let group = self.open.iter().rposition(|o| o.layer).map_or(0, |i| i + 1);
        let first = self.beneath.partition_point(|b| b.at < group);
        let erased = self
            .beneath
            .get(first..)
            .unwrap_or_default()
            .iter()
            .fold(shape_bounds(transform, shape), |r, b| {
                r.intersect(shape_bounds(b.transform, &b.shape))
            })
            .intersect(self.tile_target);
        if erased.width() <= 0.0 || erased.height() <= 0.0 {
            return;
        }
        let black = Brush::Solid(Color::BLACK);
        for i in first..self.beneath.len() {
            let Some((outer, rest)) = self.beneath[i..].split_first_mut() else {
                break;
            };
            let tiles = edge_tiles(outer.transform, &outer.shape, erased);
            if tiles.is_empty() {
                continue;
            }
            let mut path = BezPath::new();
            for t in &tiles {
                path.extend(t.path_elements(0.1));
            }
            let mut cost = tile_cost(path.bounding_box(), self.tile_target);
            let scene = &mut outer.scene;
            push_layer_into(
                scene,
                BlendMode::DestinationOut,
                1.0,
                Affine::IDENTITY,
                &PaintShape::BezPath(path),
            );
            push_clip_into(scene, outer.fill, outer.transform, &outer.shape);
            cost += tile_cost(
                shape_bounds(outer.transform, &outer.shape),
                self.tile_target,
            );
            for b in rest.iter() {
                push_clip_into(scene, b.fill, b.transform, &b.shape);
                cost += tile_cost(shape_bounds(b.transform, &b.shape), self.tile_target);
            }
            fill_into(scene, fill, transform, &black, shape);
            for _ in 0..rest.len() + 2 {
                scene.pop_layer();
            }
            self.clip_tiles = self.clip_tiles.saturating_add(cost);
        }
    }
}

/// `r` grown to whole Vello tiles.
fn whole_tiles(r: Rect) -> Rect {
    let near = |v: f64| (v / VELLO_TILE_PX).floor() * VELLO_TILE_PX;
    let far = |v: f64| (v / VELLO_TILE_PX).ceil() * VELLO_TILE_PX;
    Rect::new(near(r.x0), near(r.y0), far(r.x1), far(r.y1))
}

/// Rects of whole tiles, inside `within` grown to tiles, that hold every tile
/// the outline of `shape` under `transform` crosses. For an axis-aligned rect
/// or rounded rect they hold little else; for any other shape, all of
/// `within`. A tile too many costs only an anti-aliased edge erased twice.
fn edge_tiles(transform: Affine, shape: &PaintShape, within: Rect) -> Vec<Rect> {
    let within = whole_tiles(within);
    let [sx, b, c, sy, _, _] = transform.as_coeffs();
    let (rect, radius) = match shape {
        PaintShape::Rect(r) => (*r, 0.0),
        PaintShape::RoundedRect(rr) => {
            let r = rr.radii();
            let r = r
                .top_left
                .max(r.top_right)
                .max(r.bottom_left)
                .max(r.bottom_right);
            (rr.rect(), r * sx.abs().max(sy.abs()))
        }
        _ => return vec![within],
    };
    if b != 0.0 || c != 0.0 {
        return vec![within];
    }
    // A pixel to each side: an edge on a tile's border may count in either.
    let o = transform.transform_rect_bbox(rect).inflate(1.0, 1.0);
    let mut areas = vec![
        Rect::new(o.x0, o.y0, o.x0 + 2.0, o.y1),
        Rect::new(o.x1 - 2.0, o.y0, o.x1, o.y1),
        Rect::new(o.x0, o.y0, o.x1, o.y0 + 2.0),
        Rect::new(o.x0, o.y1 - 2.0, o.x1, o.y1),
    ];
    if radius > 0.0 {
        let r = radius + 2.0;
        for x in [o.x0, o.x1 - r] {
            for y in [o.y0, o.y1 - r] {
                areas.push(Rect::new(x, y, x + r, y + r));
            }
        }
    }
    areas
        .into_iter()
        .map(|a| whole_tiles(a).intersect(within))
        .filter(|a| a.width() > 0.0 && a.height() > 0.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether one of `areas` holds the tile whose corner is `(x, y)`.
    fn holds(areas: &[Rect], x: f64, y: f64) -> bool {
        areas
            .iter()
            .any(|a| a.x0 <= x && a.y0 <= y && a.x1 >= x + 16.0 && a.y1 >= y + 16.0)
    }

    #[test]
    fn the_edge_tiles_of_a_rect_are_its_border_and_not_its_middle() {
        let clip = PaintShape::Rect(Rect::new(265.0, 126.0, 1440.0, 571.0));
        let tiles = edge_tiles(
            Affine::IDENTITY,
            &clip,
            Rect::new(265.0, 126.0, 1440.0, 571.0),
        );
        for (x, y) in [(256.0, 304.0), (800.0, 112.0), (800.0, 560.0)] {
            assert!(holds(&tiles, x, y), "({x}, {y}) in {tiles:?}");
        }
        assert!(!holds(&tiles, 272.0, 304.0), "{tiles:?}");
        assert!(!holds(&tiles, 800.0, 304.0), "{tiles:?}");
        // An edge on a tile's border: the tiles of both sides.
        let clip = PaintShape::Rect(Rect::new(32.0, 32.0, 320.0, 320.0));
        let tiles = edge_tiles(Affine::IDENTITY, &clip, Rect::new(0.0, 0.0, 400.0, 400.0));
        assert!(holds(&tiles, 16.0, 160.0) && holds(&tiles, 32.0, 160.0));
        assert!(holds(&tiles, 304.0, 160.0) && holds(&tiles, 320.0, 160.0));
    }

    #[test]
    fn the_edge_tiles_of_a_rounded_rect_hold_its_corners() {
        let clip = PaintShape::RoundedRect(peniko::kurbo::RoundedRect::new(
            0.0, 0.0, 400.0, 400.0, 60.0,
        ));
        let tiles = edge_tiles(Affine::IDENTITY, &clip, Rect::new(0.0, 0.0, 400.0, 400.0));
        // The arc at 45 degrees passes (17.6, 17.6).
        assert!(holds(&tiles, 16.0, 16.0), "{tiles:?}");
        assert!(!holds(&tiles, 192.0, 192.0), "{tiles:?}");
    }

    #[test]
    fn another_shape_or_a_turn_takes_the_whole_area() {
        let area = Rect::new(10.0, 10.0, 90.0, 90.0);
        let whole = vec![Rect::new(0.0, 0.0, 96.0, 96.0)];
        let rect = PaintShape::Rect(area);
        assert_eq!(edge_tiles(Affine::rotate(0.3), &rect, area), whole);
        let path = PaintShape::BezPath(area.to_path(0.1));
        assert_eq!(edge_tiles(Affine::IDENTITY, &path, area), whole);
    }

    /// A scene is set aside per clip only while the paint may erase, and is
    /// joined again when its clip closes, elided clips between them or not.
    #[test]
    fn a_scene_is_kept_beneath_a_clip_only_when_the_paint_may_erase() {
        use crate::paint::painter::Painter;
        let run = |expected: bool| {
            crate::paint::viewport_frames::expect_erases(expected);
            let mut p = VelloPainter::new();
            let fill = |p: &mut VelloPainter, r: Rect| {
                let color = Color::from_rgb8(9, 9, 9);
                p.fill_color(Fill::NonZero, Affine::IDENTITY, color, &PaintShape::Rect(r));
            };
            fill(&mut p, Rect::new(0.0, 0.0, 400.0, 300.0));
            let mut kept = Vec::new();
            for d in [10.0, 20.0] {
                let clip = PaintShape::Rect(Rect::new(d, d, 300.0, 200.0));
                p.push_clip(Fill::NonZero, Affine::IDENTITY, &clip);
                kept.push(p.beneath.len());
                fill(&mut p, Rect::new(d, d, 400.0, 300.0));
            }
            for _ in 0..2 {
                p.pop_layer();
                kept.push(p.beneath.len());
            }
            fill(&mut p, Rect::new(5.0, 5.0, 8.0, 8.0));
            // Not the path tags: each part says its transform and style again.
            let e = p.scene().encoding();
            let same = (e.path_data.clone(), e.draw_tags.clone(), e.n_open_clips);
            crate::paint::viewport_frames::expect_erases(false);
            (kept, same)
        };
        let (kept, scene) = run(true);
        let (none, plain) = run(false);
        assert_eq!(kept, [1, 2, 1, 0]);
        assert_eq!(none, [0; 4]);
        assert!(scene == plain, "the same draws, whole or in parts");
    }
}

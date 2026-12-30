//! The split-layer painter's bookkeeping (#1865,
//! `docs/design/split-layer-gpu-surfaces.md`, *Painter split*).
//!
//! On a frame the runtime opens for slicing ([`super::vello_painter::VelloPainter::begin_slicing`]),
//! the Vello painter mirrors every open clip and layer. When a GPU surface is
//! reached ([`super::painter::Painter::split_surface`]) and nothing open
//! around it is a group effect, the surface leaves the scene and gets a
//! **region** R (its content box's bounding box, snapped out to whole device
//! pixels, and one pixel further left: Vello's antialiasing reaches a pixel
//! left of a fractional edge) and **above** scenes. From then on every draw is
//! routed by its device bounds (grown a pixel left, for the same reason):
//!
//! - disjoint from every R: the window's scene (**below**) only, unclipped;
//! - inside one R: that surface's above scene only;
//! - across an edge (or bounds unknown): every above scene it meets, and
//!   below inside the **inverse clip** (the window with every R cut out, the
//!   holes wound backwards and filled non-zero — even-odd nested in a clip
//!   drops coverage on lavapipe). The inverse clip is open only around such
//!   draws and closed before any push or pop, so it never wraps anything else
//!   and never splits a layer.
//!
//! Each surface has two above scenes, both in window coordinates (encoded
//! where the window's scene draws them; the renderer keeps R of each):
//! - **`above_in`**, what is painted while every clip and layer open at the
//!   split is still open, **without** those (the compositor applies their
//!   coverage once, to the surface and `above_in` together, as the scene
//!   does; applying it to each separately conflates on an antialiased ring);
//! - **`above_out`**, what is painted after the first of them closes, with
//!   the ones still open replayed when it starts. If one still open is not a
//!   whole-pixel rect clip and a draw lands over R, the slice is tainted
//!   (D5a's repaint): its antialiased ring would need a level of its own.
//!
//! Pushes and pops after the split are mirrored into whichever scene is
//! current, so pops balance everywhere.
use peniko::kurbo::{Affine, BezPath, Rect, Shape};
use peniko::{Color, Fill};
use vello::Scene;

use super::painter::{BlendMode, PaintShape, Refusal, SplitVerdict, SurfaceSplit};

mod geometry;
#[cfg(test)]
mod tests;

pub(crate) use geometry::push_open;
use geometry::*;

use super::vello_painter::{centre_sampling, shape_bounds, tile_cost};

/// A surface the painter left in the scene because its region overlapped an
/// earlier split surface's (D7a). Where it would have been split, so the
/// runtime can tell a later frame that may split it where to repaint
/// (#2511).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockedSplit {
    pub surface_id: usize,
    /// R, as [`SurfaceSlice::region`] would have held it.
    pub region: (u32, u32, u32, u32),
    /// The element's ink in device pixels, as [`SurfaceSlice::ink`].
    pub ink: Rect,
    /// The split surface whose region it overlapped.
    pub by: usize,
}

/// A surface the painter took out of the scene, and what the compositor
/// needs to draw it (`rinch::shell::split_compositor`).
pub struct SurfaceSlice {
    pub surface_id: usize,
    /// R: `(x, y, width, height)` in device pixels, inside the window.
    /// Empty when the surface is wholly off-screen.
    pub region: (u32, u32, u32, u32),
    /// What was painted over the surface while the clips and layers open
    /// around it were still open, without them, in window coordinates (to
    /// be rendered where the window draws it, and R kept). `None` when
    /// nothing was: the common case.
    pub above_in: Option<Scene>,
    /// What was painted over it after they closed, likewise.
    pub above_out: Option<Scene>,
    /// The surface's own coverage: its image rect under its inner radius and
    /// `object-fit` clip.
    pub own: SliceCoverage,
    /// The coverage of the clips open around it.
    pub ancestors: SliceCoverage,
    /// The image-to-device transform the in-scene fill encodes (the fill's
    /// transform times its centre-sampling brush transform).
    pub device_from_image: [f64; 6],
    pub extents: (u32, u32),
    /// Whether the frame's texels are straight alpha.
    pub straight_alpha: bool,
    /// Something painted over the surface reads the backdrop it lands on
    /// (`filter: grayscale`'s saturation layer): the frame must be painted
    /// again with this surface in the scene (D5a).
    pub tainted: bool,
    /// The element's ink in device pixels (`SurfaceSplit::ink`): damage that
    /// meets it repaints the surface, so its region must be repainted whole.
    pub ink: Rect,
    /// Set for a `GameViewport`, the base layer (#1866): the compositor
    /// replaces below with the game inside `clear` rather than drawing the
    /// game over it.
    pub base: Option<BaseSlice>,
}

/// A base layer's slice (#1866): what the game replaces.
pub struct BaseSlice {
    /// The viewport's box under its own radius: where below is replaced.
    /// `own` (the image) lies inside it.
    pub clear: SliceCoverage,
    /// Opaque black under the image inside `clear` (a CPU frame's letterbox).
    pub black_backdrop: bool,
}

/// The surface's coverage of R's pixels.
pub enum SliceCoverage {
    /// All of each pixel inside `[x0, y0, x1, y1]` (device pixels), none
    /// outside: the image rect and every clip on it are whole-pixel rects.
    Rect([u32; 4]),
    /// Vello's coverage: a scene in window coordinates, the clips replayed and
    /// a rect filled white.
    Mask(Box<Scene>),
}

/// A clip or layer open in the scene, mirrored to replay it.
#[derive(Clone)]
pub(crate) enum Open {
    Clip {
        fill: Fill,
        transform: Affine,
        shape: PaintShape,
        /// Written into the window's scene (`below`). `false` for a clip that
        /// cuts nothing there (the painter's elision): kept here so the split
        /// reasons over the same chain, and mirrored into the slices as before,
        /// but the window's scene encodes as an unsliced frame's does.
        below: bool,
    },
    Layer {
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: PaintShape,
    },
    Isolated {
        opacity: f32,
        transform: Affine,
        bounds: PaintShape,
    },
}

pub(crate) struct Slice {
    pub(crate) out: SurfaceSlice,
    /// R as a rect (empty when off-screen).
    pub(crate) r: Rect,
    pub(crate) above_in: Scene,
    pub(crate) above_in_draws: usize,
    /// Started when the first entry open at the split closes.
    pub(crate) above_out: Option<Scene>,
    pub(crate) above_out_draws: usize,
    /// How many of the entries open at the split are still open.
    pub(crate) remaining: usize,
    /// Tiles of the clips and layers in `above_in` and `above_out`
    /// ([`Slicing::kept_tiles`]).
    above_in_tiles: u64,
    above_out_tiles: u64,
}

impl Slice {
    /// The scene a draw or a push lands in now.
    fn current(&mut self) -> &mut Scene {
        match &mut self.above_out {
            Some(out) => out,
            None => &mut self.above_in,
        }
    }

    /// Where this slice's scenes are rendered: R's far corner from the window's
    /// origin (`split_frame::render_slice`, which may round it up to a step of
    /// its shared scratch), nothing for an R that is not rendered at all.
    fn tile_target(&self) -> Rect {
        Rect::new(0.0, 0.0, self.r.x1, self.r.y1)
    }

    /// Mirror `entry` into the scene a push lands in now.
    fn push(&mut self, entry: &Open) {
        let tiles = tile_cost(open_bounds(entry), self.tile_target());
        push_open(self.current(), entry);
        let total = match self.above_out {
            Some(_) => &mut self.above_out_tiles,
            None => &mut self.above_in_tiles,
        };
        *total = total.saturating_add(tiles);
    }
}

pub(crate) struct Slicing {
    pub(crate) window: Rect,
    pub(crate) open: Vec<Open>,
    pub(crate) slices: Vec<Slice>,
    /// Below is inside the inverse clip.
    pub(crate) inverse_open: bool,
    /// The surfaces the runtime refuses this frame: they did not fit the
    /// window's split memory cap (D6).
    pub(crate) refused: Vec<usize>,
    /// The surfaces refused for overlap this frame (D7a).
    pub(crate) blocked: Vec<BlockedSplit>,
    /// Watched nodes' starts against the splits (S4): see
    /// `VelloPainter::node_starts`.
    pub(crate) starts: std::collections::HashMap<crate::node::RawNodeId, usize>,
    /// The target the window's scene is rendered to, which a partial frame
    /// makes smaller than `window` (`VelloPainter::set_tile_target`).
    pub(crate) tile_target: Rect,
    /// Tiles of the inverse clip each time it opened, and of the mask scenes:
    /// see [`Self::kept_tiles`].
    tiles: u64,
    /// Nothing leaves the scene: the frame only asks what a split would
    /// refuse ([`SplitProbe`]).
    pub(crate) probe: bool,
    /// Where a slice was tainted, on a probe ([`SplitProbe::tainted`]).
    pub(crate) tainted_at: Vec<Rect>,
}

/// What a frame that split nothing would have done if it had
/// (`VelloPainter::begin_probe`, #3929).
#[derive(Default)]
pub struct SplitProbe {
    /// The surfaces it would have split. Their above scenes are empty: only
    /// whether there would be one is known.
    pub slices: Vec<SurfaceSlice>,
    /// Where something over one of them reads its backdrop
    /// ([`SurfaceSlice::tainted`]), in device pixels; an empty rect where
    /// that is not known.
    pub tainted: Vec<Rect>,
}

/// Tainted places past this many are kept as one that holds them.
const MAX_TAINTED: usize = 16;

fn note_taint(places: &mut Vec<Rect>, at: Rect) {
    let full = places.len() >= MAX_TAINTED;
    match places.last_mut() {
        Some(last) if full => *last = last.union(at),
        _ => places.push(at),
    }
}

impl Slicing {
    pub(crate) fn new(window: Rect) -> Self {
        Self {
            window,
            open: Vec::new(),
            slices: Vec::new(),
            inverse_open: false,
            refused: Vec::new(),
            blocked: Vec::new(),
            starts: Default::default(),
            tile_target: window,
            tiles: 0,
            probe: false,
            tainted_at: Vec::new(),
        }
    }

    /// What the split path adds to `VelloPainter::clip_tiles`, past the clips
    /// and layers the painter counted into the window's scene: the inverse
    /// clip, each time it opened; the masks; and each slice's above scenes
    /// that will be rendered ([`Self::finish`] drops one nothing was drawn in).
    pub(crate) fn kept_tiles(&self) -> u64 {
        self.slices.iter().fold(self.tiles, |total, s| {
            let above_in = if s.above_in_draws > 0 {
                s.above_in_tiles
            } else {
                0
            };
            let above_out = if s.above_out_draws > 0 {
                s.above_out_tiles
            } else {
                0
            };
            total.saturating_add(above_in).saturating_add(above_out)
        })
    }

    /// The window with every non-empty R cut out, holes wound backwards. The
    /// outer edge lies well outside the window: where a clip's edge runs
    /// through a Vello tile the tile's content goes through the 8-bit blend
    /// stack, and an outer edge on the window's own edge did that to every
    /// tile along it (#1899 review's random sequences: a sidebar's shadow at
    /// the window's bottom, one level off, far from any region).
    fn inverse_path(&self) -> BezPath {
        let mut path = self.window.inflate(64.0, 64.0).to_path(0.1);
        for s in &self.slices {
            let r = s.r;
            if r.is_zero_area() {
                continue;
            }
            path.move_to((r.x0, r.y0));
            path.line_to((r.x0, r.y1));
            path.line_to((r.x1, r.y1));
            path.line_to((r.x1, r.y0));
            path.close_path();
        }
        path
    }

    pub(crate) fn open_inverse(&mut self, below: &mut Scene) {
        if !self.inverse_open {
            let path = self.inverse_path();
            below.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &path);
            self.inverse_open = true;
            // Its bounds are the window's, 64px out; its holes save no tile.
            self.tiles = self
                .tiles
                .saturating_add(tile_cost(path.bounding_box(), self.tile_target));
        }
    }

    pub(crate) fn close_inverse(&mut self, below: &mut Scene) {
        if self.inverse_open {
            below.pop_layer();
            self.inverse_open = false;
        }
    }

    /// Route one draw whose device bounds are `bounds` (`None`: unknown).
    pub(crate) fn draw(
        &mut self,
        below: &mut Scene,
        bounds: Option<Rect>,
        op: &dyn Fn(&mut Scene),
    ) {
        let bounds = bounds.map(spill);
        let probe = self.probe;
        let mut to_below = true;
        let mut across = false;
        for s in &mut self.slices {
            if s.r.is_zero_area() {
                continue;
            }
            let meets = bounds.is_none_or(|b| overlaps(b, s.r));
            if !meets {
                continue;
            }
            if s.above_out.is_some() {
                if self.open[..s.remaining]
                    .iter()
                    .any(|o| !whole_pixel_clip(o))
                {
                    // A ring still open over R: its coverage would be applied
                    // to this draw separately from the surface's.
                    s.out.tainted = true;
                    if probe {
                        let at = bounds.map_or(s.r, |b| b.intersect(s.r));
                        note_taint(&mut self.tainted_at, at);
                    }
                }
                s.above_out_draws += 1;
            } else {
                s.above_in_draws += 1;
            }
            if probe {
                continue;
            }
            op(s.current());
            match bounds {
                Some(b) if contains(s.r, b) => to_below = false,
                _ => across = true,
            }
        }
        if to_below {
            if across {
                self.open_inverse(below);
            } else {
                self.close_inverse(below);
            }
            op(below);
        }
    }

    /// Mirror a push into every above scene and record it.
    pub(crate) fn push(&mut self, below: &mut Scene, entry: Open) {
        self.close_inverse(below);
        if !matches!(entry, Open::Clip { below: false, .. }) {
            push_open(below, &entry);
        }
        if let Open::Layer {
            blend,
            bounds,
            transform,
            ..
        } = &entry
            && !matches!(blend, BlendMode::Normal)
        {
            // A layer that blends with its backdrop over a surface reads a
            // backdrop without the surface in it (D5): unless an isolated
            // layer opened after the split holds it, the frame must be
            // painted in-scene.
            let b = spill(transform.transform_rect_bbox(bounds.bounding_box()));
            for s in &mut self.slices {
                // Opened after the split, or after the last of the entries
                // open at it closed: what `s` is drawn into now.
                let isolated = self.open[s.remaining.min(self.open.len())..]
                    .iter()
                    .any(|o| matches!(o, Open::Isolated { .. }));
                if !isolated && !s.r.is_zero_area() && overlaps(b, s.r) {
                    s.out.tainted = true;
                    if self.probe {
                        note_taint(&mut self.tainted_at, b.intersect(s.r));
                    }
                }
            }
        }
        if !self.probe {
            for s in &mut self.slices {
                s.push(&entry);
            }
        }
        self.open.push(entry);
    }

    pub(crate) fn pop(&mut self, below: &mut Scene) {
        self.close_inverse(below);
        if !matches!(self.open.last(), Some(Open::Clip { below: false, .. })) {
            below.pop_layer();
        }
        let index = self.open.len().saturating_sub(1);
        for s in &mut self.slices {
            if self.probe {
                // As below, with nothing mirrored.
                if index < s.remaining {
                    s.remaining = index;
                    s.above_out.get_or_insert_with(Scene::new);
                }
                continue;
            }
            if index >= s.remaining {
                // Pushed after the split (or after the last close): mirrored.
                s.current().pop_layer();
            } else {
                // An entry open at the split closes: `above_out` starts with
                // the ones still open replayed.
                s.remaining = index;
                match &mut s.above_out {
                    None => {
                        s.above_out = Some(Scene::new());
                        for o in &self.open[..index] {
                            s.push(o);
                        }
                    }
                    // A later one: the top of what was replayed.
                    Some(out) => out.pop_layer(),
                }
            }
        }
        self.open.pop();
    }

    /// Take `split` out of the scene, or say why not. Below's inverse clip is
    /// closed first: it is cut for the regions so far, and a draw after this
    /// split must open one with this region's hole too (#1894 review: a draw
    /// across the second region landed in below inside it).
    pub(crate) fn split(&mut self, below: &mut Scene, split: &SurfaceSplit) -> SplitVerdict {
        self.close_inverse(below);
        if self.refused.contains(&split.surface_id) {
            return SplitVerdict::InScene(Refusal::MemoryCap);
        }
        if self.open.iter().any(|o| match o {
            Open::Clip { .. } => false,
            Open::Layer { blend, opacity, .. } => {
                !matches!(blend, BlendMode::Normal) || *opacity < 1.0
            }
            Open::Isolated { .. } => true,
        }) {
            return SplitVerdict::InScene(Refusal::GroupEffect);
        }
        if !axis_aligned(split.node_transform) || !axis_aligned(split.image_transform) {
            return SplitVerdict::InScene(Refusal::Transform);
        }
        let b = split.node_transform.transform_rect_bbox(split.content);
        // Snapped out to whole pixels, and a pixel further left where an
        // edge in the first column is fractional (the box's, or the fitted
        // frame's), which Vello's antialiasing may spill left of (`spill`).
        let image = split.image_transform.transform_rect_bbox(Rect::new(
            0.0,
            0.0,
            split.extents.0 as f64,
            split.extents.1 as f64,
        ));
        let first = b.x0.floor();
        let fractional_left =
            b.x0 != first || (image.x0 != image.x0.floor() && image.x0 < first + 1.0);
        let left = if fractional_left { first - 1.0 } else { first };
        let snapped = Rect::new(left, b.y0.floor(), b.x1.ceil(), b.y1.ceil());
        let r = snapped.intersect(self.window);
        let r = if r.width() > 0.0 && r.height() > 0.0 {
            r
        } else {
            Rect::ZERO
        };
        if !r.is_zero_area()
            && let Some(by) = self
                .slices
                .iter()
                .find(|s| !s.r.is_zero_area() && overlaps(s.r, r))
        {
            // Read by the desktop window's split paint (#2511); the embed
            // overlay's sliced paint records it too and does not read it.
            let [x0, y0, x1, y1] = rect_u32(r);
            self.blocked.push(BlockedSplit {
                surface_id: split.surface_id,
                region: (x0, y0, x1 - x0, y1 - y0),
                ink: split.ink,
                by: by.out.surface_id,
            });
            return SplitVerdict::InScene(Refusal::Overlap);
        }
        // Slices are encoded where the window's scene draws them, not moved to
        // R's origin: Vello's output for a pixel depends on where the target
        // puts it (an MSAA sample on a curve's edge flips under a translation,
        // 16 levels; #1718's note on partial frames). The renderer draws each
        // into a target covering R and keeps R.
        let image_rect = Rect::new(0.0, 0.0, split.extents.0 as f64, split.extents.1 as f64);

        // The surface's own coverage: its image rect under its own clips.
        let mut own_rect = whole_pixel_rect(split.image_transform, image_rect);
        if split.inner.is_some() {
            own_rect = None;
        }
        if split.clip_to_content {
            own_rect = own_rect.and_then(|c| {
                whole_pixel_rect(split.node_transform, split.content).map(|k| c.intersect(k))
            });
        }
        let own = match own_rect {
            Some(c) => SliceCoverage::Rect(rect_u32(c.intersect(r))),
            None => {
                let mut mask = Scene::new();
                let mut clips = 0;
                if let Some(inner) = &split.inner {
                    super::vello_painter::push_clip_into(
                        &mut mask,
                        Fill::NonZero,
                        split.node_transform,
                        inner,
                    );
                    clips += 1;
                }
                if split.clip_to_content {
                    mask.push_clip_layer(Fill::NonZero, split.node_transform, &split.content);
                    clips += 1;
                }
                mask.fill(
                    Fill::NonZero,
                    split.image_transform,
                    Color::WHITE,
                    None,
                    &image_rect,
                );
                for _ in 0..clips {
                    mask.pop_layer();
                }
                SliceCoverage::Mask(Box::new(mask))
            }
        };

        // The ancestors' coverage: the clips open around it.
        let clips: Vec<&Open> = self
            .open
            .iter()
            .filter(|o| matches!(o, Open::Clip { .. }))
            .collect();
        let mut ancestors_rect = Some(r);
        for c in &clips {
            ancestors_rect =
                ancestors_rect.and_then(|k| whole_pixel_clip_rect(c).map(|w| k.intersect(w)));
        }
        let ancestors = match ancestors_rect {
            Some(c) => SliceCoverage::Rect(rect_u32(c)),
            None => {
                let mut mask = Scene::new();
                for c in &clips {
                    push_open(&mut mask, c);
                }
                mask.fill(Fill::NonZero, Affine::IDENTITY, Color::WHITE, None, &r);
                for _ in 0..clips.len() {
                    mask.pop_layer();
                }
                SliceCoverage::Mask(Box::new(mask))
            }
        };

        // A base layer's clear: its box under its own radius (#1866).
        let base = split.base.as_ref().map(|b| BaseSlice {
            clear: shape_coverage(split.node_transform, &b.clear, r),
            black_backdrop: b.black_backdrop,
        });

        // What the masks above pushed: each is rendered, to the slice's target.
        let slice_target = Rect::new(0.0, 0.0, r.x1, r.y1);
        if matches!(own, SliceCoverage::Mask(_)) {
            let cost = |bounds| tile_cost(bounds, slice_target);
            if let Some(inner) = &split.inner {
                self.tiles = self
                    .tiles
                    .saturating_add(cost(shape_bounds(split.node_transform, inner)));
            }
            if split.clip_to_content {
                self.tiles = self.tiles.saturating_add(cost(b));
            }
        }
        if matches!(ancestors, SliceCoverage::Mask(_)) {
            for c in self.open.iter().filter(|o| matches!(o, Open::Clip { .. })) {
                self.tiles = self
                    .tiles
                    .saturating_add(tile_cost(open_bounds(c), slice_target));
            }
        }

        let t = split.image_transform;
        self.slices.push(Slice {
            out: SurfaceSlice {
                surface_id: split.surface_id,
                region: (
                    r.x0 as u32,
                    r.y0 as u32,
                    r.width() as u32,
                    r.height() as u32,
                ),
                above_in: None,
                above_out: None,
                own,
                ancestors,
                device_from_image: (t * centre_sampling(t, Affine::IDENTITY)).as_coeffs(),
                extents: split.extents,
                straight_alpha: split.straight_alpha,
                ink: split.ink,
                tainted: false,
                base,
            },
            r,
            above_in: Scene::new(),
            above_in_draws: 0,
            above_out: None,
            above_out_draws: 0,
            remaining: self.open.len(),
            above_in_tiles: 0,
            above_out_tiles: 0,
        });
        if self.probe {
            return SplitVerdict::InScene(Refusal::Probed);
        }
        SplitVerdict::Split
    }

    /// Taint every split surface: something of unknown bounds that blends
    /// with its backdrop is painted (an appended scene, the drag ghost).
    pub(crate) fn taint_all(&mut self) {
        for s in &mut self.slices {
            s.out.tainted = true;
        }
        if self.probe && !self.slices.is_empty() {
            note_taint(&mut self.tainted_at, Rect::ZERO);
        }
    }

    /// The frame's slices; below's inverse clip closed.
    pub(crate) fn finish(mut self, below: &mut Scene) -> Vec<SurfaceSlice> {
        self.close_inverse(below);
        self.slices
            .into_iter()
            .map(|s| {
                let mut out = s.out;
                out.above_in = (s.above_in_draws > 0).then_some(s.above_in);
                out.above_out = s.above_out.filter(|_| s.above_out_draws > 0);
                out
            })
            .collect()
    }
}

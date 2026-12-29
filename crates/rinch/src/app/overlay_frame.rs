//! The embed overlay's frame (#3933): the desktop GPU window's
//! (`gpu_frame.rs`), for a renderer whose `GameViewport`s have no game of
//! their own.
//!
//! Both decide what to repaint in [`RinchApp::gpu_frame_kind`]. The overlay
//! differs in what it does with a change over a viewport. The desktop
//! repaints the viewport's whole region, which its presenter may be reading;
//! a HUD over a game that fills the window would then repaint everything for
//! each digit. An overlay's slices are its renderer's alone, so a viewport
//! painted at the same place is **patched**: only the damage is rendered,
//! and copied into the slices already kept.

use peniko::kurbo::Rect;
use rinch_dom::paint::DamageRegion;
use rinch_dom::paint::slicing::{SliceCoverage, SurfaceSlice};
use rinch_dom::perf::{Counter, FullRepaintReason};

use super::RinchApp;
use super::scene_build::GpuFrameKind;
use super::split_seen::{covers, rect_of};
use crate::split_frame::SplitChange;

/// What the overlay path adds to the app's split-layer state.
#[derive(Default)]
pub(super) struct OverlayPaint {
    /// The frame being built is an overlay's.
    pub(super) on: bool,
    /// The last frame painted had something over a viewport that reads its
    /// backdrop (D5a), so its viewports were cleared in the scene. Every
    /// painted frame is a full one until that has gone: which viewports are
    /// split must not depend on what a partial frame happens to reach.
    pub(super) tainted: bool,
    /// The shape of each kept viewport's slice, for those that can be patched.
    pub(super) shapes: std::collections::HashMap<usize, SliceShape>,
}

/// Everything of a slice but what is painted over it. A slice painted again
/// with the same shape differs only inside the frame's damage.
#[derive(Clone, PartialEq)]
pub(super) struct SliceShape {
    region: (u32, u32, u32, u32),
    own: [u32; 4],
    ancestors: [u32; 4],
    clear: [u32; 4],
    black_backdrop: bool,
    device_from_image: [f64; 6],
    extents: (u32, u32),
}

impl SliceShape {
    /// `None` for one with a rendered coverage mask (rounded or clipped off
    /// whole pixels): masks are not compared, so it is always replaced whole.
    fn of(s: &SurfaceSlice) -> Option<Self> {
        let rect = |c: &SliceCoverage| match c {
            SliceCoverage::Rect(r) => Some(*r),
            SliceCoverage::Mask(_) => None,
        };
        let base = s.base.as_ref()?;
        Some(Self {
            region: s.region,
            own: rect(&s.own)?,
            ancestors: rect(&s.ancestors)?,
            clear: rect(&base.clear)?,
            black_backdrop: base.black_backdrop,
            device_from_image: s.device_from_image,
            extents: s.extents,
        })
    }
}

/// `r` in whole device pixels, `(x, y, width, height)`, inside `w` x `h`.
pub(super) fn px_rect(r: Rect, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let x0 = (r.x0.floor().max(0.0) as u32).min(w);
    let y0 = (r.y0.floor().max(0.0) as u32).min(h);
    let x1 = (r.x1.ceil().max(0.0) as u32).min(w);
    let y1 = (r.y1.ceil().max(0.0) as u32).min(h);
    (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

/// Vello's tile, in device pixels.
const TILE: f64 = 16.0;

/// `r` out to whole Vello tiles. Vello keeps what is under a clip or a layer
/// in 16 bits a channel (`pack_backdrop`) in every tile the clip reaches, so
/// one that comes, goes or moves can round pixels past its own edges the other
/// way, by 1/255, up to its tiles' edges. An overlay's damage is made of tiles, so those are painted again too
/// (#3933).
pub(super) fn tile_rect(r: Rect) -> Rect {
    let down = |v: f64| (v / TILE).floor() * TILE;
    let up = |v: f64| (v / TILE).ceil() * TILE;
    Rect::new(down(r.x0), down(r.y0), up(r.x1), up(r.y1))
}

/// `damage` of a `w` x `h` target, each rect a [`tile_rect`] (cut at the
/// target's edge).
pub(super) fn whole_tiles(damage: &DamageRegion, w: u32, h: u32) -> DamageRegion {
    let mut tiles = DamageRegion::with_max_rects(f64::from(w), f64::from(h), damage.max_rects());
    if damage.is_full() {
        tiles.set_full();
    }
    for r in damage.rects() {
        tiles.add(tile_rect(*r));
    }
    tiles
}

fn meets(damage: &DamageRegion, r: &Rect) -> bool {
    damage
        .rects()
        .iter()
        .any(|d| d.x0 < r.x1 && r.x0 < d.x1 && d.y0 < r.y1 && r.y0 < d.y1)
}

impl OverlayPaint {
    fn patches(&self, s: &SurfaceSlice, damage: &DamageRegion) -> bool {
        !covers(damage.rects(), &rect_of(s.region))
            && self
                .shapes
                .get(&s.surface_id)
                .is_some_and(|kept| SliceShape::of(s).as_ref() == Some(kept))
    }
}

impl RinchApp {
    /// The regions a partial overlay frame has to paint whole and did not:
    /// a slice that is new or changed shape, and a kept viewport the damage
    /// meets that the paint did not reach (it is gone, or only the pixel its
    /// region reaches past its box was met).
    pub(super) fn overlay_short_regions(
        &self,
        slices: &[SurfaceSlice],
        damage: &DamageRegion,
    ) -> Vec<(usize, Rect)> {
        let short = |r: &Rect| !r.is_zero_area() && !covers(damage.rects(), r);
        let split = slices
            .iter()
            .map(|s| (s.surface_id, rect_of(s.region)))
            .zip(slices)
            .filter(|((_, r), s)| short(r) && !self.split.overlay.patches(s, damage))
            .map(|(found, _)| found);
        let missed = self
            .split
            .kept
            .iter()
            .filter(|(id, r)| {
                short(r) && meets(damage, r) && !slices.iter().any(|s| s.surface_id == *id)
            })
            .copied();
        split.chain(missed).collect()
    }

    /// The kept viewports a painted overlay frame found gone, and the slices
    /// it patches rather than replaces. Updates the shapes kept.
    pub(super) fn overlay_split_change(
        &mut self,
        slices: &[SurfaceSlice],
        damage: Option<&DamageRegion>,
    ) -> (Vec<usize>, Vec<usize>) {
        let (mut gone, mut patch) = (Vec::new(), Vec::new());
        match damage {
            None => self.split.overlay.shapes.clear(),
            Some(damage) => {
                gone.extend(
                    self.split
                        .kept
                        .iter()
                        .filter(|(id, r)| {
                            meets(damage, r) && !slices.iter().any(|s| s.surface_id == *id)
                        })
                        .map(|(id, _)| *id),
                );
                patch.extend(
                    slices
                        .iter()
                        .filter(|s| self.split.overlay.patches(s, damage))
                        .map(|s| s.surface_id),
                );
            }
        }
        for id in &gone {
            self.split.overlay.shapes.remove(id);
        }
        for s in slices {
            match SliceShape::of(s) {
                Some(shape) => self.split.overlay.shapes.insert(s.surface_id, shape),
                None => self.split.overlay.shapes.remove(&s.surface_id),
            };
        }
        (gone, patch)
    }

    /// The embed overlay's frame (`RinchOverlayRenderer::render`, #3933), and
    /// the change it made to the split viewports, `None` when it painted
    /// nothing. The scene it names is the painter's.
    ///
    /// `surface` is the render target's size in device pixels, which `size`
    /// (logical, in whole pixels) times `scale` can miss by one. `target` is
    /// `None` when the renderer holds the last frame built here, else why it
    /// needs a full one. `refreshed` names the host textures (#2082) whose
    /// content is new: the elements showing them are damage, and when nothing
    /// else changed the scene is rendered again there without being painted.
    pub(crate) fn build_overlay_frame(
        &mut self,
        scale: f64,
        size: (u32, u32),
        surface: (u32, u32),
        target: Option<FullRepaintReason>,
        refreshed: &[String],
    ) -> (GpuFrameKind, Option<SplitChange>) {
        // Another paint of this document (`build_scene`, `build_pixels`) took
        // the damage since the last overlay frame.
        let target = target.or((!self.scene_sliced).then_some(FullRepaintReason::Invalidated));
        let again = if target.is_none() && !refreshed.is_empty() {
            self.refresh_host_textures(scale, surface, refreshed)
        } else {
            None
        };
        if let Some(again) = again {
            #[cfg(software_shell)]
            self.note_gpu_frame();
            self.perf_add(Counter::PaintCachedFrames, 1);
            return (again, None);
        }
        self.split.enabled = true;
        self.split.overlay.on = true;
        let kind = self.gpu_frame_kind(scale, size, surface, target);
        self.split.overlay.on = false;
        (kind, self.split.change.take())
    }

    /// Damage the elements showing the host textures `refreshed`. Returns the
    /// frame when the painter's scene can draw them again as it is, `None`
    /// when the frame is to be built as any other.
    fn refresh_host_textures(
        &mut self,
        scale: f64,
        (w, h): (u32, u32),
        refreshed: &[String],
    ) -> Option<GpuFrameKind> {
        let doc = self.doc.clone()?;
        let pending = self.scene_dirty || {
            let damage = &doc.borrow().tree.damage;
            damage.whole_document_damaged
                || !damage.paint_dirty_nodes.is_empty()
                || !damage.paint_dirty_removed_rects.is_empty()
        };
        if !self.mark_attribute_nodes_paint_dirty_where("data-host-texture", |name, _| {
            refreshed.iter().any(|r| r == name)
        }) {
            return None;
        }
        if !pending && self.scene_is_full {
            let damage = rinch_dom::paint::compute_damage_with_max_rects(
                &doc.borrow().tree,
                scale,
                w as f64,
                h as f64,
                rinch_dom::paint::MAX_DAMAGE_RECTS,
            );
            let damage = whole_tiles(&damage, w, h);
            // Over a viewport the texture is drawn in a slice, whose scene
            // is not kept.
            if !self.split.kept.iter().any(|(_, r)| meets(&damage, r)) {
                doc.borrow_mut().tree.consume_paint_dirty();
                return Some(if damage.is_full() {
                    GpuFrameKind::Full
                } else {
                    GpuFrameKind::partial(&damage, &[], w, h)
                });
            }
        }
        self.request_repaint();
        None
    }
}

//! Building the Vello scene: the full scene for the GPU renderers and embeds,
//! and the desktop GPU renderer's frames with the split-layer state (#1718,
//! #1865).

use super::*;

/// The split-layer paint state of a window (#1865); see [`RinchApp`]'s `split`.
#[cfg(gpu_frames)]
#[derive(Default)]
pub(super) struct SplitPaint {
    pub(super) enabled: bool,
    pub(super) kept: Vec<(usize, peniko::kurbo::Rect)>,
    /// What each kept surface holds, for the memory cap (D6), in the order
    /// the surfaces were split.
    pub(super) costs: Vec<crate::split_frame::SliceCost>,
    /// Each kept surface's element ink (`SurfaceSlice::ink`): damage that
    /// meets it paints the surface, and so splits it, again.
    pub(super) ink: std::collections::HashMap<usize, peniko::kurbo::Rect>,
    /// Where sliced paints last found each surface, split or blocked: the
    /// region a frame that may split one adds before it paints (#2511).
    pub(super) seen: split_seen::SeenSurfaces,
    /// The surfaces the paints left in the scene, and why.
    pub(super) refused: split_seen::RefusedSurfaces,
    /// The frame's paints ask whether its `GameViewport`s could be split
    /// ([`RinchApp::set_base_probe`]), and what they found.
    pub(super) base_probe: bool,
    pub(super) base_reasons: base_reasons::BaseReasons,
    /// Paint passes, for the tests (#1899 review: the fallback must stay a
    /// safety net).
    #[cfg(test)]
    pub(super) passes: u32,
    pub(super) change: Option<crate::split_frame::SplitChange>,
    pub(super) suspended: u32,
    /// The surfaces refused for the memory cap (D6), the window size they
    /// were refused at, and how many frames until they are tried again.
    pub(super) capped: Vec<usize>,
    pub(super) capped_at: (u32, u32),
    pub(super) capped_frames: u32,
    /// The loop guard has logged its error (once per window).
    pub(super) cap_guard_logged: bool,
    /// Frames painted again for the cap, for the tests.
    #[cfg(test)]
    pub(super) cap_repaints: u32,
    /// The embed overlay's share (#3933).
    pub(super) overlay: overlay_frame::OverlayPaint,
    /// The last frame built ([`RinchApp::last_gpu_frame`]).
    pub(super) last_kind: Option<GpuFrameKind>,
}

/// Frames splitting stays off after a slice is tainted (D5a): the frame is
/// painted again with its surfaces in the scene, and the next attempt is this
/// many frames later.
#[cfg(gpu_frames)]
pub(crate) const SPLIT_TAINT_FRAMES: u32 = 120;

/// Frames a surface refused for the memory cap (D6) stays in the scene
/// before it is tried again, unless the window's size or its other split
/// surfaces change first. A retry that still does not fit paints its frame
/// twice, once every this many frames.
#[cfg(gpu_frames)]
pub(super) const SPLIT_CAP_RETRY_FRAMES: u32 = 120;

/// What [`RinchApp::build_gpu_frame`] painted, before it borrows the scene.
#[cfg(gpu_frames)]
#[derive(Clone)]
pub(crate) enum GpuFrameKind {
    Unchanged,
    Full,
    Partial {
        size: (u32, u32),
        rects: Vec<(u32, u32, u32, u32)>,
    },
}

/// What [`RinchApp::build_gpu_frame`] hands the desktop GPU renderer (#1718).
#[cfg(gpu_frames)]
pub enum GpuFrame<'a> {
    /// Nothing on screen changed: the UI texture already holds this frame.
    Unchanged,
    /// The whole surface, as [`RinchApp::build_scene`] encodes it.
    Full(&'a Scene),
    /// Only `rects` changed. `scene` holds what touches them, to be rendered
    /// into a target at least `size` (it reaches from the surface's origin to
    /// the far corner of the damage) whose pixels under each rect replace the
    /// UI texture's.
    Partial {
        scene: &'a Scene,
        size: (u32, u32),
        /// Integer device-pixel rects `(x, y, w, h)` inside the surface.
        rects: Vec<(u32, u32, u32, u32)>,
    },
}

impl RinchApp {
    /// Build the Vello scene from the current document state.
    ///
    /// The scene is painted via the `Painter` trait and a reference to the
    /// underlying `vello::Scene` is returned for the GPU renderer.
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub fn build_scene(&mut self, scale: f64, size: (u32, u32)) -> &Scene {
        self.repaint_scene(scale, size);
        self.painter.scene()
    }

    /// [`Self::build_scene`]'s work: whether it painted, `false` when the
    /// scene was cached.
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub(crate) fn repaint_scene(&mut self, scale: f64, size: (u32, u32)) -> bool {
        use rinch_dom::perf::{Counter, FullRepaintReason};
        #[cfg(software_shell)]
        self.note_gpu_frame();
        if !self.scene_dirty && self.scene_is_full && !self.scene_sliced {
            self.perf_add(Counter::PaintCachedFrames, 1);
            return false;
        }

        let paint_start = Instant::now();
        self.painter.reset();
        self.painter.set_tile_target(peniko::kurbo::Rect::new(
            0.0,
            0.0,
            (size.0 as f64 * scale).round(),
            (size.1 as f64 * scale).round(),
        ));
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            let d = &mut *d;
            // No dirty region here, but the lists still have to be consumed:
            // they only ever grew on a GPU build, and `prev_layout` must be
            // advanced by the paint that draws the new boxes
            // (`NodeTree::consume_paint_dirty`).
            d.tree.consume_paint_dirty();
            rinch_dom::paint::paint_document(
                &d.tree,
                &mut self.painter,
                scale,
                (size.0 as f32, size.1 as f32),
                &mut d.font_cx,
                &mut d.layout_cx,
            );
            // Drop the shaped lines of text paint stopped drawing
            // (`rinch_dom::text_residency`).
            d.settle_text_residency();
        }

        // Render drag-and-drop snapshot overlay (if not suppressed by drop target)
        if let Some(ref drag) = self.active_dnd {
            if rinch_core::events::is_drag_ghost_visible() {
                use peniko::kurbo::Affine;
                // Logical anchor/cursor, device-pixel snapshot — see
                // `ActiveDrag::ghost_translate` (#299).
                let (tx, ty) = drag.ghost_translate(scale);
                self.painter
                    .append_scene(&drag.snapshot, Affine::translate((tx, ty)));
            }
        }

        // Paint inspect mode highlight overlay
        if let Some((x, y, w, h)) = self.inspect_highlight {
            Self::paint_inspect_overlay(&mut self.painter, scale, x, y, w, h);
        }
        // The `title` tooltip (#1646), over everything else.
        Self::paint_title_tooltip(self.title_tooltip.shown.as_ref(), &mut self.painter, scale);
        let _ = rinch_dom::paint::take_base_refused();

        // This path has no dirty region: every painted frame re-encodes the
        // whole scene (the desktop window uses `build_gpu_frame`, #1718).
        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            let perf = &d.tree.perf;
            let surface_px =
                ((size.0 as f64 * scale).round() * (size.1 as f64 * scale).round()) as u64;
            perf.bump(Counter::PaintFrames);
            perf.full_repaint(FullRepaintReason::Gpu);
            perf.add(Counter::RepaintedPx, surface_px);
            perf.add(Counter::SurfacePx, surface_px);
            perf.add(Counter::VelloClipTiles, self.painter.clip_tiles());
            self.painter.take_glyph_stats().add_to(perf);
            perf.add_elapsed(Counter::TimePaintNs, paint_start);
        }

        self.scene_dirty = false;
        self.scene_is_full = true;
        self.scene_sliced = false;
        self.repaint_unattributed = false;
        // This frame consumed the dirty lists, so the software pixmap — if a
        // window ever presents with software again after presenting with the
        // GPU (a `show_window` re-creation can switch) — no longer has a
        // region that would bring it up to date. Its next frame is a full one.
        #[cfg(software_shell)]
        {
            self.has_previous_frame = false;
        }
        self.note_frame();
        true
    }

    /// Paint the frame's scene: the document (under `rects`, a partial
    /// frame's damage, when given), then the drag ghost, the inspect
    /// highlight and the `title` tooltip. With `slicing` (the window rect),
    /// GPU surfaces may be split out (#1865); their slices are returned.
    #[cfg(gpu_frames)]
    pub(super) fn paint_frame_scene(
        &mut self,
        scale: f64,
        size: (u32, u32),
        rects: Option<&[peniko::kurbo::Rect]>,
        ghost_now: Option<peniko::kurbo::Rect>,
        slicing: Option<peniko::kurbo::Rect>,
    ) -> Vec<rinch_dom::paint::slicing::SurfaceSlice> {
        #[cfg(test)]
        {
            self.split.passes += 1;
        }
        self.painter.reset();
        if let Some(window) = slicing {
            self.painter.begin_slicing(window);
            self.painter.refuse_split(&self.split.capped);
        } else if self.split.base_probe {
            self.painter.begin_probe(self.split_window(scale, size));
        }
        // The target a partial frame is rendered to reaches the damage's far
        // corner (`build_gpu_frame_split`); `S4` can shrink it after this paint.
        let (w, h) = (
            (size.0 as f64 * scale).round(),
            (size.1 as f64 * scale).round(),
        );
        let far = |edge: fn(&peniko::kurbo::Rect) -> f64, whole: f64| {
            rects.map_or(whole, |rects| {
                rects.iter().map(edge).fold(0.0, f64::max).ceil().min(whole)
            })
        };
        self.painter.set_tile_target(peniko::kurbo::Rect::new(
            0.0,
            0.0,
            far(|r| r.x1, w),
            far(|r| r.y1, h),
        ));
        if let Some(rects) = rects {
            rinch_dom::paint::set_dirty_rects(Some(rects));
        }
        // The overlay's viewports are split with no game of their own (#1866),
        // or cleared in the scene when nothing is split.
        rinch_dom::paint::set_bases_without_game(self.split.overlay.on && slicing.is_some());
        rinch_dom::paint::set_whole_rasters(self.split.overlay.on);
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            let d = &mut *d;
            rinch_dom::paint::paint_document(
                &d.tree,
                &mut self.painter,
                scale,
                (size.0 as f32, size.1 as f32),
                &mut d.font_cx,
                &mut d.layout_cx,
            );
            // Drop the shaped lines of text paint stopped drawing
            // (`rinch_dom::text_residency`).
            d.settle_text_residency();
        }
        rinch_dom::paint::set_dirty_region(None);
        if self.split.overlay.on {
            rinch_dom::paint::set_bases_without_game(false);
            rinch_dom::paint::set_whole_rasters(false);
            let _ = rinch_dom::paint::take_base_refused();
        }
        if let (Some(drag), Some(_)) = (&self.active_dnd, ghost_now) {
            use peniko::kurbo::Affine;
            let (tx, ty) = drag.ghost_translate(scale);
            // Routed like any draw, so a ghost over a split surface is over it.
            self.painter
                .append_scene(&drag.snapshot, Affine::translate((tx, ty)));
        }
        if let Some((x, y, w_r, h_r)) = self.inspect_highlight {
            Self::paint_inspect_overlay(&mut self.painter, scale, x, y, w_r, h_r);
        }
        Self::paint_title_tooltip(self.title_tooltip.shown.as_ref(), &mut self.painter, scale);
        let slices = self.painter.take_slices();
        if slicing.is_none() && self.split.base_probe {
            let window = self.split_window(scale, size);
            self.split.base_reasons.note_pass(
                rects,
                window,
                &rinch_dom::paint::take_base_refusals(),
                &self.painter.take_probe(),
                crate::split_frame::split_memory_cap(self.frame_pixel_size(scale, size)),
            );
        }
        self.split.refused.note_pass(
            rects,
            peniko::kurbo::Rect::new(0.0, 0.0, w, h),
            &slices,
            self.painter.refused_splits(),
        );
        if slicing.is_some() {
            self.split.seen.note_pass(
                rects,
                &slices,
                self.painter.blocked_splits(),
                &self.split.capped,
            );
        }
        slices
    }

    /// The render target of a frame, in device pixels: what a split is cut to.
    #[cfg(gpu_frames)]
    fn split_window(&self, scale: f64, size: (u32, u32)) -> peniko::kurbo::Rect {
        let (w, h) = self.frame_pixel_size(scale, size);
        peniko::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64)
    }

    /// Whether the frame built last refused to split a `GameViewport` that
    /// shows in the window.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub(crate) fn take_base_split_refused(&self, scale: f64, size: (u32, u32)) -> bool {
        let window = self.split_window(scale, size);
        rinch_dom::paint::take_base_refusals()
            .iter()
            .any(|r| base_reasons::refuses(r, window))
    }

    /// Why the last paint that reached surface `id` left it in the scene;
    /// `None` when it was split, or not drawn.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_refusal(&self, id: usize) -> Option<rinch_dom::paint::painter::Refusal> {
        self.split.refused.why(id)
    }

    /// How many frames were painted again for the split memory cap (D6).
    #[cfg(all(test, feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_cap_repaints(&self) -> u32 {
        self.split.cap_repaints
    }

    /// Paint passes so far (#1865: a frame paints once, again for a taint,
    /// and again only as the safety net for a region its damage missed).
    #[cfg(all(test, feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_paint_passes(&self) -> u32 {
        self.split.passes
    }

    /// Whether the last painted frame tainted (splitting suspended for the
    /// full count from it).
    #[cfg(all(test, feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_tainted_this_frame(&self) -> bool {
        self.split.suspended == SPLIT_TAINT_FRAMES
    }

    /// Whether this frame may split GPU surfaces out of the scene (#1865):
    /// the runtime's call, made before each [`Self::build_gpu_frame`].
    #[cfg(gpu_frames)]
    pub fn set_split_enabled(&mut self, enabled: bool) {
        if enabled != self.split.enabled {
            self.split.enabled = enabled;
            if !enabled && !self.split.kept.is_empty() {
                // Repainted in full next frame, the surfaces in the scene.
                self.scene_dirty = true;
            }
        }
    }

    /// While `on`, this window's `GameViewport`s are layers under the UI, and
    /// each paint asks whether they could be split again
    /// ([`Self::base_split_blocked`]). What suspended a split for some frames
    /// is asked then too, and ends (#3929).
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub(crate) fn set_base_probe(&mut self, on: bool) {
        self.split.base_probe = on;
        if on {
            self.split.suspended = 0;
            self.split.capped.clear();
        } else {
            self.split.base_reasons = Default::default();
        }
    }

    /// Why the paints under [`Self::set_base_probe`] found that a
    /// `GameViewport` cannot be split now; `None` when it could.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub(crate) fn base_split_blocked(&self) -> Option<&'static str> {
        self.split.base_reasons.standing()
    }

    /// Whether only a full paint can tell if [`Self::base_split_blocked`] is
    /// still so.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub(crate) fn base_split_in_doubt(&self) -> bool {
        self.split.base_reasons.in_doubt()
    }

    /// The next frame's `GameViewport`s with a game are others than the last
    /// one's (`other`), or their frames have another size.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub(crate) fn base_games_changed(&mut self, other: bool) {
        self.split.base_reasons.games_changed(other);
    }

    /// The desktop GPU renderer's frame (#1718): like [`Self::build_scene`],
    /// but limited to the frame's damage when the renderer's UI texture still
    /// holds the previous frame, as the software path is.
    ///
    /// `target` is `None` when the UI texture holds the frame this app last
    /// built, or why it does not (it was never rendered, it was resized, or
    /// it was rendered over another base colour), which makes the frame a
    /// full one. A partial frame encodes only the subtrees its damage reaches
    /// and is rendered into a target the size of the damage's bounds; the
    /// renderer copies each damage rect from it into the UI texture. A frame
    /// whose damage names nothing renders nothing.
    #[cfg(gpu_frames)]
    pub fn build_gpu_frame(
        &mut self,
        scale: f64,
        size: (u32, u32),
        target: Option<rinch_dom::perf::FullRepaintReason>,
    ) -> GpuFrame<'_> {
        self.build_gpu_frame_split(scale, size, target).0
    }

    /// [`Self::build_gpu_frame`], and the change it made to the split
    /// surfaces (#1865) for the renderer to apply before presenting it.
    #[cfg(gpu_frames)]
    pub fn build_gpu_frame_split(
        &mut self,
        scale: f64,
        size: (u32, u32),
        target: Option<rinch_dom::perf::FullRepaintReason>,
    ) -> (GpuFrame<'_>, Option<crate::split_frame::SplitChange>) {
        // The surface's own size (#2786): the product can be a pixel short of
        // it, and damage cut there leaves the last column or row stale.
        let surface = self.frame_pixel_size(scale, size);
        let kind = self.gpu_frame_kind(scale, size, surface, target);
        self.note_frame();
        let change = self.split.change.take();
        self.split.last_kind = Some(kind.clone());
        (kind.frame(self.painter.scene()), change)
    }

    /// The frame the last [`Self::build_gpu_frame_split`] built, again: the
    /// runtime builds a frame twice when a `GameViewport` base split is
    /// refused (#1866), and presents the second.
    #[cfg(gpu_frames)]
    pub fn last_gpu_frame(&mut self) -> GpuFrame<'_> {
        let kind = self.split.last_kind.take();
        kind.unwrap_or(GpuFrameKind::Unchanged)
            .frame(self.painter.scene())
    }
}

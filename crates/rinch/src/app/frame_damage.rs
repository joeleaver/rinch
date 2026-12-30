//! What a frame repaints: the damage both renderers share, the drag ghost's
//! overlay, and the requests that mark the scene dirty.

use super::*;

/// What [`RinchApp::frame_damage`] decided a frame repaints.
#[cfg(damage_frames)]
pub(super) struct FrameDamage {
    /// Why it repaints in full, or `None` for a frame limited to `damage`.
    pub(super) full: Option<rinch_dom::perf::FullRepaintReason>,
    /// The device-pixel rects it repaints, when `full` is `None`.
    pub(super) damage: rinch_dom::paint::DamageRegion,
    pub(super) ghost_now: Option<peniko::kurbo::Rect>,
    pub(super) inspect_now: Option<peniko::kurbo::Rect>,
    pub(super) tooltip_now: Option<peniko::kurbo::Rect>,
    /// Each change's rects with the node that paints them (#1865 S4), when
    /// asked for and the frame is partial; `None` otherwise, or when a change
    /// was not attributed to any rect (`repaint_unattributed`).
    #[cfg_attr(not(gpu_frames), allow(dead_code))]
    pub(super) by_node: Option<Vec<rinch_dom::paint::NodeDamage>>,
}

impl RinchApp {
    /// The size in device pixels of the frame a paint at `scale` and the
    /// logical `size` draws, on either renderer (#2786): the window's surface's
    /// ([`Self::set_surface_size`]) when `size` is that surface's logical
    /// size, as every shell takes it; else (no surface, or a caller painting
    /// at another size: a window prepared hidden, a test) `size` times
    /// `scale`, rounded. Not that product alone: at a fractional scale it
    /// can be a pixel off the surface (571 × 1.75 rounds to 999 for a
    /// 1000-pixel surface), which left the surface's last column unpainted
    /// or the buffer stretched by the compositor. The GPU renderer is
    /// configured at the surface's size too.
    #[cfg(damage_frames)]
    pub(super) fn frame_pixel_size(&self, scale: f64, size: (u32, u32)) -> (u32, u32) {
        match self.surface_size {
            Some(surface) if rinch_platform::to_logical(surface, scale) == size => surface,
            _ => (
                (size.0 as f64 * scale).round() as u32,
                (size.1 as f64 * scale).round() as u32,
            ),
        }
    }

    /// What this frame repaints, decided once for both renderers: the
    /// reason it repaints in full (`fresh` — a first frame or a resize the
    /// caller saw — wins, then an invalidation recorded before the paint,
    /// then a target holding no previous frame, then a whole-document
    /// restyle), or else the damage the document and the overlays name.
    /// Consumes the paint-dirty lists, so their nodes' pixels are recorded
    /// where this frame draws them.
    #[cfg(damage_frames)]
    pub(super) fn frame_damage(
        &mut self,
        scale: f64,
        w: u32,
        h: u32,
        fresh: Option<rinch_dom::perf::FullRepaintReason>,
        has_previous: bool,
        attribute: bool,
    ) -> FrameDamage {
        use rinch_dom::perf::FullRepaintReason;
        // The overlays paint straight into the framebuffer after the
        // document, so no DOM node owns their pixels: their rects in the
        // frame on screen and in this one are added by hand. Both rects,
        // always, while an overlay is up — the ghost and the highlight are
        // translucent, so the pixels under them have to be repainted before
        // they are drawn again, even when they did not move (#173).
        let ghost_now = self.active_dnd.as_ref().and_then(|drag| {
            if !rinch_core::events::is_drag_ghost_visible() {
                return None;
            }
            let (tx, ty) = drag.ghost_translate(scale);
            // A GPU frame draws the scene and no pixmap, painted or not.
            #[cfg(software_shell)]
            let pixmap = match (self.presents_gpu_frames, drag.snapshot_software.painted()) {
                (true, _) => None,
                (false, ghost) => Some(ghost.map_or(peniko::kurbo::Rect::ZERO, |g| g.rect())),
            };
            #[cfg(not(software_shell))]
            let pixmap = None;
            Self::ghost_overlay_rect(tx, ty, pixmap, drag.snapshot_bounds, w, h)
        });
        let inspect_now = self
            .inspect_highlight
            .and_then(|hl| Self::inspect_overlay_rect(scale, hl, w, h));
        // The `title` tooltip's rect (#1646), the same way: drawn after
        // the document, so its old and new rects are named by hand.
        let tooltip_now = self
            .title_tooltip
            .shown
            .as_ref()
            .and_then(|t| t.tip.device_rect(scale, t.origin, w, h));

        // Why this frame repaints in full, if it does. The first reason
        // recorded before this paint wins over anything decided here.
        let invalidated = self.full_repaint_reason.take();
        let unattributed = std::mem::take(&mut self.repaint_unattributed);
        let whole_document = self
            .doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().tree.damage.whole_document_damaged);
        // A software frame paints each rect in a pass of its own, so it keeps
        // more of them apart than the GPU's one render does (#3312).
        #[cfg(software_shell)]
        let max_rects = if self.presents_gpu_frames {
            rinch_dom::paint::MAX_DAMAGE_RECTS
        } else {
            rinch_dom::paint::MAX_SOFTWARE_DAMAGE_RECTS
        };
        #[cfg(not(software_shell))]
        let max_rects = rinch_dom::paint::MAX_DAMAGE_RECTS;
        let mut damage =
            rinch_dom::paint::DamageRegion::with_max_rects(w as f64, h as f64, max_rects);
        let mut by_node = None;
        let full = if let Some(reason) = fresh {
            Some(reason)
        } else if let Some(reason) = invalidated {
            Some(reason)
        } else if !has_previous {
            Some(FullRepaintReason::Invalidated)
        } else if whole_document {
            Some(FullRepaintReason::Restyle)
        } else {
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                if attribute && !unattributed {
                    // Attributed damage is the GPU renderer's, at its cap.
                    debug_assert_eq!(max_rects, rinch_dom::paint::MAX_DAMAGE_RECTS);
                    let (region, nodes) = rinch_dom::paint::compute_damage_attributed(
                        &d.tree, scale, w as f64, h as f64,
                    );
                    damage = region;
                    by_node = Some(nodes);
                } else {
                    damage = rinch_dom::paint::compute_damage_with_max_rects(
                        &d.tree, scale, w as f64, h as f64, max_rects,
                    );
                }
            }
            for r in [
                self.last_ghost_rect,
                ghost_now,
                self.last_inspect_rect,
                inspect_now,
                self.title_tooltip.last_rect,
                tooltip_now,
            ]
            .into_iter()
            .flatten()
            {
                damage.add(r);
            }
            if damage.is_full() {
                Some(FullRepaintReason::RegionTooLarge)
            } else if damage.is_empty() && unattributed {
                // Something marked the scene dirty without saying what it
                // changed, and nothing else named any damage: which pixels
                // moved is unknown, so all of them are repainted.
                Some(FullRepaintReason::Unattributed)
            } else {
                None
            }
        };

        // Drain paint_dirty_nodes now that the damage is known, and record
        // that their pixels are where their boxes now are.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.consume_paint_dirty();
        }
        FrameDamage {
            full,
            damage,
            ghost_now,
            inspect_now,
            tooltip_now,
            by_node: by_node.filter(|_| full.is_none()),
        }
    }

    /// The framebuffer rect the drag ghost can touch at translate `(tx, ty)`,
    /// clipped to the surface: `None` when it lands entirely off-screen.
    ///
    /// Device (physical) pixels, the space `compute_dirty_region` returns and
    /// `clear_rect_*` takes. The rect holds what the frame's painter writes:
    ///
    /// - Vello appends the snapshot's scene at the fractional translate, so
    ///   an edge at `x + 0.4` antialiases into the pixel past the box, and the
    ///   scene holds whatever the subtree paints past its box (an outline, a
    ///   shadow): `bounds` (`ActiveDrag::snapshot_bounds`);
    /// - a software frame (`pixmap` is `Some`) also blits the pixmap, whose
    ///   extent around the snapshot's origin is `pixmap`
    ///   (`SoftwareGhost::rect`), at the translate truncated to whole pixels.
    ///   An empty pixmap (none could be had) draws nothing: `None`. A GPU
    ///   frame (`pixmap` is `None`) draws the scene whatever became of the
    ///   pixmap, which it never blits (#3065).
    ///
    /// Both are rounded out to whole pixels. A rect cut to the truncated
    /// translate left a column of the ghost's right edge and a row of its
    /// bottom edge on screen at every place it moved from.
    #[cfg(damage_frames)]
    pub(super) fn ghost_overlay_rect(
        tx: f64,
        ty: f64,
        pixmap: Option<peniko::kurbo::Rect>,
        bounds: peniko::kurbo::Rect,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<peniko::kurbo::Rect> {
        use peniko::kurbo::{Rect, Vec2};
        let surface = Rect::new(0.0, 0.0, dst_w as f64, dst_h as f64);
        let scene = bounds + Vec2::new(tx, ty);
        let drawn = match pixmap {
            Some(pixmap) if pixmap.is_zero_area() => return None,
            Some(pixmap) => scene.union(pixmap + Vec2::new(tx.trunc(), ty.trunc())),
            None => scene,
        };
        let r = drawn.expand().intersect(surface);
        if r.width() <= 0.0 || r.height() <= 0.0 {
            return None;
        }
        Some(r)
    }

    /// Blit premultiplied RGBA source pixels onto a destination buffer with
    /// alpha compositing (source-over). `dx`/`dy` can be negative for partially
    /// off-screen overlays.
    #[cfg(software_shell)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn blit_drag_overlay(
        dst: &mut [u8],
        dst_w: u32,
        dst_h: u32,
        src: &[u8],
        src_w: u32,
        src_h: u32,
        dx: i32,
        dy: i32,
    ) {
        let dst_w = dst_w as i32;
        let dst_h = dst_h as i32;
        let src_w_i = src_w as i32;
        let src_h_i = src_h as i32;

        // Compute visible rectangle in source coordinates
        let sx0 = 0i32.max(-dx);
        let sy0 = 0i32.max(-dy);
        let sx1 = src_w_i.min(dst_w - dx);
        let sy1 = src_h_i.min(dst_h - dy);
        if sx0 >= sx1 || sy0 >= sy1 {
            return;
        }

        for sy in sy0..sy1 {
            let dest_y = (sy + dy) as u32;
            let src_row = (sy as u32 * src_w * 4) as usize;
            let dst_row = (dest_y * dst_w as u32 * 4) as usize;
            for sx in sx0..sx1 {
                let si = src_row + (sx as usize) * 4;
                let di = dst_row + ((sx + dx) as usize) * 4;
                let sa = src[si + 3] as u32;
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                } else {
                    // Source-over compositing (premultiplied alpha)
                    let inv_a = 255 - sa;
                    dst[di] = (src[si] as u32 + (dst[di] as u32 * inv_a + 127) / 255) as u8;
                    dst[di + 1] =
                        (src[si + 1] as u32 + (dst[di + 1] as u32 * inv_a + 127) / 255) as u8;
                    dst[di + 2] =
                        (src[si + 2] as u32 + (dst[di + 2] as u32 * inv_a + 127) / 255) as u8;
                    dst[di + 3] = (sa + (dst[di + 3] as u32 * inv_a + 127) / 255) as u8;
                }
            }
        }
    }

    /// Mark the scene as needing a repaint on the next frame, **without
    /// saying what changed**.
    ///
    /// The software renderer repaints only what the frame's damage names —
    /// the paint-dirty nodes and the overlays' rects — and a frame that names
    /// nothing keeps the pixels on screen. A caller of this method changed
    /// something none of those see (pixels drawn from outside the document), so
    /// if nothing else is damaged the next frame repaints in full and counts
    /// `repaint_full_unattributed`. A change the document already knows about —
    /// any `DomDocument` write, or a node pushed with
    /// `NodeTree::mark_paint_dirty` — needs only [`Self::request_repaint`].
    pub fn mark_scene_dirty(&mut self) {
        self.scene_dirty = true;
        self.repaint_unattributed = true;
    }

    /// Schedule a paint whose damage is already named: paint-dirty nodes, a
    /// removal's recorded rects, or an overlay rect `build_pixels` tracks
    /// itself (the drag ghost, the inspect highlight). An empty damage then
    /// means nothing on screen changed, and the frame keeps its pixels.
    pub fn request_repaint(&mut self) {
        self.scene_dirty = true;
    }

    /// Throw the previous frame away, whichever renderer it is for, so the
    /// next frame repaints in full, and remember `reason` for the `repaint_full_*`
    /// counter. The first reason recorded before a paint wins.
    #[cfg(damage_frames)]
    pub(crate) fn invalidate_previous_frame(&mut self, reason: rinch_dom::perf::FullRepaintReason) {
        #[cfg(software_shell)]
        {
            self.has_previous_frame = false;
        }
        self.full_repaint_reason.get_or_insert(reason);
    }
}

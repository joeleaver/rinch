//! The software frame: [`RinchApp::build_pixels`] paints the document with
//! the tiny-skia painter, in full or only where it changed (one pass per
//! damage rect, #3312), and records which pixels each frame changed for the
//! present ([`PixelsLog`](super::pixels_log::PixelsLog)).

use std::time::Instant;

use rinch_dom::paint::painter::Painter;
use rinch_dom::paint::skia_painter::TinySkiaPainter;

use super::pixels_log::{PixelRect, PixelsChange};
use super::{FrameDamage, RinchApp};

impl RinchApp {
    /// The pixels the software painter holds and their size: the last frame
    /// [`Self::build_pixels`] built, RGBA8 with premultiplied alpha, read
    /// without painting. `None` before the first. For `rinch::testing`'s
    /// [`TestApp::frame`](crate::testing::TestApp::frame) (#3200).
    #[cfg(feature = "testing")]
    pub(crate) fn software_pixels(&self) -> Option<(&[u8], u32, u32)> {
        let painter = self.skia_painter.as_ref()?;
        Some((painter.pixels(), painter.width(), painter.height()))
    }

    /// Build pixels via TinySkiaPainter for software rendering.
    ///
    /// Surface pixels are painted inline during paint traversal (like `<img>`),
    /// set via `rinch_dom::paint::set_surface_pixels()` before calling this.
    ///
    /// Uses dirty region caching: when only a few nodes changed, clears and
    /// repaints only the affected rectangular area, preserving unchanged pixels.
    ///
    /// Returns (pixels, width, height) in RGBA8 format. The painter is lazily
    /// created on first call and resized as needed.
    ///
    /// The buffer is the size of the window's surface, the size
    /// [`window_physical_size`](crate::window::window_physical_size) answers,
    /// whenever the shell gave one and `size` is its logical size (#2786; see
    /// `software_buffer_size`). The document is still laid out and painted at
    /// `size`. When the surface is wider or taller than `size` times `scale`
    /// (a 1000-pixel surface at 1.75 is laid out 571 wide, which is 999.25
    /// device pixels), the device pixels past the document show its edge (see
    /// `cover_surface_edges`).
    pub fn build_pixels(
        &mut self,
        scale: f64,
        size: (u32, u32),
        transparent: bool,
    ) -> (&[u8], u32, u32) {
        let (w, h) = self.software_buffer_size(scale, size);
        self.presents_gpu_frames = false;
        // A drag that started while the GPU presented owes its ghost (#3065).
        if let (Some(drag), Some(doc)) = (&mut self.active_dnd, &self.doc) {
            self.scene_dirty |= drag.snapshot_software.paint_owed(doc);
        }

        // Lazily create or resize the painter
        let first_frame = self.skia_painter.is_none();
        let resized = match &mut self.skia_painter {
            None => {
                self.skia_painter = Some(TinySkiaPainter::new(w, h));
                self.has_previous_frame = false;
                true
            }
            Some(painter) => {
                let r = painter.width() != w || painter.height() != h;
                if r {
                    painter.resize(w, h);
                    self.has_previous_frame = false;
                }
                r
            }
        };
        if resized {
            self.note_pixels_changed(PixelsChange::Full);
        }
        if !self.scene_dirty {
            self.perf_add(rinch_dom::perf::Counter::PaintCachedFrames, 1);
        }

        if self.scene_dirty {
            let paint_start = Instant::now();

            // Surface and viewport nodes are marked paint-dirty by the shell,
            // at collect time — `mark_surface_nodes_paint_dirty` /
            // `mark_viewport_nodes_paint_dirty`. It cannot be done here: the
            // frame collectors clear `needs_redraw` before this runs, so a
            // `is_surface_dirty_by_id` scan from inside `build_pixels` answers
            // "no" for every surface that just delivered a frame — and worse,
            // on a path that called `build_pixels` with no frame map set at
            // all, marking the node would only guarantee it repaints
            // *without* its pixels. (The debug screenshot was such a path
            // until #364; it now reads the presented buffer back instead —
            // see `screenshot_pixels`.)

            use rinch_dom::perf::{Counter, FullRepaintReason};

            let fresh = if first_frame {
                Some(FullRepaintReason::FirstFrame)
            } else if resized {
                Some(FullRepaintReason::Resize)
            } else {
                None
            };
            let has_previous = self.has_previous_frame;
            let FrameDamage {
                full: full_reason,
                damage,
                ghost_now,
                inspect_now,
                tooltip_now,
                ..
            } = self.frame_damage(scale, w, h, fresh, has_previous, false);
            let painter = self.skia_painter.as_mut().unwrap();

            if full_reason.is_some() {
                painter.reset();
                if transparent {
                    painter.fill_transparent();
                } else {
                    painter.fill_white();
                }
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    let d = &mut *d;
                    rinch_dom::paint::paint_document(
                        &d.tree,
                        painter,
                        scale,
                        (size.0 as f32, size.1 as f32),
                        &mut d.font_cx,
                        &mut d.layout_cx,
                    );
                }
            } else if !damage.is_empty() {
                // Clear and repaint only the damaged rects (#3312): each is
                // cleared, then painted in a pass of its own, clipped to it,
                // which prunes every subtree that does not touch it.
                for r in damage.rects() {
                    let (rx, ry) = (r.x0 as u32, r.y0 as u32);
                    let (rw, rh) = (r.width() as u32, r.height() as u32);
                    if transparent {
                        painter.clear_rect_transparent(rx, ry, rw, rh);
                    } else {
                        painter.clear_rect_white(rx, ry, rw, rh);
                    }
                }
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    let d = &mut *d;
                    rinch_dom::paint::paint_document_damage(
                        &d.tree,
                        painter,
                        scale,
                        (size.0 as f32, size.1 as f32),
                        &mut d.font_cx,
                        &mut d.layout_cx,
                        &damage,
                    );
                }
            }
            // Otherwise nothing on screen changed: every change this frame was
            // attributed, and none reached a visible pixel. The pixels on
            // screen are this frame's pixels. No overlay is up either — an
            // overlay always damages its own rect.

            // Drop the shaped lines of text this paint and the ones before it
            // stopped drawing (`rinch_dom::text_residency`).
            if full_reason.is_some() || !damage.is_empty() {
                if let Some(doc) = &self.doc {
                    doc.borrow_mut().settle_text_residency();
                }
            }

            // The device pixels past the document's edge (#2786), before the
            // overlays, which draw over them like any other pixel.
            if full_reason.is_some() || !damage.is_empty() {
                Self::cover_surface_edges(
                    painter.pixels_mut(),
                    (w, h),
                    Self::document_cover(scale, size),
                );
            }

            // Paint drag-and-drop snapshot overlay (if not suppressed by drop target)
            let ghost = self.active_dnd.as_ref().and_then(|drag| {
                let pixmap = drag.snapshot_software.painted()?;
                ghost_now.map(|_| (drag.ghost_translate(scale), pixmap))
            });
            if let Some(((tx, ty), pixmap)) = ghost {
                // Logical → device pixels, like the Vello twin above (#299):
                // the blit lands in a physical-pixel pixmap.
                Self::blit_drag_overlay(
                    painter.pixels_mut(),
                    w,
                    h,
                    &pixmap.pixels,
                    pixmap.width,
                    pixmap.height,
                    tx as i32 + pixmap.origin.0,
                    ty as i32 + pixmap.origin.1,
                );
            }
            // Carried into the next frame's damage so those pixels get
            // cleared when the ghost moves on or disappears (#173).
            self.last_ghost_rect = ghost_now;

            // Paint inspect mode highlight overlay (after all document painting)
            if let Some((x, y, w_r, h_r)) = self.inspect_highlight {
                Self::paint_inspect_overlay(painter, scale, x, y, w_r, h_r);
            }
            self.last_inspect_rect = inspect_now;

            // The `title` tooltip, over everything else (#1646).
            Self::paint_title_tooltip(self.title_tooltip.shown.as_ref(), painter, scale);
            self.title_tooltip.last_rect = tooltip_now;

            // Close the painter's frame (#885's pool trim) only when something
            // was painted: a frame whose damage named nothing touched no mask
            // or layer, and counting it would let an idle stream of such frames
            // shrink the trim window's view of real frames.
            let painted = full_reason.is_some() || !damage.is_empty();
            if painted {
                painter.end_frame();
            }
            // An overlay is drawn over the kept pixels even when no damage
            // was named, so it changes them too.
            let overlaid = ghost_now.is_some()
                || self.inspect_highlight.is_some()
                || self.title_tooltip.shown.is_some();
            let painter_stats = painter.take_stats();
            if painted || overlaid {
                let change = if full_reason.is_some() {
                    PixelsChange::Full
                } else {
                    let overlays = [ghost_now, inspect_now, tooltip_now];
                    let cover = painted.then(|| Self::document_cover(scale, size));
                    PixelsChange::Rects(Self::changed_rects(
                        damage.rects(),
                        overlays.into_iter().flatten(),
                        cover,
                        (w, h),
                    ))
                };
                self.note_pixels_changed(change);
            }

            // Record what this frame cost and, for a full repaint, why.
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                let perf = &d.tree.perf;
                painter_stats.add_to(perf);
                let surface_px = w as u64 * h as u64;
                match full_reason {
                    Some(reason) => {
                        perf.bump(Counter::PaintFrames);
                        perf.add(Counter::SurfacePx, surface_px);
                        perf.full_repaint(reason);
                        perf.add(Counter::RepaintedPx, surface_px);
                    }
                    None if damage.is_empty() => perf.bump(Counter::RepaintNone),
                    None => {
                        perf.bump(Counter::PaintFrames);
                        perf.add(Counter::SurfacePx, surface_px);
                        perf.bump(Counter::RepaintPartial);
                        perf.add(Counter::DamageRects, damage.rects().len() as u64);
                        perf.add(Counter::RepaintedPx, (damage.area() as u64).min(surface_px));
                    }
                }
                perf.add_elapsed(Counter::TimePaintNs, paint_start);
            }

            self.scene_dirty = false;
            // The damage went into the pixmap: a Vello scene is out of date.
            #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
            {
                self.scene_is_full = false;
                self.scene_sliced = false;
            }
            self.has_previous_frame = true;
        }

        (self.skia_painter.as_ref().unwrap().pixels(), w, h)
    }

    /// Move [`Self::pixels_generation`] on, recording what the new frame
    /// changed for the present (`PixelsLog`, #3312).
    fn note_pixels_changed(&mut self, change: PixelsChange) {
        self.pixels_generation += 1;
        self.pixels_log.record(self.pixels_generation, change);
    }

    /// The pixels a partial frame changed, in a `buffer`-sized frame: its
    /// damage rects and the overlays' rects (each already in the damage when
    /// the frame painted, named again for a frame that only drew an overlay),
    /// and, when it painted (`cover` is the document's cover,
    /// [`Self::document_cover`]), the strips past the document's edge that
    /// [`Self::cover_surface_edges`] copies a damaged edge column or row into.
    fn changed_rects(
        damage: &[peniko::kurbo::Rect],
        overlays: impl Iterator<Item = peniko::kurbo::Rect>,
        cover: Option<(u32, u32)>,
        buffer: (u32, u32),
    ) -> Vec<PixelRect> {
        let (w, h) = buffer;
        let device = |r: &peniko::kurbo::Rect| {
            PixelRect::new(
                r.x0.floor().max(0.0) as u32,
                r.y0.floor().max(0.0) as u32,
                r.x1.ceil().max(0.0) as u32,
                r.y1.ceil().max(0.0) as u32,
            )
            .and_then(|r| r.clamped(w, h))
        };
        let mut rects: Vec<PixelRect> = damage.iter().filter_map(device).collect();
        let painted = rects.clone();
        for r in overlays {
            if let Some(r) = device(&r) {
                if !rects.contains(&r) {
                    rects.push(r);
                }
            }
        }
        if let Some((cw, ch)) = cover {
            if cw > 0 && cw < w && painted.iter().any(|r| r.x1 >= cw) {
                rects.extend(PixelRect::new(cw, 0, w, h));
            }
            if ch > 0 && ch < h && painted.iter().any(|r| r.y1 >= ch) {
                rects.extend(PixelRect::new(0, ch, w, h));
            }
        }
        rects
    }

    /// The size of the software buffer a paint at `scale` and the logical
    /// `size` draws into (#2786): the window's surface's
    /// ([`Self::set_surface_size`]) when `size` is that surface's logical
    /// size, as every shell takes it; else (no surface, or a caller painting
    /// at another size: a window prepared hidden, a test) `size` times
    /// `scale`, rounded. Not that product alone: at a fractional scale it
    /// can be a pixel off the surface (571 × 1.75 rounds to 999 for a
    /// 1000-pixel surface), which left the surface's last column unpainted
    /// or the buffer stretched by the compositor. The GPU renderer is
    /// configured at the surface's size too.
    fn software_buffer_size(&self, scale: f64, size: (u32, u32)) -> (u32, u32) {
        match self.surface_size {
            Some(surface) if rinch_platform::to_logical(surface, scale) == size => surface,
            _ => (
                (size.0 as f64 * scale).round() as u32,
                (size.1 as f64 * scale).round() as u32,
            ),
        }
    }

    /// How many device columns and rows a document laid out at the logical
    /// `size` covers whole at `scale`: `size` times `scale`, rounded down.
    /// The tolerance keeps a product that should be whole (1100 at 1.1) from
    /// losing a column to the float.
    fn document_cover(scale: f64, size: (u32, u32)) -> (u32, u32) {
        let whole = |logical: u32| (f64::from(logical) * scale + 1e-6).floor() as u32;
        (whole(size.0), whole(size.1))
    }

    /// Give the device columns and rows of a `buffer`-sized RGBA8 frame past
    /// `cover` (the ones the document covers whole, [`Self::document_cover`])
    /// the colour of the last column and row it does cover (#2786). A
    /// document laid out `L` logical pixels wide covers `L` × scale device
    /// pixels. `L` is the surface's width over the scale, rounded, so that
    /// can fall short of the surface by up to half the scale in device
    /// pixels, at any scale: 0.75 of a pixel at 1.75 (571 × 1.75 = 999.25 of
    /// 1000), 0.25 at 0.75 (1333 × 0.75 = 999.75), and a whole column at 3
    /// (333 × 3 = 999). Those pixels would otherwise show the frame's base,
    /// white or transparent, or a blend of it with the document's edge. A
    /// browser's viewport is the surface over the scale, unrounded, so its
    /// root background, and any box that reaches the viewport's edge, covers
    /// them; copying the last whole column and row out to the surface's edge
    /// is that, to within the gap.
    fn cover_surface_edges(pixels: &mut [u8], buffer: (u32, u32), cover: (u32, u32)) {
        let (w, h) = (buffer.0 as usize, buffer.1 as usize);
        let stride = w * 4;
        if pixels.len() < stride * h {
            return;
        }
        let (cw, ch) = (cover.0 as usize, cover.1 as usize);
        if cw > 0 && cw < w {
            for row in pixels.chunks_exact_mut(stride).take(h) {
                let (inside, past) = row.split_at_mut(cw * 4);
                let edge: [u8; 4] = inside[(cw - 1) * 4..].try_into().unwrap();
                past.as_chunks_mut::<4>().0.fill(edge);
            }
        }
        if ch > 0 && ch < h {
            let (inside, past) = pixels[..stride * h].split_at_mut(ch * stride);
            let edge = &inside[(ch - 1) * stride..];
            for row in past.chunks_exact_mut(stride) {
                row.copy_from_slice(edge);
            }
        }
    }

    /// The pixels a software debug screenshot captures: the frame last
    /// presented, read back **without repainting** (issue #364).
    ///
    /// The shell paints (`paint_software`) immediately before it captures,
    /// and that paint installs the frame maps — `SURFACE_PIXELS` for each
    /// `RenderSurface`, `VIEWPORT_PIXELS` for each inline video — and blits
    /// the compositor frames over the result. A second `build_pixels` here has
    /// none of that: when anything had dirtied the scene again in between, it
    /// repainted every surface and video as an empty box, into the very buffer
    /// the next frame presents from, so the PNG *and* the screen lost them.
    /// Reading the buffer back instead captures exactly what is on screen and
    /// leaves any new damage (`scene_dirty`) for the next real frame, which
    /// paints it with its frame maps. It is also what the GPU path has always
    /// done (`WgpuRenderer::capture_screenshot` reads the last rendered
    /// texture back).
    ///
    /// The buffer's own size is returned, which is the size last presented.
    /// Only before the first frame — no buffer yet — does this paint, at
    /// `scale` and `size`, with no frame maps: nothing has been presented,
    /// so no surface has been shown either.
    #[cfg(software_shell)]
    pub fn screenshot_pixels(&mut self, scale: f64, size: (u32, u32)) -> (&[u8], u32, u32) {
        if self.skia_painter.is_none() {
            return self.build_pixels(scale, size, false);
        }
        let painter = self.skia_painter.as_ref().unwrap();
        (painter.pixels(), painter.width(), painter.height())
    }

    /// Which pixels the software painter holds (#2698): a number that every
    /// [`Self::build_pixels`] changing a pixel moves on, and no other does.
    #[cfg(software_shell)]
    // Only the desktop runtime's present (and its tests) ask it; the Android
    // build has the software shell without that runtime.
    #[cfg_attr(not(feature = "windowing"), allow(dead_code))]
    pub(crate) fn pixels_generation(&self) -> u64 {
        self.pixels_generation
    }
}

#[cfg(test)]
#[path = "software_frame_tests.rs"]
mod tests;

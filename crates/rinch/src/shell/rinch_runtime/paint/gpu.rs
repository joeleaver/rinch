//! Painting the main window on the GPU, and the compositor letterbox backdrop
//! under a video frame (#354).

use super::*;
#[cfg(feature = "gpu-renderer")]
use crate::shell::desktop::PixelPlace;

impl ShellWindow {
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn paint_gpu(&mut self) -> Result<(), String> {
        let Some(window) = &self.window else {
            return Ok(());
        };
        // Layout and paint work in logical (CSS) pixels; `inner_size` is
        // physical (see `to_logical`).
        let (scale, size) = (window.scale_factor(), window.logical_size());
        // Presents to this window are paced by its frame callbacks (#2669).
        // A presenter thread has its own.
        if let Some(renderer) = &mut self.renderer
            && renderer.thread.is_none()
        {
            renderer.presenter.pacing.pace_by(&window.window);
        }
        self.paint_gpu_at(scale, size)
    }

    /// [`Self::paint_gpu`] at `scale` and the logical `size`. The frame is
    /// rendered into the renderer's UI texture and presented to its surface;
    /// a renderer with no surface (a hidden window being prepared, #2633)
    /// renders it and presents nothing.
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn paint_gpu_at(
        &mut self,
        scale: f64,
        size: (u32, u32),
    ) -> Result<(), String> {
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };

        // Ensure pending cross-thread closures (run_on_main_thread) are
        // processed and layout is resolved before painting. Without this,
        // continuous RedrawRequested from render surfaces can paint with
        // stale layout if the ReRender event from signal changes hasn't
        // been processed yet.
        rinch_core::drain_main_callbacks();
        rinch_core::reactive::drain_polls();
        if self.app.has_pending_layout() {
            self.app.resolve_and_repaint(size.0 as f32, size.1 as f32);
        }

        let transparent = self.app.is_transparent();
        let s = scale as f32;

        // Update layout sizes for all render surfaces. DOM-based scan
        // so surfaces survive reactive scope rebuilds. The window's surfaces:
        // what this paint drives and collects (#2416).
        let surfaces = self.app.window_surface_ids(s);
        crate::render_surface::note_window_surfaces(self.facts_key, &surfaces);

        // Also update layout sizes for video/GameViewport surfaces that still
        // use the viewport_name path (data-viewport attribute).
        let reg_names = crate::render_surface::registered_viewport_names();
        for viewport_name in &reg_names {
            if let Some(viewport) = self.app.viewport_rect(viewport_name) {
                let phys_w = (viewport.2 * s) as u32;
                let phys_h = (viewport.3 * s) as u32;
                crate::render_surface::update_layout_size(viewport_name, phys_w, phys_h);
                crate::render_surface::update_layout_position(
                    viewport_name,
                    viewport.0,
                    viewport.1,
                );
            }
        }

        // Invoke per-frame render callbacks before collecting frames.
        crate::render_surface::invoke_window_render_callbacks(&surfaces);

        // Read back GPU textures to CPU for inline-paint RenderSurface components.
        // This must happen before collect_surface_pixels_by_id().
        // Not the textures a presenter thread's window draws as they are (#3894).
        let registered = if renderer.thread.is_some() {
            crate::render_surface::collect_registered_images(&surfaces)
        } else {
            Vec::new()
        };
        let read: Vec<usize> = surfaces
            .iter()
            .copied()
            .filter(|id| !registered.iter().any(|(drawn, ..)| drawn == id))
            .collect();
        crate::render_surface::readback_gpu_textures(&read);

        // Collect CPU surface pixel data for inline painting (RenderSurface path).
        // After readback, this includes both pure-CPU and readback-GPU surfaces.
        let surface_pixels = crate::render_surface::collect_surface_pixels_by_id(&read);
        // Those a presenter thread can show without the interface (#3894).
        renderer.pixel_places.clear();
        let mut splits_pixels = std::collections::HashSet::new();
        if renderer.thread.is_some() {
            let side = 1..=renderer.device.limits().max_texture_dimension_2d;
            for (id, px) in &surface_pixels {
                if side.contains(&px.width)
                    && side.contains(&px.height)
                    && crate::render_surface::pixel_buffer_of(*id).is_some()
                {
                    splits_pixels.insert(*id);
                    renderer.pixel_places.push(PixelPlace {
                        id: *id,
                        size: (px.width, px.height),
                        layer: None,
                    });
                }
            }
        }
        // Every surface this paint draws, CPU frame or GPU texture: one that
        // leaves (or joins) the set is damage (#1387), noted once both are in.
        let mut drawn_surfaces: std::collections::HashSet<usize> =
            surface_pixels.keys().copied().collect();
        if !surface_pixels.is_empty() {
            // The surface nodes are the damage, as on the software path: a
            // partial frame elsewhere would otherwise prune them (#1718).
            // Not one that the presenter thread shows split (#3894).
            let ids: Vec<usize> = surface_pixels
                .iter()
                .filter(|(id, px)| {
                    !splits_pixels.contains(id)
                        || renderer.split.kept_extents(**id) != Some((px.width, px.height))
                })
                .map(|(id, _)| *id)
                .collect();
            if !ids.is_empty() {
                self.app.request_repaint();
                self.app.mark_surface_nodes_paint_dirty(&ids);
            }
            rinch_dom::paint::set_surface_pixels(Some(surface_pixels));
        }

        // `RenderSurface` GPU frames (#1768): each surface's target texture,
        // registered with this window's Vello renderer and drawn in the scene
        // as the surface element's content. A surface that drew this paint is
        // the damage. Always synced, so a surface that stopped drawing (or
        // left) has its texture unregistered.
        let gpu_frames = crate::render_surface::collect_gpu_surface_frames(&surfaces);
        let mut fresh: Vec<usize> = gpu_frames
            .iter()
            .filter(|(_, _, fresh)| *fresh)
            .map(|(id, ..)| *id)
            .collect();
        fresh.extend(registered.iter().filter(|r| r.2).map(|r| r.0));
        let registered: Vec<_> = registered.into_iter().map(|(id, t, _)| (id, t)).collect();
        let straight: Vec<(usize, wgpu::Texture)> = registered
            .iter()
            .map(|(id, t)| (*id, t.texture.clone()))
            .collect();
        fresh.extend(renderer.hold_images(registered));
        let straight_ids: Vec<usize> = straight.iter().map(|(id, _)| *id).collect();
        let mut gpu_images = renderer.sync_surface_images(
            gpu_frames
                .into_iter()
                .map(|(id, texture, _)| (id, texture))
                .chain(straight),
        );
        // As the read-back reads them.
        for id in straight_ids {
            if let Some(image) = gpu_images.get_mut(&id) {
                image.alpha_type = peniko::ImageAlphaType::Alpha;
            }
        }
        drawn_surfaces.extend(gpu_images.keys().copied());
        self.app.note_render_surface_ids(drawn_surfaces);
        // A surface the window composites split (#1865) is not damage: its new
        // frame is composited from the kept slices, with no repaint.
        self.app.mark_fresh_surfaces(
            &fresh,
            &renderer.split_surface_ids(),
            &renderer.split_stale_ids(),
        );
        if !gpu_images.is_empty() {
            rinch_dom::paint::set_surface_gpu_images(Some(gpu_images));
        }

        // `GameViewport` surfaces still use the compositor/hole-punch path.
        // Track which viewport names have compositor layers so we can set
        // ACTIVE_VIEWPORTS to prevent hole-punching for inline-painted surfaces.
        let all_layers: Vec<rinch_platform::CompositeLayer> = Vec::new();
        let mut gpu_layers = Vec::new();
        let mut compositor_viewport_names: std::collections::HashSet<String> =
            std::collections::HashSet::new();

        // A viewport that says it is not ready (`data-viewport-ready`) gets no
        // layer (#348): paint cuts it no hole and its node paints its own
        // background, and a layer under a node whose background is transparent
        // would show its last frame where the software backend shows none.
        let mut skipped_unready = false;

        // `GameViewport`s as split base layers (#1866): what paint offers to
        // the painter, the GPU textures and the CPU frames the compositor
        // reads. The layers above are gathered too, for a frame that falls
        // back to them.
        let try_base = self.base_fallback.try_split();
        let mut base_viewports: std::collections::HashMap<String, rinch_dom::paint::BaseViewport> =
            std::collections::HashMap::new();
        let mut base_views = std::collections::HashMap::new();
        let mut base_pending: Vec<crate::split_frame::PendingFrame> = Vec::new();
        // The CPU frames as the layered path's layers would be built from them.
        #[allow(clippy::type_complexity)]
        let mut cpu_layers: Vec<(
            std::sync::Arc<Vec<u8>>,
            u32,
            u32,
            (f32, f32, f32, f32),
            (f32, f32, f32, f32),
            [f32; 4],
            Option<(f32, f32, f32, f32)>,
        )> = Vec::new();

        // Collect compositor-path surface frames (video, GameViewport — not RenderSurface)
        {
            let surface_frames = crate::render_surface::collect_surface_frames_shared(&surfaces);
            for (id, viewport_name, pixels, surf_w, surf_h, fresh) in surface_frames {
                if !self.app.viewport_ready(&viewport_name) {
                    skipped_unready = true;
                    continue;
                }
                if let Some((viewport, radii)) = self.app.viewport_rect_with_radius(&viewport_name)
                {
                    compositor_viewport_names.insert(viewport_name.clone());
                    if surf_w > 0 && surf_h > 0 {
                        base_viewports.insert(
                            viewport_name.clone(),
                            rinch_dom::paint::BaseViewport {
                                surface_id: id,
                                extents: (surf_w, surf_h),
                                letterbox: true,
                            },
                        );
                        // Shared, not copied; uploaded only when new, or
                        // when the window holds no texture for it.
                        base_pending.push(crate::shell::base_fallback::pending_base_frame(
                            id,
                            &pixels,
                            (surf_w, surf_h),
                            fresh,
                        ));
                    }
                    // The whole box — what paint punched the hole over.
                    let box_viewport = (
                        viewport.0 * s,
                        viewport.1 * s,
                        viewport.2 * s,
                        viewport.3 * s,
                    );
                    // Letterbox: fit source within viewport preserving aspect ratio.
                    let viewport = {
                        let (vx, vy, vw, vh) = box_viewport;
                        let src_aspect = surf_w as f32 / surf_h.max(1) as f32;
                        let vp_aspect = vw / vh.max(1.0);
                        if (src_aspect - vp_aspect).abs() < 0.001 {
                            box_viewport
                        } else if src_aspect > vp_aspect {
                            let fit_h = vw / src_aspect;
                            let offset_y = (vh - fit_h) / 2.0;
                            (vx, vy + offset_y, vw, fit_h)
                        } else {
                            let fit_w = vh * src_aspect;
                            let offset_x = (vw - fit_w) / 2.0;
                            (vx + offset_x, vy, fit_w, vh)
                        }
                    };
                    let border_radius = [radii[0] * s, radii[1] * s, radii[2] * s, radii[3] * s];
                    let clip_rect = self
                        .app
                        .viewport_clip_rect(&viewport_name)
                        .map(|cr| (cr.0 * s, cr.1 * s, cr.2 * s, cr.3 * s));
                    // Black backdrop under the frame, covering the whole box, so
                    // the letterbox bars are black rather than see-through
                    // (issue #354). Pushed first: the compositor draws layers in
                    // order. Its radii are corrected to the corners the box
                    // actually shares with its clip, or a viewport that is only
                    // the top half of a rounded card would have its *middle*
                    // rounded away, leaving a see-through notch.
                    //
                    // Built only for the layered path: the split path reads the
                    // shared frame, and a copy per frame is not free.
                    if renderer.thread.is_some() {
                        renderer.pixel_places.push(PixelPlace {
                            id,
                            size: (surf_w, surf_h),
                            // After its backdrop.
                            layer: Some(cpu_layers.len() * 2 + 1),
                        });
                    }
                    cpu_layers.push((
                        pixels,
                        surf_w,
                        surf_h,
                        box_viewport,
                        viewport,
                        border_radius,
                        clip_rect,
                    ));
                }
            }
        }

        // Extract GPU texture sources for compositor — only non-inline surfaces
        // (video, GameViewport). Inline RenderSurface GPU textures are read back
        // to CPU above and painted inline.
        {
            let mut holds = Vec::new();
            let texture_sources = crate::render_surface::collect_texture_sources(&surfaces);
            for (surface_id, viewport_name, is_inline, tex_source_arc) in texture_sources {
                // Skip inline surfaces — they're already read back to CPU pixels
                if is_inline {
                    continue;
                }

                if let Some((viewport, radii)) = self.app.viewport_rect_with_radius(&viewport_name)
                {
                    let phys_w = (viewport.2 * s) as u32;
                    let phys_h = (viewport.3 * s) as u32;
                    crate::render_surface::update_layout_size_by_id(surface_id, phys_w, phys_h);

                    let viewport = (
                        viewport.0 * s,
                        viewport.1 * s,
                        viewport.2 * s,
                        viewport.3 * s,
                    );
                    let border_radius = [radii[0] * s, radii[1] * s, radii[2] * s, radii[3] * s];
                    let clip_rect = self
                        .app
                        .viewport_clip_rect(&viewport_name)
                        .map(|cr| (cr.0 * s, cr.1 * s, cr.2 * s, cr.3 * s));
                    if !self.app.viewport_ready(&viewport_name) {
                        // Sized above, so the app goes on rendering at the
                        // right size; only the layer is withheld.
                        skipped_unready = true;
                        continue;
                    }
                    // A hole only once there is a texture to fill it, on both
                    // paths (#1883 review): before, a viewport whose source
                    // was cleared punched with nothing behind it.
                    let source = tex_source_arc.lock().unwrap().take();
                    if let Some(ts) = source {
                        compositor_viewport_names.insert(viewport_name.clone());
                        base_viewports.insert(
                            viewport_name.clone(),
                            rinch_dom::paint::BaseViewport {
                                surface_id,
                                extents: (ts.width, ts.height),
                                letterbox: false,
                            },
                        );
                        base_views.insert(surface_id, ts.view.clone());
                        gpu_layers.push(crate::shell::desktop::GpuTextureLayer {
                            view: ts.view.clone(),
                            viewport,
                            border_radius,
                            clip_rect,
                        });
                        holds.push((surface_id, ts));
                    }
                }
            }
            renderer.hold_textures(holds);
        }

        // Set or clear composite layers on the renderer (`GameViewport` CPU
        // frames and GPU textures only). Video is drawn in the scene since
        // #1768, so the retention a loaded video needed between its frames
        // (the last cycle's layers kept, with their holes) is gone with it.
        //
        // On the split path (#1866) the viewports are base layers and the
        // renderer holds no layers: the UI is rendered over the window's base
        // and the compositor replaces it inside each viewport with its game.
        let use_base = try_base && !base_viewports.is_empty();
        // A presenter thread reads the frame from the surface's buffer.
        let threaded = renderer.thread.is_some();
        let layered = move || {
            let mut all_layers = all_layers;
            for (pixels, w, h, box_viewport, viewport, border_radius, clip_rect) in cpu_layers {
                all_layers.push(black_backdrop_layer(
                    box_viewport,
                    radii_at_shared_corners(box_viewport, clip_rect, border_radius),
                    clip_rect,
                ));
                all_layers.push(rinch_platform::CompositeLayer {
                    pixels: if threaded {
                        Vec::new()
                    } else {
                        pixels.as_ref().clone()
                    },
                    width: w,
                    height: h,
                    viewport,
                    border_radius,
                    clip_rect,
                });
            }
            (all_layers, gpu_layers)
        };
        let mut fallback_layers = Some(layered);
        if use_base {
            if renderer.has_composite_layers() {
                renderer.set_composite_layers(vec![]);
                renderer.set_gpu_layers(vec![]);
            }
            // A kept slice made for a frame of another size has a stale
            // image transform: the viewport is painted, and split, again.
            let stale: Vec<&str> = base_viewports
                .iter()
                .filter(|(_, b)| {
                    renderer
                        .split
                        .kept_extents(b.surface_id)
                        .is_some_and(|e| e != b.extents)
                })
                .map(|(name, _)| name.as_str())
                .collect();
            if !stale.is_empty() {
                self.app.request_repaint();
                self.app.mark_viewport_nodes_paint_dirty(&stale);
            }
        } else if let Some((all_layers, gpu_layers)) = fallback_layers.take().map(|f| f())
            && (!all_layers.is_empty() || !gpu_layers.is_empty() || skipped_unready)
        {
            renderer.set_composite_layers(all_layers);
            renderer.set_gpu_layers(gpu_layers);
        } else if renderer.has_composite_layers() {
            renderer.set_composite_layers(vec![]);
            renderer.set_gpu_layers(vec![]);
        }

        // Set active viewports so hole-punching only applies to compositor
        // surfaces (`GameViewport`), not inline-painted ones.
        //
        // Installed unconditionally, empty set included. Skipping the call when
        // nothing has a layer left `ACTIVE_VIEWPORTS` at `None`, which
        // `viewport_punches` reads as "no filter — punch everything": the
        // gate was inoperative in exactly the case it exists for, a viewport
        // with no frame behind it (issue #186).
        //
        // Through the app rather than straight into paint: the set is an input
        // to the scene, so a set that differs from the last paint's has to
        // repaint the viewports it differs in (issue #349). `build_scene`
        // otherwise returns the cached scene, with last paint's holes in it —
        // a hole left behind by a surface that unregistered, or none yet for
        // one that has just delivered its first frame.
        //
        // Video frames go in with them: painted inline, in the scene (#1768).
        // Split GPU surfaces and video (#1865) while no `GameViewport` layer is
        // under the UI: the base-layer path and the split path do not compose
        // yet (a base layer under split slices is the design's next step).
        let has_layers = !use_base && (renderer.has_composite_layers() || skipped_unready);
        let mut viewport_frames = crate::render_surface::collect_viewport_frames_by_name(&surfaces);
        let mut split_uploads = crate::split_frame::prepare_split_viewports(
            &mut viewport_frames,
            &mut renderer.split,
            !has_layers,
        );
        if threaded {
            renderer
                .pixel_places
                .extend(viewport_frames.ids.iter().filter_map(|(name, id)| {
                    let px = viewport_frames.frames.get(name)?;
                    Some(PixelPlace {
                        id: *id,
                        size: (px.width, px.height),
                        layer: None,
                    })
                }));
        }
        rinch_dom::paint::set_surface_split_ids(
            (threaded && !has_layers && !splits_pixels.is_empty()).then_some(splits_pixels),
        );
        self.app
            .install_gpu_viewport_frames(viewport_frames, Some(compositor_viewport_names));
        if use_base {
            split_uploads.extend(base_pending);
        }
        renderer.split.set_base_views(if use_base {
            base_views
        } else {
            Default::default()
        });

        // Build the frame from the document — CPU surfaces paint inline via
        // draw_image(). Only what its damage reaches is encoded and rendered
        // while the renderer's UI texture holds the last frame (#1718). A
        // refused base split builds it again, in full, layered (R1).
        let target = renderer.ui_invalid_reason(transparent);
        let mut fell_back = false;
        let split_change = self.base_fallback.build(
            &mut self.app,
            scale,
            size,
            use_base.then_some(base_viewports),
            !has_layers,
            target,
            || fell_back = true,
        );
        if fell_back {
            if let Some((all_layers, gpu_layers)) = fallback_layers.take().map(|f| f()) {
                renderer.set_composite_layers(all_layers);
                renderer.set_gpu_layers(gpu_layers);
            }
            renderer.split.set_base_views(Default::default());
            split_uploads.clear();
        }
        // The input region of this frame's layout, staged for the commit its
        // present makes (#2741); committed alone if nothing is presented. Before `last_gpu_frame`,
        // which holds the app; nothing between here and the present commits.
        // A presenter thread's window is given it once that has the frame.
        let mode = if self.click_through {
            rinch_core::element::InputRegion::None
        } else {
            self.input_region
        };
        let next_region = super::input_region::next_region(
            self.window.as_ref(),
            &self.app,
            mode,
            &mut self.input_region_state,
            &mut self.applied_region,
        );
        let (region_staged, kept_region) = if threaded {
            (false, next_region)
        } else {
            let staged = next_region.is_some_and(|next| {
                super::input_region::give(
                    self.window.as_ref(),
                    &self.app,
                    next,
                    &mut self.applied_region,
                    false,
                );
                true
            });
            (staged, None)
        };
        let frame = self.app.last_gpu_frame();
        let has_layers = renderer.has_composite_layers();

        RinchApp::clear_viewport_frames();
        rinch_dom::paint::set_surface_pixels(None);
        rinch_dom::paint::set_surface_gpu_images(None);
        rinch_dom::paint::set_viewport_split_ids(None);
        rinch_dom::paint::set_surface_split_ids(None);

        // Render to screen
        let present_start = std::time::Instant::now();
        let before: Vec<usize> = renderer.split_surface_ids();
        if let Some(change) = split_change {
            renderer.apply_split(change)?;
        }
        if has_layers {
            renderer.split.clear();
        }
        // A presenter thread uploads them itself (#3894).
        if threaded {
            split_uploads.clear();
        }
        // After the change: only the videos this frame keeps split upload
        // their frame (#1906 review: a hidden or refused one uploaded too).
        let uploads = {
            let renderer = &mut *renderer;
            renderer
                .split
                .upload_split_frames(&renderer.device, &renderer.queue, split_uploads)
        };

        #[cfg(debug_assertions)]
        {
            let after = renderer.split_surface_ids();
            for id in after.iter().filter(|id| !before.contains(id)) {
                tracing::debug!("rinch: render surface {id} composited split (#1865)");
            }
            for id in before.iter().filter(|id| !after.contains(id)) {
                tracing::debug!("rinch: render surface {id} drawn in the scene (#1865)");
            }
        }
        #[cfg(not(debug_assertions))]
        let _ = before;
        renderer.paint_frame(frame, transparent)?;
        if let Some(thread) = &mut renderer.thread {
            let copied = thread.take_copied();
            self.presenting
                .keep_region(thread.last_serial(), kept_region);
            self.app
                .perf_add(rinch_dom::perf::Counter::PresenterPixelsCopied, copied);
        }
        // A held present goes out at the redraw it asked for, and the
        // staged region with it; any other frame not presented commits it now.
        if region_staged && !renderer.presented && !renderer.held {
            self.commit_input_region();
        }
        self.app
            .perf_add(rinch_dom::perf::Counter::SplitFrameUploads, uploads);
        self.app.perf_add(
            rinch_dom::perf::Counter::TimePresentNs,
            present_start.elapsed().as_nanos() as u64,
        );

        Ok(())
    }
}

// ── Compositor letterbox backdrop ────────────────────────────────

/// Keep only the radii of corners where the viewport's box actually meets the
/// corner of what clips it, zeroing the rest.
///
/// `RinchApp::viewport_rect_with_radius` reports the **clipping ancestor's**
/// radii, but the viewport is usually only part of that ancestor — in the UI
/// Zoo demo, a video filling the top of a card whose lower half is the controls
/// bar. Applying those radii to the viewport's own box then rounds an edge that
/// runs through the middle of the card, carving a see-through notch out of a
/// hole nothing else fills: exactly the defect this is meant to close. A corner
/// is only a real corner where both of the viewport's edges coincide with the
/// clip's.
///
/// With no clip rect there is no ancestor box to compare against, so the radii
/// are taken as given — the viewport is then the rounded box itself.
///
/// All rects are `(x, y, w, h)` in physical pixels; radii are `[tl, tr, br, bl]`.
#[cfg(any(feature = "gpu-renderer", test))]
pub(super) fn radii_at_shared_corners(
    box_rect: (f32, f32, f32, f32),
    clip_rect: Option<(f32, f32, f32, f32)>,
    radii: [f32; 4],
) -> [f32; 4] {
    let Some((cx, cy, cw, ch)) = clip_rect else {
        return radii;
    };
    // Both rects are truncated from the same layout values, so allow a pixel
    // of slop rather than demanding bit-exact edges.
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    let (bx, by, bw, bh) = box_rect;
    let (left, top) = (near(bx, cx), near(by, cy));
    let (right, bottom) = (near(bx + bw, cx + cw), near(by + bh, cy + ch));
    [
        if left && top { radii[0] } else { 0.0 },
        if right && top { radii[1] } else { 0.0 },
        if right && bottom { radii[2] } else { 0.0 },
        if left && bottom { radii[3] } else { 0.0 },
    ]
}

/// The opaque-black layer that goes **under** a video frame's own layer,
/// covering the viewport's whole box.
///
/// Paint punches its hole over the entire viewport box, but the frame is
/// aspect-fitted inside it, so a source whose aspect ratio differs from the
/// box's leaves letterbox/pillarbox bars that no layer covers — see-through to
/// the desktop on a transparent window (issue #354). This layer covers them,
/// black, which is what a browser paints for `<video>`.
///
/// It has to be the **compositor** that paints the black, not the viewport
/// element: this backend draws these layers *under* the Vello UI, so an opaque
/// element background would hide the frame outright. Pushing a backdrop layer
/// instead needs no change to [`rinch_platform::CompositeLayer`] or the
/// compositor shader — layers are drawn in order, and this one carries the same
/// `border_radius` and `clip_rect` as the frame's layer, so it picks up the
/// viewport's rounded corners and its ancestors' clipping for free.
///
/// The source is a single black texel stretched over `viewport`; every sample
/// of a 1×1 texture is that texel, whatever the filter mode. `Queue::write_texture`
/// places no row-alignment requirement on the upload.
///
/// Compiled under `test` as well as `gpu` so its geometry stays covered by the
/// default `cargo test`, which builds the software backend and cannot reach
/// `paint_gpu` at all.
#[cfg(any(feature = "gpu-renderer", test))]
pub(super) fn black_backdrop_layer(
    viewport: (f32, f32, f32, f32),
    border_radius: [f32; 4],
    clip_rect: Option<(f32, f32, f32, f32)>,
) -> rinch_platform::CompositeLayer {
    rinch_platform::CompositeLayer {
        pixels: vec![0, 0, 0, 255],
        width: 1,
        height: 1,
        viewport,
        border_radius,
        clip_rect,
    }
}

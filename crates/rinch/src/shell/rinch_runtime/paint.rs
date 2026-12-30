//! Painting the main window, in software and on the GPU.

use super::*;

#[cfg(all(test, feature = "gpu-renderer"))]
mod base_fallback_3929_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod cpu_frames_3894_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod free_answers_3894_tests;
mod gpu;
#[cfg(test)]
mod letterbox_backdrop;
#[cfg(all(test, feature = "gpu-renderer"))]
mod presenter_picture_3894_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod stuck_3894_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod surface_edges_3927_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod surface_status_3894_tests;
#[cfg(all(test, surface_worker))]
mod surface_worker_3894_tests;
#[cfg(test)]
mod viewport_tests;

impl RinchRuntime {
    /// Paint the current scene to the window.
    pub(super) fn paint(&mut self) -> Result<(), String> {
        // A paint inside the drain (a debug screenshot) presents a frame,
        // which commits; the screenshot sent the layer changes and size
        // staged so far first, in their one commit (`ready_for_screenshot`,
        // #2829), so it is painted at the size asked for before it, and
        // that commit is not split by this one (#2464).
        // Update inspect highlight rect from DevTools store before painting
        self.update_inspect_highlight();

        let paint_start = std::time::Instant::now();

        let result = {
            #[cfg(feature = "gpu-renderer")]
            {
                if self.main.renderer.is_some() {
                    self.main.paint_gpu()
                } else {
                    self.main.paint_software()
                }
            }
            #[cfg(not(feature = "gpu-renderer"))]
            {
                self.main.paint_software()
            }
        };

        // Track frame timing for DevTools Performance panel
        if let Some(last) = self.main.last_paint_time {
            let frame_ms = paint_start.duration_since(last).as_secs_f64() * 1000.0;
            if self.main.frame_times.len() >= 60 {
                self.main.frame_times.pop_front();
            }
            self.main.frame_times.push_back(frame_ms);

            if let Some(store) = &self.devtools_store {
                if store.visible.get() {
                    let paint_ms = paint_start.elapsed().as_secs_f64() * 1000.0;
                    store.frame_time_ms.set(paint_ms);

                    // Average FPS over recent frames
                    if !self.main.frame_times.is_empty() {
                        let avg_ms: f64 = self.main.frame_times.iter().sum::<f64>()
                            / self.main.frame_times.len() as f64;
                        if avg_ms > 0.0 {
                            store.fps.set(1000.0 / avg_ms);
                        }
                    }
                }
            }
        }
        self.main.last_paint_time = Some(paint_start);

        // One redraw is one performance frame (`rinch_dom::perf`).
        self.main.app.end_perf_frame();

        result
    }
}

impl ShellWindow {
    pub(super) fn paint_software(&mut self) -> Result<(), String> {
        let Some(window) = &self.window else {
            return Ok(());
        };
        // Layout and paint work in logical (CSS) pixels; `inner_size` is
        // physical (see `to_logical`).
        let (scale, size) = (window.scale_factor(), window.logical_size());
        self.paint_software_at(scale, size)
    }

    /// [`Self::paint_software`] at `scale` and the logical `size`. A window
    /// with no OS window (a hidden one being prepared, #2633) paints its
    /// pixmap and presents nothing.
    pub(super) fn paint_software_at(&mut self, scale: f64, size: (u32, u32)) -> Result<(), String> {
        // Ensure pending cross-thread closures are processed and layout
        // is resolved before painting (same as paint_gpu).
        rinch_core::drain_main_callbacks();
        rinch_core::reactive::drain_polls();
        if self.app.has_pending_layout() {
            self.app.resolve_and_repaint(size.0 as f32, size.1 as f32);
        }

        let transparent = self.app.is_transparent();
        let s = scale as f32;

        // Update layout sizes for render surfaces. Scans the DOM for
        // data-render-surface attributes rather than relying on the registry,
        // so surfaces survive reactive scope rebuilds (where unregister runs
        // after re-mount, temporarily removing the surface from the registry).
        // The window's surfaces: what this paint drives and collects (#2416).
        let surfaces = self.app.window_surface_ids(s);
        crate::render_surface::note_window_surfaces(self.facts_key, &surfaces);

        // Invoke per-frame render callbacks before collecting frames.
        crate::render_surface::invoke_window_render_callbacks(&surfaces);

        // Collect surface pixel data and set it for inline painting.
        // Surfaces are painted inline during paint_document() (like <img> elements).
        //
        // The surface nodes are the damage, marked here for the same reason
        // the video viewports are marked below: inline painting is subject to
        // the dirty-region cache, and a small dirty region elsewhere would
        // otherwise prune the surface's subtree and freeze its last frame.
        // This has to happen at collect time — the collector has just cleared
        // `needs_redraw`, so nothing downstream can still tell which surfaces
        // delivered a frame. An id that left the map is damage too (#1387).
        self.app
            .install_surface_pixels(crate::render_surface::collect_surface_pixels_by_id(
                &surfaces,
            ));

        // Also update layout sizes for video/GameViewport surfaces that use the
        // viewport_name path (data-viewport attribute).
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

        // Video and `GameViewport` frames paint **inline**, during paint, at
        // the viewport node's own z-order (issues #358, #361) — the software
        // backend has no compositor path. That is what lets a drawer, a modal,
        // a dropdown or a game's HUD above one survive: ordinary paint order
        // does the occluding, with no occlusion tracking anywhere. They used to
        // be blitted over the finished pixels, which destroyed all of those.
        //
        // Only a `GameViewport` still punches a hole in its ancestors'
        // backgrounds, and only while it has a frame (#186); its letterbox is
        // that hole. Video punches none and `rinch-dom` aspect-fits it over an
        // opaque black fill, which is #354's letterbox bars on this backend.
        //
        // Inline painting is subject to the dirty-region cache, so the viewport
        // nodes are marked as the damage — see `install_viewport_frames`.
        self.app
            .install_viewport_frames(crate::render_surface::collect_viewport_frames_by_name(
                &surfaces,
            ));

        // Build the scene — surfaces paint inline at their layout positions
        let (_base, w, h) = self.app.build_pixels(scale, size, transparent);

        RinchApp::clear_viewport_frames();
        rinch_dom::paint::set_surface_pixels(None);

        let Some(window) = &self.window else {
            return Ok(());
        };

        // Lazily create or get the softbuffer renderer
        if self.soft_renderer.is_none() {
            let idle_trim = self
                .app
                .window_props
                .as_ref()
                .map_or_else(Default::default, |p| p.idle_trim);
            self.soft_renderer = Some(
                crate::shell::softbuffer_renderer::SoftbufferRenderer::with_idle_trim(
                    window.window.clone(),
                    w,
                    h,
                    transparent,
                    idle_trim,
                ),
            );
            // Whether and when it trims, before this frame's line (#2917).
            let period = self.soft_renderer.as_ref().and_then(|r| r.idle_period());
            crate::window_perf::idle_trim(&self.app, period);
        }

        // A redraw that changed no pixel the surface shows presents nothing
        // (#2698): a configure or an input method's redraw after a show's
        // first present copied the same frame again.
        let generation = self.app.pixels_generation();
        let present_start = std::time::Instant::now();
        // The input region of this frame's layout, staged for the commit its
        // present makes (#2741); committed alone if nothing is presented.
        let region_staged = self.send_input_region(false);
        let pixels = self
            .app
            .skia_painter
            .as_ref()
            .map(|p| p.pixels())
            .unwrap_or(&[]);
        let log = &self.app.pixels_log;
        let presented = self
            .soft_renderer
            .as_mut()
            .is_some_and(|renderer| renderer.present_frame(pixels, w, h, generation, log));
        // A redraw that presented nothing serves the idle trim, and says so;
        // the present that made the buffers again after a trim says so too,
        // both before this frame's own `RINCH_PERF` line (#2852).
        if let Some(renderer) = self.soft_renderer.as_mut() {
            if renderer.take_trimmed() {
                crate::window_perf::trimmed(&self.app);
            }
            if renderer.take_untrimmed() {
                crate::window_perf::untrimmed(&self.app);
            }
        }
        if region_staged && !presented {
            self.commit_input_region();
        }
        use rinch_dom::perf::Counter;
        self.app.perf_add(
            if presented {
                Counter::SoftPresents
            } else {
                Counter::SoftPresentsSkipped
            },
            1,
        );
        self.app.perf_add(
            Counter::TimePresentNs,
            present_start.elapsed().as_nanos() as u64,
        );

        Ok(())
    }

    /// Get the current window size, in physical pixels.
    ///
    /// This is what the OS surface and the renderer are sized in, and what
    /// pointer coordinates arrive in — `RinchApp::handle_event` divides it by
    /// the scale factor itself. Layout and paint want [`Self::logical_size`].
    ///
    /// Before the window exists there is no surface, so the fallback is the
    /// requested size, which `create_window` passes as a `LogicalSize`; the
    /// scale factor is 1x until then, so the two agree.
    pub(super) fn window_size(&self) -> (u32, u32) {
        self.window
            .as_ref()
            .map(|w| w.inner_size())
            .unwrap_or((self.width, self.height))
    }

    /// Get the current window size in logical (CSS) pixels.
    ///
    /// Only the software debug-screenshot path needs this; the paint paths
    /// derive it from the `window` they already hold.
    #[cfg(feature = "debug")]
    pub(super) fn logical_size(&self) -> (u32, u32) {
        // `self.width`/`self.height` are already the requested *logical* size
        // (`create_window` hands them to winit as a `LogicalSize`), so the
        // no-window fallback must not divide them by the display's scale
        // again; only by the app's zoom, which lays that size out smaller.
        self.window
            .as_ref()
            .map(|w| w.logical_size())
            .unwrap_or_else(|| {
                let zoom = crate::zoom::current();
                let css = |v: u32| ((v.max(1) as f64 / zoom).round() as u32).max(1);
                (css(self.width), css(self.height))
            })
    }

    /// Get the current scale factor: the display's times the app's zoom
    /// (`rinch::window::set_zoom`). With no window yet, the zoom alone: the
    /// fallback [`Self::window_size`] is the requested size in the
    /// display's logical pixels, which a zoom lays out at that size ÷ zoom,
    /// as the window will be once it is made.
    pub(super) fn scale_factor(&self) -> f64 {
        self.window
            .as_ref()
            .map(|w| w.scale_factor())
            .unwrap_or_else(|| crate::zoom::apply(1.0))
    }

    /// The display's own scale, without the app's zoom
    /// ([`WinitWindow::os_scale_factor`]): what winit's logical units and a
    /// layer surface's margins are in. `1.0` with no window yet.
    pub(super) fn os_scale_factor(&self) -> f64 {
        self.window.as_ref().map_or(1.0, |w| w.os_scale_factor())
    }
}

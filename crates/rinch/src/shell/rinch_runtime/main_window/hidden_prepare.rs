//! Preparing a hidden window for its next show (#2633), and the scale and size it is shown at.

use super::*;

impl ShellWindow {
    /// Prepare the hidden window for its next show (#2633,
    /// [`prepare_current_window`](crate::windows::prepare_current_window)):
    /// what is pending is styled and laid out at the size the window will be
    /// shown at, and a frame is painted at it and not presented, so the
    /// renderer, its pipelines, the glyphs the content needs and its decoded
    /// images are there before the show. On the GPU the renderer is the one
    /// a hide parked (#2545), or one built now with no surface
    /// ([`WgpuRenderer::try_new_offscreen`]) and parked; the show gives it a
    /// surface. A no-op while the window is shown (its frames are its
    /// preparation) and before its document is mounted. The work is one
    /// performance frame of its own.
    pub(in crate::shell::rinch_runtime) fn prepare_hidden(&mut self, scale: Option<f64>) {
        self.prepare_hidden_as(super::renderer::resolved(), scale);
    }

    /// [`Self::prepare_hidden`] for the renderer `choice`, at `scale` (the
    /// app's) or else the [`likely_scale`](Self::likely_scale).
    pub(in crate::shell::rinch_runtime) fn prepare_hidden_as(
        &mut self,
        choice: super::renderer::Renderer,
        scale: Option<f64>,
    ) {
        if self.window.is_some() || self.app.doc.is_none() {
            return;
        }
        #[cfg(feature = "gpu-renderer")]
        {
            self.prepared_with = choice;
        }
        // Glyphs are rasterized, and Stylo snaps borders, at the scale the
        // frame is painted at: at the wrong one the show does it all again.
        let scale = scale
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or_else(|| self.likely_scale());
        if scale != self.app.device_pixel_ratio {
            self.app.set_device_pixel_ratio(scale);
        }
        // A window sized by its content is prepared at the size its show will
        // make it at: the negotiation the show starts, with what changed
        // while it was hidden laid out first (#2552).
        let size = match self.start_surface_negotiation() {
            Some(size) => size,
            None => self.hidden_size(scale),
        };
        // Sized as the show's window will be: the `Resized` its creation
        // brings is then no change.
        if self.laid_out_size() != Some(size) {
            let physical = (
                (size.0 as f64 * scale).round() as u32,
                (size.1 as f64 * scale).round() as u32,
            );
            let _ = self.app.handle_event(
                PlatformEvent::Resized {
                    width: size.0,
                    height: size.1,
                },
                physical,
                scale,
            );
        }
        #[cfg(feature = "gpu-renderer")]
        let on_gpu = self.prepare_gpu(choice, scale, size);
        #[cfg(not(feature = "gpu-renderer"))]
        let on_gpu = {
            let _ = choice;
            false
        };
        if !on_gpu && let Err(e) = self.paint_software_at(scale, size) {
            tracing::warn!("rinch: preparing the hidden window failed: {e}");
        }
        // Its own performance frame, marked as prepared: painted, not
        // presented (`[PERF] prepared N`, not counted in `frames`).
        self.app
            .perf_add(rinch_dom::perf::Counter::PreparedFrames, 1);
        self.app.end_perf_frame();
        self.prepared = Some((scale, self.image_answers_taken()));
    }

    /// How many image load answers the document has taken in.
    fn image_answers_taken(&self) -> u64 {
        self.app
            .doc
            .as_ref()
            .map_or(0, |d| d.borrow().tree.image_cache.answers_taken())
    }

    /// Keep a prepared hidden window prepared when pictures arrive (#2633):
    /// a file's or an app scheme's image is decoded on a worker and lands
    /// after the preparation's turn, unseen by the app, so the preparation is
    /// painted again — at the scale it used — once the document has taken a
    /// picture in since, or has one waiting. Only pictures: any other change
    /// to a hidden window's content waits for the app to prepare again, so a
    /// hidden window whose content ticks paints nothing.
    pub(in crate::shell::rinch_runtime) fn keep_prepared(&mut self) {
        let Some((scale, taken)) = self.prepared else {
            return;
        };
        if self.window.is_none()
            && (self.image_answers_taken() != taken || self.app.has_pending_images())
        {
            self.prepare_hidden(Some(scale));
        }
    }

    /// The display scale a hidden window is most likely shown at (#2633),
    /// when the app names none: the scale it had when it was last on screen;
    /// before its first show (when the scale the hidden start's window was
    /// created with is no reading at all: a Wayland surface has none until
    /// it is mapped), the scale of the output it asks for
    /// (`set_current_window_output`, its layer surface's `output_id` (#2658),
    /// `WindowProps::output`, else `WindowProps::monitor`), else of the first
    /// output listed
    /// ([`crate::outputs::outputs`], whose scale is the fractional one on
    /// Wayland); with no outputs listed, the scale it has.
    fn likely_scale(&self) -> f64 {
        if self.shown_once {
            return self.app.device_pixel_ratio;
        }
        let (name, id) = self.requested_output();
        let outputs = rinch_core::reactive::untracked(crate::outputs::outputs);
        likely_output_scale(&outputs, id, name.as_deref())
            .map(crate::zoom::apply)
            .unwrap_or(self.app.device_pixel_ratio)
    }

    /// The output the window asks for, by name and by id: the name
    /// `set_current_window_output` gave; else `WindowProps::output` (else
    /// `WindowProps::monitor`) and its layer surface's `output_id` (#2658).
    fn requested_output(&self) -> (Option<String>, Option<crate::outputs::OutputId>) {
        let props = self.app.window_props.as_ref();
        match &self.output_override {
            Some(name) => (name.clone(), None),
            None => (
                props.and_then(|p| p.output.clone().or_else(|| p.monitor.clone())),
                props.and_then(|p| p.wayland_layer.as_ref()?.output_id),
            ),
        }
    }

    /// The scale a new Wayland surface for this window starts at (#2652),
    /// before the compositor sends it one, which it does only once the
    /// surface is mapped (after its first buffer): the scale its frame was
    /// prepared at (#2633); else the scale of the output it asks for
    /// ([`Self::requested_output`]: exact for a layer surface); else, on its
    /// first appearance, of the first output listed, and on a later show the
    /// scale it had when last on screen; with no outputs listed, the scale
    /// its document has. The first frame is painted at it, so when it is the
    /// compositor's that frame is the only one.
    ///
    /// The display's scale, without the app's zoom (the document's scales
    /// above are divided by it): the document's is
    /// `crate::zoom::apply` of it.
    pub(in crate::shell::rinch_runtime) fn initial_surface_scale(
        &self,
        first_appearance: bool,
    ) -> f64 {
        self.initial_surface_scale_or(first_appearance, self.app.device_pixel_ratio)
    }

    /// [`Self::initial_surface_scale`], with `document_scale` (zoom
    /// included) standing in for its document's scale where it would read
    /// that: a second window's document is not mounted yet when its mount
    /// scale is chosen, so its own scale is the unset 1.0, and the window
    /// that opens it gives its scale instead (#2886).
    pub(in crate::shell::rinch_runtime) fn initial_surface_scale_or(
        &self,
        first_appearance: bool,
        document_scale: f64,
    ) -> f64 {
        let unzoomed = |scale: f64| scale / crate::zoom::current();
        if let Some((scale, _)) = self.prepared {
            return unzoomed(scale);
        }
        let (name, id) = self.requested_output();
        let outputs = rinch_core::reactive::untracked(crate::outputs::outputs);
        let requested = id
            .and_then(|id| outputs.iter().find(|o| o.id == id))
            .or_else(|| {
                let name = name.as_deref()?;
                outputs.iter().find(|o| o.name.as_deref() == Some(name))
            });
        if let Some(output) = requested {
            return output.scale;
        }
        if !first_appearance {
            return unzoomed(document_scale);
        }
        outputs
            .first()
            .map_or(unzoomed(document_scale), |o| o.scale)
    }

    /// The logical size a hidden window is shown at: the size it was hidden
    /// at or the app set while hidden (`saved_geometry`), unless it comes
    /// back maximized; else the size its document was last laid out at;
    /// else the size its props asked for.
    ///
    /// In the document's CSS px at `scale` (the display's times the app's
    /// zoom): the saved size and the props' are the display's logical px,
    /// which the zoom lays out smaller.
    pub(in crate::shell::rinch_runtime) fn hidden_size(&self, scale: f64) -> (u32, u32) {
        let zoom = crate::zoom::current();
        // Inside the window's size limits (#3296), as `main_window_attributes`
        // makes it at its show.
        let limits = self.css_size_limits();
        let css = |width: f64, height: f64| {
            let (width, height) = limits.clamp((width / zoom, height / zoom));
            (
                (width.round() as u32).max(1),
                (height.round() as u32).max(1),
            )
        };
        if !self.saved_geometry.maximized
            && let Some(size) = self.saved_geometry.size
        {
            let size: LogicalSize<f64> = size.to_logical(scale / zoom);
            return css(size.width, size.height);
        }
        match self.laid_out_size() {
            // Already CSS px.
            Some((width, height)) => {
                let (width, height) = limits.clamp((width as f64, height as f64));
                (
                    (width.round() as u32).max(1),
                    (height.round() as u32).max(1),
                )
            }
            None => css(self.width as f64, self.height as f64),
        }
    }

    /// The logical size the document was last laid out at, if it has been.
    pub(in crate::shell::rinch_runtime) fn laid_out_size(&self) -> Option<(u32, u32)> {
        let viewport = self.app.doc.as_ref()?.borrow().tree.viewport;
        (viewport.width > 0.0 && viewport.height > 0.0).then(|| {
            (
                viewport.width.round() as u32,
                viewport.height.round() as u32,
            )
        })
    }
}

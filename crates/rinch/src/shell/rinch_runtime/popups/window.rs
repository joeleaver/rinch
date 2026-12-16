//! A popup's own window: made against its parent, and its frame marks.

use super::*;

impl ShellWindow {
    /// Whether this window presents on the GPU: a popup on it does too.
    pub(in crate::shell::rinch_runtime) fn has_gpu_renderer(&self) -> bool {
        #[cfg(feature = "gpu-renderer")]
        {
            self.renderer.is_some()
        }
        #[cfg(not(feature = "gpu-renderer"))]
        {
            false
        }
    }

    /// Make this popup's OS window on `parent`, its document mounted and
    /// measured: answers the anchor rectangle it was placed against.
    pub(in crate::shell::rinch_runtime) fn create_popup_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        parent: &dyn winit::window::Window,
        props: &crate::popup::PopupProps,
        renders_gpu: bool,
    ) -> Result<[i32; 4], String> {
        let zoom = crate::zoom::current();
        let os = parent.scale_factor();
        let parent_size = parent.surface_size();
        let parent_logical = (
            f64::from(parent_size.width) / os,
            f64::from(parent_size.height) / os,
        );
        let rect = crate::popup::anchor_rect_for(props, zoom, parent_logical)
            .ok_or("its anchor is not laid out")?;
        let (width, height) = self
            .start_surface_negotiation()
            .ok_or("its content could not be measured")?;
        if width == 0 || height == 0 {
            return Err(format!("its content measured {width}x{height}"));
        }
        self.mark_popup("measure");
        let positioner = crate::shell::popup_positioner::positioner(
            props.placement,
            props.adjust,
            rect,
            props.offset,
        );
        let raw = parent
            .rwh_06_window_handle()
            .window_handle()
            .map_err(|e| e.to_string())?
            .as_raw();
        let attrs = WindowAttributes::default()
            .with_title(&self.title)
            .with_window_type(winit::window::WindowType::Popup)
            .with_positioner(positioner)
            .with_surface_size(LogicalSize::new(
                f64::from(width) * zoom,
                f64::from(height) * zoom,
            ))
            .with_active(props.kind == PopupKind::Menu)
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(props.transparent);
        // SAFETY: the parent window outlives the popup: the shell closes
        // every popup above a window before that window goes.
        let attrs = unsafe { attrs.with_parent_window(Some(raw)) };
        let window = event_loop.create_window(attrs).map_err(|e| e.to_string())?;
        self.shown_once = true;
        self.mark_popup("create");

        // The app's renderer: the GPU when its parent presents there, the
        // one a closed popup left when there is one.
        #[cfg(feature = "gpu-renderer")]
        let mut renderer_built = false;
        #[cfg(feature = "gpu-renderer")]
        if renders_gpu {
            if self.parked_renderer.is_none() {
                self.parked_renderer = take_spare_renderer();
            }
            let transparent = self.gpu_surface_transparent();
            let (renderer, built) = self.start_gpu_renderer(&*window, transparent);
            renderer_built = built;
            self.renderer_started(renderer);
        }
        #[cfg(not(feature = "gpu-renderer"))]
        let _ = renders_gpu;
        self.mark_popup("renderer");

        let size = window.surface_size();
        let scale = crate::zoom::apply(window.scale_factor());
        let logical = to_logical((size.width, size.height), scale);
        self.app
            .set_surface_size((size.width.max(1), size.height.max(1)));
        let physical = (size.width, size.height);
        let _ = self
            .app
            .handle_event(PlatformEvent::ScaleFactorChanged(scale), physical, scale);
        self.app
            .set_granted_size(logical.0 as f32, logical.1 as f32);
        let _ = self.app.handle_event(
            PlatformEvent::Resized {
                width: logical.0,
                height: logical.1,
            },
            physical,
            scale,
        );
        #[cfg(feature = "gpu-renderer")]
        self.note_renderer_built(renderer_built);
        self.facts_key = Some(self.app.doc_key());
        self.window = Some(WinitWindow::new(window));
        let window_arc = self.window.as_ref().unwrap().window.clone();
        crate::render_surface::set_redraw_callback(
            self.facts_key,
            Arc::new(move || {
                window_arc.request_redraw();
            }),
        );
        // A tooltip takes no pointer input: its empty region goes with its
        // first frame.
        self.input_region = self
            .app
            .window_props
            .as_ref()
            .map_or(Default::default(), |p| p.input_region);
        self.send_input_region(false);
        self.window.as_ref().unwrap().request_redraw();
        self.mark_popup("size");
        Ok(rect)
    }

    /// The step `what` of this popup's opening ended now (`[PERF]`).
    pub(in crate::shell::rinch_runtime) fn mark_popup(&mut self, what: &'static str) {
        if let Some(t) = &mut self.popup_first_frame {
            t.mark(what);
        }
    }

    /// A popup's first frame was presented: under `RINCH_PERF`, how long
    /// after the app asked for it.
    pub(in crate::shell::rinch_runtime) fn note_popup_frame(&mut self) {
        if let Some(mut timeline) = self.popup_first_frame.take() {
            timeline.mark("paint");
            crate::window_perf::popup_first_frame(self.handle, &timeline);
        }
    }
}

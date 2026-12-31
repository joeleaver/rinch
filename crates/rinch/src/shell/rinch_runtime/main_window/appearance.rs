//! Creating, hiding and showing the main window.

use super::*;

impl ShellWindow {
    /// Whether the main window asked to stay on top: `always_on_top`, or
    /// any raised `WindowProps::level` (#1549).
    pub(in crate::shell::rinch_runtime) fn main_window_always_on_top(&self) -> bool {
        self.app
            .window_props
            .as_ref()
            .is_some_and(|p| p.effective_level() != rinch_core::element::WindowLevel::Normal)
    }

    /// Take a title `set_window_title` stored (#1770) by a document `owns`
    /// answers true for (#2416: this window's) into `self.title`, so a window
    /// created later (or re-created by `show_window`) has it, and set it on
    /// the live window.
    pub(in crate::shell::rinch_runtime) fn take_stored_title(
        &mut self,
        owns: impl Fn(Option<u64>) -> bool,
    ) {
        if let Some(title) = crate::window::take_stored_title(owns) {
            if let Some(w) = &self.window {
                w.raw().set_title(&title);
            }
            self.title = title;
        }
    }

    /// `WindowProps::x`/`y`, when the window's top would be reachable on the
    /// monitors connected now (`self.monitors`); otherwise the system places
    /// the window, so a position saved on a monitor since unplugged never
    /// opens it out of reach. `at` is where winit is asked to put it
    /// ([`window_geometry::place_requested`]: desktop pixels, resolved in the
    /// scale of the monitor the position is on).
    pub(super) fn requested_position(&self) -> Option<RequestedPosition> {
        let props = self.app.window_props.as_ref()?;
        let (x, y) = (props.x?, props.y?);
        let size = Size::Logical(LogicalSize::new(self.width as f64, self.height as f64));
        let placed = window_geometry::place_requested(
            (x as f64, y as f64),
            size,
            props.monitor.as_deref(),
            &self.monitors,
        )?;
        Some(RequestedPosition {
            logical: (x as f64, y as f64),
            at: placed.at,
            monitor: placed.monitor,
        })
    }

    /// The geometry half of putting the main window on screen, before winit
    /// creates it: the monitors connected now (`monitors`), a saved position
    /// out of reach on them dropped (one unplugged while the window was
    /// hidden), and on its first appearance — a creation, or the first show
    /// after a hidden start (#1520) — the geometry it is created with
    /// published as the one an un-maximize returns to: a window that opens
    /// maximized has had no normal geometry to read. `on_screen` is false for
    /// a hidden start's sizing window. Returns whether this is the first
    /// appearance.
    pub(super) fn begin_appearance(
        &mut self,
        monitors: Vec<window_geometry::MonitorRect>,
        on_screen: bool,
    ) -> bool {
        self.monitors = monitors;
        if !on_screen {
            return false;
        }
        let first = !std::mem::replace(&mut self.shown_once, true);
        if let Some(position) = self.saved_geometry.position {
            let size = self
                .saved_geometry
                .size
                .unwrap_or(Size::Logical(LogicalSize::new(
                    self.width as f64,
                    self.height as f64,
                )));
            if !window_geometry::reachable(position, Some(size), &self.monitors) {
                self.saved_geometry.position = None;
            }
        }
        if first {
            let requested = self.requested_position();
            window_geometry::publish_created(
                self.facts_key,
                requested.as_ref().map(|r| r.logical),
                requested.and_then(|r| r.monitor),
                (self.width as f64, self.height as f64),
                self.app.window_props.as_ref().is_some_and(|p| p.maximized),
            );
        }
        first
    }

    pub(in crate::shell::rinch_runtime) fn create_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        native_menu: Option<&crate::menu::NativeMenuBar>,
    ) {
        // A title set before the loop started (#1770): every title stored
        // so far is the main window's, no other being open yet. A second
        // window's title is its props'.
        let second = self.app.own_window_facts;
        if !second {
            self.take_stored_title(|_| true);
            // The launch's token (`App::activation_token`, #2817), for the
            // main window's first shown OS window.
            if let Some(token) = crate::shell::activation_tokens::take_launch_token() {
                self.activation_token = Some(token);
            }
        }
        let hidden = starts_hidden(self.app.window_props.as_ref());
        // A window made hidden is dropped at its first show, which makes the
        // one that appears: the token waits for that one.
        let kept_token = if hidden {
            self.activation_token.take()
        } else {
            None
        };
        self.begin_appearance(connected_monitors(event_loop), !hidden);
        // A main window sized by its content is mounted before its OS window
        // (#2552), as a second window is, at the scale its surface starts at
        // (#2652), so it is made at its content's size there. Every other
        // main window is mounted after it (#211).
        if !second && self.app.is_content_sized() && self.app.doc.is_none() {
            let scale = crate::zoom::apply(self.initial_surface_scale(true));
            self.mount_document_before_window(scale);
        }
        let backend = Backend::of(event_loop);
        let steps = self.main_window_steps(backend, true);
        self.start_at_surface_scale(true);
        let content_size = self.start_surface_negotiation();
        let window_attrs = hidden_start_attributes(
            with_content_size(
                self.main_window_attributes(steps, backend, true, true),
                content_size,
                crate::zoom::current(),
            ),
            hidden,
        );
        self.maximize_wait = window_geometry::MaximizeWait::after_create(
            &window_attrs,
            steps.wayland_layer,
            std::time::Instant::now(),
        );

        // An iOS app's window is the screen's size (or the split's): winit takes
        // an asked-for size there literally, and leaves the rest black.
        #[cfg(target_os = "ios")]
        let window_attrs = {
            let mut attrs = window_attrs;
            attrs.surface_size = None;
            attrs
        };

        let window = event_loop
            .create_window(window_attrs)
            .expect("Failed to create window");
        // Used by this window, or kept for the first show of a hidden one.
        self.activation_token = kept_token;
        // A hidden start skips the post-creation steps: they would show a
        // window created hidden (`AfterCreate::Show`), and they run on the
        // window `show_window` creates instead.
        if !hidden {
            overlay_window::after_create(&*window, steps, self.main_window_always_on_top());
        }

        let size = window.surface_size();
        // The document's scale: the display's times the app's zoom.
        let scale = crate::zoom::apply(window.scale_factor());

        // Create the GPU renderer when the choice wants one and it starts; the
        // software renderer is created lazily by the first software paint. A
        // window that starts hidden gets none: it is destroyed before it could
        // present, and `show_window` creates the renderer with the window it
        // creates.
        #[cfg(feature = "gpu-renderer")]
        let mut renderer_built = false;
        #[cfg(feature = "gpu-renderer")]
        if !hidden {
            let transparent = self.gpu_surface_transparent();
            let (renderer, built) = self.start_gpu_renderer(&*window, transparent);
            renderer_built = built;
            self.renderer_started(renderer);
        }
        #[cfg(not(feature = "gpu-renderer"))]
        {
            super::renderer::announce_software_only();
            if crate::shell::presenter_choice::presenter_threads_wanted() {
                use crate::shell::presenter_choice::{InLine, note_in_line};
                note_in_line(InLine::Software);
            }
            if !hidden {
                self.note_renderer_pacing();
            }
        }

        // Attach native menu bar to the window if configured
        if let Some(menu) = native_menu {
            crate::menu::attach_menu_to_window(menu, &*window);
        }

        // Mount the component at the *logical* viewport size — `size` above is
        // the physical surface size (see `to_logical`). The display scale goes
        // in first so the initial style resolution sees the right
        // `device_pixel_ratio` (issue #211) — winit does not promise a
        // `ScaleFactorChanged` at window creation.
        let logical = to_logical((size.width, size.height), scale);
        // The surface's own size (`window_physical_size`), published with the
        // mount or the `Resized` below.
        self.app
            .set_surface_size((size.width.max(1), size.height.max(1)));
        if self.app.doc.is_some() {
            // A second window's document is mounted before its OS window
            // (#2416, `mount_before_window`): it takes this window's scale and
            // size now, before its first frame.
            let physical = (size.width, size.height);
            let _ =
                self.app
                    .handle_event(PlatformEvent::ScaleFactorChanged(scale), physical, scale);
            let _ = self.app.handle_event(
                PlatformEvent::Resized {
                    width: logical.0,
                    height: logical.1,
                },
                physical,
                scale,
            );
        } else {
            self.app.set_device_pixel_ratio(scale);
            self.app.mount_component(logical.0 as f32, logical.1 as f32);
            // The main window's counters (#2657); a windowless root (handle
            // 0) is no window.
            if !second && self.handle != 0 {
                self.register_perf(true);
            }
        }
        // Counted once the document is there to count it in.
        #[cfg(feature = "gpu-renderer")]
        self.note_renderer_built(renderer_built);
        // A second window publishes under its document (#2416); the main
        // window under the thread's.
        if second {
            self.facts_key = Some(self.app.doc_key());
        }
        if !hidden {
            self.note_surface_kind(&*window, true);
            self.note_geometry(&*window);
        }

        // Wrap the winit window
        let winit_window = WinitWindow::new(window);
        self.window = Some(winit_window);

        // Register direct redraw callback so render surfaces can request
        // repaints without routing through the event loop queue.
        let window_arc = self.window.as_ref().unwrap().window.clone();
        crate::render_surface::set_redraw_callback(
            self.facts_key,
            Arc::new(move || {
                window_arc.request_redraw();
            }),
        );
        self.install_pointer_lock_host();

        // `WindowProps::visible: false` (issue #1520): the app runs with no
        // window on screen — a tray-only app — until `show_current_window`.
        // The window above existed only to give the root its size and display
        // scale; the root is mounted now, once, and `show_window` re-creates
        // the OS window over the same document without mounting it again.
        // Destroyed rather than kept invisible for the reason `hide_window`
        // gives: Wayland has no invisible toplevel. No frame was requested and
        // no renderer made, so nothing was ever presented.
        if hidden {
            self.hide_window(native_menu);
            return;
        }

        #[cfg(feature = "gpu-renderer")]
        self.start_presenting();
        // Request initial draw
        self.window.as_ref().unwrap().request_redraw();
    }

    /// Hide the window by destroying the OS window and GPU surface.
    ///
    /// On Wayland, `set_visible(false)` is a no-op, so we must destroy the
    /// actual winit Window (which destroys the xdg_toplevel) to make it
    /// disappear. The app state and DOM are preserved.
    pub(in crate::shell::rinch_runtime) fn hide_window(
        &mut self,
        native_menu: Option<&crate::menu::NativeMenuBar>,
    ) {
        // Changes staged for a surface that is going: the props and the saved
        // geometry already hold them for the next one (#2464), and a staged
        // size goes into the saved geometry below.
        #[cfg(feature = "gpu-renderer")]
        self.forget_show_when_closed();
        self.pending_layer.clear();
        let staged_size = self.pending_layer_size.take();
        if let Some(w) = &self.window {
            // Keep where the window is and how big (#1546): `show_window`
            // creates the new one with it. Not the sizing window of a hidden
            // start (#1520), which was never on screen and sits wherever the
            // system put it.
            if self.shown_once {
                let reading = self.maximize_wait.filter(
                    window_geometry::WindowReading::of(w.raw()),
                    std::time::Instant::now(),
                );
                self.saved_geometry.record(&reading);
                window_geometry::publish_window(self.facts_key, &reading, monitor_name(w.raw()));
                self.publish_layer_position();
            }
            // The menu bar leaves the window with it (Windows: muda keeps a
            // list of the HWNDs it serves, and a recycled HWND would be
            // refused at the next attach); `show_window` attaches it again.
            if let Some(menu) = native_menu {
                crate::menu::detach_menu_from_window(menu, w.raw());
            }
        }
        // A size the turn asked for and never sent: the next surface is made
        // at it, as a hidden window's size is (#2464).
        // Published too, so `current_window_size()` reports it while the
        // window is hidden (#2829), as a size set while hidden is.
        if let Some(size) = staged_size {
            self.saved_geometry.size = Some(size);
            // In the display's logical pixels, as the window's own readings
            // (`WindowReading`) and a size set while hidden are published:
            // the OS scale, not the zoomed one (#2861).
            let logical = size.to_logical::<f64>(self.os_scale_factor());
            window_geometry::publish_hidden(
                self.facts_key,
                None,
                Some((logical.width, logical.height)),
            );
        }
        // A hidden window has lost the keyboard (#1770), and the system's
        // `Focused(false)` for a window rinch drops itself never arrives. So
        // the app is told here, through its own `WindowFocus(false)` handling
        // (#2731): the focused element hears `blur` before `window_focused()`
        // turns false, and a later show's keyboard enter fires `focus` again.
        // That arm publishes `focused: false` whether or not anything changed.
        let (size, scale) = (self.window_size(), self.scale_factor());
        let _ = self
            .app
            .handle_event(PlatformEvent::WindowFocus(false), size, scale);
        // Clear the direct redraw callback before dropping the window.
        crate::render_surface::clear_redraw_callback(self.facts_key);
        // A lock ends with its window (#2092): released through the window,
        // then no host until one is shown again.
        crate::pointer_lock::set_pointer_lock_host_for(self.facts_key, None);
        // Token requests end with their window's surface (#2501).
        crate::shell::activation_tokens::window_gone(self.facts_key);
        // The renderer's surface goes first — it holds a reference to the
        // window. The renderer itself is kept for the next show (#2545).
        #[cfg(feature = "gpu-renderer")]
        {
            // A presenter thread drops the surface itself, and the window
            // waits for that (#3894).
            self.let_window_go();
            if let Some(mut renderer) = self.renderer.take() {
                renderer.detach_surface();
                self.parked_renderer = Some(renderer);
            }
        }
        drop(self.soft_renderer.take());
        drop(self.window.take());
        // Nothing presents until it is shown again (#2095).
        self.pacing = None;
        if !self.app.own_window_facts {
            crate::window::publish_pacing(None);
        }
        // Its position stays in `saved_geometry`; a gesture ends with it.
        self.layer = None;
        // Prepared again only when the app asks (#2633).
        self.prepared = None;
        // A re-created window starts on the default cursor.
        self.applied_cursor = None;
        // Its animations stand still until it is shown (#3328).
        self.app.set_withdrawn(true);
    }

    /// Show a previously hidden window by recreating the OS window and GPU surface.
    ///
    /// Rebuilds the winit Window and wgpu renderer, then triggers a repaint
    /// of the existing DOM.
    pub(in crate::shell::rinch_runtime) fn show_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        native_menu: Option<&crate::menu::NativeMenuBar>,
    ) {
        if self.window.is_some() {
            return; // Already visible
        }
        // Made again already, once its old OS window is gone (#3894).
        #[cfg(feature = "gpu-renderer")]
        if self.waits_for_old_window() {
            return;
        }

        let backend = Backend::of(event_loop);
        let steps = self.main_window_steps(backend, false);
        // After a hidden start (#1520) the first show is the window's first
        // appearance, so it takes the requested position as a first creation
        // does; a restore from the tray comes back where it was hidden
        // (#1546), with the size it had.
        let first_show = self.begin_appearance(connected_monitors(event_loop), true);
        // A window sized by its content comes back at its content's size, in
        // a new negotiation (#2552), not at the size it was hidden at, and
        // measured at the scale its new surface starts at (#2652).
        self.start_at_surface_scale(first_show);
        let content_size = self.start_surface_negotiation();
        let window_attrs = with_content_size(
            self.main_window_attributes(steps, backend, false, first_show),
            content_size,
            crate::zoom::current(),
        );
        self.maximize_wait = window_geometry::MaximizeWait::after_create(
            &window_attrs,
            steps.wayland_layer,
            std::time::Instant::now(),
        );

        let window = event_loop
            .create_window(window_attrs)
            .expect("Failed to recreate window");
        // Its animations run again, caught up at the next turn (#3328).
        self.app.set_withdrawn(false);
        // Given in the attributes; one token is for one window.
        self.activation_token = None;
        overlay_window::after_create(&*window, steps, self.main_window_always_on_top());
        self.note_surface_kind(&*window, first_show);

        #[cfg(feature = "gpu-renderer")]
        {
            let transparent = self.gpu_surface_transparent();
            let (renderer, built) = self.start_gpu_renderer(&*window, transparent);
            self.note_renderer_built(built);
            self.renderer_started(renderer);
        }
        #[cfg(not(feature = "gpu-renderer"))]
        self.note_renderer_pacing();

        // The new window gets the menu bar the first one had (#1533: on
        // Windows the bar is per HWND, so a re-created window had none, and
        // its chords were skipped by rinch's matcher while no bar fired them).
        if let Some(menu) = native_menu {
            crate::menu::attach_menu_to_window(menu, &*window);
            // Windows: `SetMenu` keeps the outer rect and takes the bar out of
            // the client area, so the content would lose the bar's height on
            // every hide / show. Ask for the recorded content size again.
            #[cfg(target_os = "windows")]
            if let Some(size) = self.saved_geometry.size {
                let _ = window.request_surface_size(size);
            }
        }
        self.note_geometry(&*window);
        // The document takes the new window's scale now: on Wayland the
        // window starts at `initial_surface_scale` (#2652), and when that is
        // the compositor's scale winit sends no `ScaleFactorChanged` for it.
        // A no-op at the scale the document has.
        //
        // The new surface's own size (`window_physical_size`) goes out with
        // the scale, in one batch, or alone at the same scale; a `Resized`
        // that follows publishes the same value and wakes nothing.
        let scale = crate::zoom::apply(window.scale_factor());
        let size = window.surface_size();
        self.app
            .set_surface_size((size.width.max(1), size.height.max(1)));
        if scale == self.app.device_pixel_ratio {
            self.app.publish_window_state(crate::window::WindowFacts {
                physical_size: self.app.surface_size,
                ..Default::default()
            });
        } else {
            let _ = self.app.handle_event(
                PlatformEvent::ScaleFactorChanged(scale),
                (size.width, size.height),
                scale,
            );
        }

        let winit_window = WinitWindow::new(window);
        self.window = Some(winit_window);

        // Update direct redraw callback for the new window.
        let window_arc = self.window.as_ref().unwrap().window.clone();
        crate::render_surface::set_redraw_callback(
            self.facts_key,
            Arc::new(move || {
                window_arc.request_redraw();
            }),
        );
        self.install_pointer_lock_host();
        #[cfg(feature = "gpu-renderer")]
        self.start_presenting();

        self.repaint_whole_after_show();
        self.prepared = None;
        self.window.as_ref().unwrap().request_redraw();
    }

    /// List this window's counters in `rinch::perf::windows` (#2657), the
    /// main window's or (`main` false) another's, whose `RINCH_PERF` lines
    /// then name it.
    pub(in crate::shell::rinch_runtime) fn register_perf(&self, main: bool) {
        if let Some(doc) = &self.app.doc {
            crate::window_perf::register(self.handle, main, self.app.window_props.as_ref(), doc);
        }
    }

    /// What a show asks of the document (`show_window`): a full repaint of
    /// the existing DOM on a new surface, which nothing named. A prepared
    /// window's is painted from what the preparation left (#2633).
    pub(in crate::shell::rinch_runtime) fn repaint_whole_after_show(&mut self) {
        self.app.mark_scene_dirty();
    }
}

impl RinchRuntime {
    /// [`ShellWindow::keep_prepared`] for every window, at the end of each
    /// turn of the event loop, before the turn's own work.
    pub(in crate::shell::rinch_runtime) fn keep_prepared(&mut self) {
        for role in self.roles() {
            if role != WindowRole::DevTools {
                self.w(role).keep_prepared();
            }
        }
    }

    /// Create the main window ([`ShellWindow::create_window`]), with the
    /// app's native menu bar.
    pub(in crate::shell::rinch_runtime) fn create_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
    ) {
        self.main
            .create_window(event_loop, self.native_menu.as_ref());
    }

    /// Hide the main window ([`ShellWindow::hide_window`]), taking the native
    /// menu bar off it.
    pub(in crate::shell::rinch_runtime) fn hide_window(&mut self) {
        self.main.hide_window(self.native_menu.as_ref());
    }

    /// Show the main window again ([`ShellWindow::show_window`]), with the
    /// native menu bar.
    pub(in crate::shell::rinch_runtime) fn show_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
    ) {
        self.main.show_window(event_loop, self.native_menu.as_ref());
    }

    /// Apply `rinch::window::set_vsync` (#2095) to every GPU surface this
    /// runtime presents to — the main window's, the DevTools window's and
    /// every other window's, so a window repainting beside an uncapped main
    /// window does not pace the loop to its refresh — publish what the main
    /// window's does, and redraw them all, so the new mode takes effect without waiting for
    /// something else to ask for a frame. Each surface is configured at its
    /// next present ([`WgpuRenderer::set_vsync`]).
    pub(in crate::shell::rinch_runtime) fn apply_vsync(&mut self) {
        #[cfg(feature = "gpu-renderer")]
        super::desktop::apply_vsync_to(
            crate::window::vsync_requested(),
            [
                self.main.renderer.as_mut(),
                self.devtools.as_mut().and_then(|d| d.renderer.as_mut()),
            ]
            .into_iter()
            .chain(self.others.iter_mut().map(|w| w.renderer.as_mut())),
        );
        crate::window::publish_pacing(self.main.pacing);
        for window in [
            self.main.window.as_ref(),
            self.devtools.as_ref().and_then(|d| d.window.as_ref()),
        ]
        .into_iter()
        .chain(self.others.iter().map(|w| w.window.as_ref()))
        .flatten()
        {
            window.request_redraw();
        }
    }
}

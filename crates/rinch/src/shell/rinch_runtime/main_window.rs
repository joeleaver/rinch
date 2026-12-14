//! The main window's attributes, geometry, layer-shell state, creation, hiding and showing, and its renderer.

use super::*;

/// Ask again in a second whether an output has appeared for a layer surface
/// the compositor closed with none left (#1523).
pub(super) fn arm_layer_output_retry() {
    rinch_core::set_timeout(1000, || {
        send_native_event(RinchNativeEvent::RetryLayerOutput)
    });
}

/// What [`ShellWindow::store_layer_surface`] stored, and what it replaced.
pub(super) struct StoredLayer {
    /// The configuration before, as the window's spec had it.
    pub(super) was: rinch_core::element::LayerSurface,
    /// Whether the window was a layer surface on its backend before.
    pub(super) was_layer: bool,
    /// The configuration stored: the one given, with a live surface's
    /// namespace kept.
    pub(super) surface: rinch_core::element::LayerSurface,
}

/// A window's Wayland app id from its `props`: `WindowProps::app_id`, else
/// the one derived from the executable. `None` off Linux.
fn wayland_app_id_of(props: &rinch_core::element::WindowProps) -> Option<String> {
    #[cfg(target_os = "linux")]
    return Some(resolved_app_id(props.app_id.as_deref()));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = props;
        None
    }
}

impl ShellWindow {
    /// The attributes of the main window, for its first creation and for
    /// the re-creation [`Self::show_window`] makes, with the overlay steps
    /// (#1519) folded in. `first` installs the Wayland icon and reports an icon
    /// that does not decode; a re-creation does neither again.
    /// `first_appearance` is the window's first time on screen, which takes
    /// the requested position when no geometry was saved.
    pub(super) fn main_window_attributes(
        &self,
        steps: WindowSteps,
        backend: Backend,
        first: bool,
        first_appearance: bool,
    ) -> WindowAttributes {
        let mut window_attrs = WindowAttributes::default()
            .with_title(&self.title)
            .with_surface_size(winit::dpi::LogicalSize::new(self.width, self.height));

        // app_id on Wayland (always resolved) and WM_CLASS on X11 (only an
        // explicit app_id; winit's argv[0] default otherwise, as before).
        let app_id = self.wayland_app_id();
        #[cfg(target_os = "linux")]
        if let Some(id) = &app_id {
            *WINDOW_APP_ID.lock().unwrap_or_else(|p| p.into_inner()) = Some(id.clone());
        }
        let x11_class: Option<String> = self
            .app
            .window_props
            .as_ref()
            .and_then(|props| props.app_id.clone());
        if let Some(props) = &self.app.window_props {
            if props.borderless {
                window_attrs = window_attrs.with_decorations(false);
            }
            if props.transparent {
                window_attrs = window_attrs.with_transparent(true);
            }
            if !props.resizable {
                window_attrs = window_attrs.with_resizable(false);
            }
            // Every raised level is winit's `AlwaysOnTop`; macOS sets the
            // exact `StatusBar` / `ScreenSaver` level after creation (#1549).
            if props.effective_level() != rinch_core::element::WindowLevel::Normal {
                window_attrs =
                    window_attrs.with_window_level(winit::window::WindowLevel::AlwaysOnTop);
            }
            if let Some(icon_data) = props.icon {
                // Set window icon (works on X11 and Windows)
                match load_window_icon(icon_data) {
                    Ok(icon) => {
                        window_attrs = window_attrs.with_window_icon(Some(icon));
                    }
                    Err(e) if first => {
                        tracing::warn!("Failed to load window icon: {}", e);
                    }
                    Err(_) => {}
                }
                // On Wayland, write icon to a temp file and install a .desktop entry
                // so the compositor can find it via the app_id.
                #[cfg(target_os = "linux")]
                if first {
                    let app_id = resolved_app_id(props.app_id.as_deref());
                    install_wayland_icon(&app_id, icon_data);
                }
            }
        }
        // The geometry the window had when it was hidden (#1546), or the
        // requested `WindowProps::x`/`y` on its first appearance — a first
        // creation, or the first show after a hidden start (#1520).
        let requested = self.requested_position().map(|r| r.at);
        let requested_maximized = self.app.window_props.as_ref().is_some_and(|p| p.maximized);
        let window_attrs = self.saved_geometry.apply(
            window_attrs,
            requested,
            requested_maximized,
            first_appearance,
        );
        // The size limits (#3296), at the zoom now, and the size given or
        // saved kept inside them: a window shown again after its limits or
        // the zoom changed comes back at a size they allow.
        if first {
            self.warn_ignored_size_limits();
        }
        let limits = self.size_limits();
        let window_attrs = if self.resizable() {
            limits.apply_to_attributes(window_attrs)
        } else {
            limits.clamp_attributes_size(window_attrs)
        };
        // A Wayland layer surface: the app's own (#2413), or an overlay
        // (#1523) placed by its margins: the saved position, or the
        // requested one on a first appearance.
        let layer = steps
            .wayland_layer
            .then(|| self.layer_spec(first_appearance));
        // On Wayland the first buffer is painted at the scale the surface
        // will most likely get (#2652).
        let initial_scale =
            (backend == Backend::Wayland).then(|| self.initial_surface_scale(first_appearance));
        // The token the window is to be activated with (#2817), on Wayland:
        // not for a layer surface (nothing to activate) or a non-activating
        // window (which never takes focus).
        let non_activating = self
            .app
            .window_props
            .as_ref()
            .is_some_and(|p| p.non_activating);
        let activation_token = self
            .activation_token
            .as_deref()
            .filter(|_| backend == Backend::Wayland && !steps.wayland_layer && !non_activating);
        overlay_window::apply_to_attributes(
            window_attrs,
            steps,
            backend,
            app_id.as_deref(),
            x11_class.as_deref(),
            layer.as_ref(),
            initial_scale,
            activation_token,
        )
    }

    /// The overlay steps (#1519) for the main window on `backend`. The
    /// `first` creation starts click-through from
    /// `WindowProps::click_through`; a re-creation by `show_window` keeps the
    /// state the runtime toggle left.
    pub(super) fn main_window_steps(&mut self, backend: Backend, first: bool) -> WindowSteps {
        if first {
            self.click_through = self
                .app
                .window_props
                .as_ref()
                .is_some_and(|p| p.click_through);
            self.input_region = self
                .app
                .window_props
                .as_ref()
                .map_or(Default::default(), |p| p.input_region);
        }
        match &self.app.window_props {
            Some(props) => WindowSteps::plan(props, self.click_through, backend),
            None => WindowSteps::plan(&Default::default(), self.click_through, backend),
        }
    }

    /// Record a click-through toggle (`set_click_through_current_window`) so
    /// a window re-created by `show_window` comes back the same. Returns the
    /// state to apply to the live window.
    pub(super) fn note_click_through(&mut self, click_through: bool) -> bool {
        self.click_through = click_through;
        self.click_through
    }

    /// Keep the saved normal geometry and the published one current
    /// (#1546). Only for a window that is on screen: a hidden start's sizing
    /// window sits wherever it was created.
    pub(super) fn note_geometry(&mut self, window: &dyn winit::window::Window) {
        if !self.shown_once {
            return;
        }
        self.take_reading(
            window_geometry::WindowReading::of(window),
            monitor_name(window),
        );
    }

    /// [`Self::note_geometry`] past the window: a reading of the live main
    /// window, through the wait for a maximize the platform has not reported
    /// yet.
    /// End the maximize wait with one reading of the live main window,
    /// believed: when its grace ends (a window the window manager never
    /// maximized, moved inside the grace and then left alone, has had no
    /// reading since) and at close (what `on_close_requested` reads).
    pub(super) fn settle_maximize_wait(&mut self) {
        if self.maximize_wait == window_geometry::MaximizeWait::Done {
            return;
        }
        let read = self.window.as_ref().filter(|_| self.shown_once).map(|w| {
            (
                window_geometry::WindowReading::of(w.raw()),
                monitor_name(w.raw()),
            )
        });
        self.settle_maximize_wait_with(read);
    }

    /// [`Self::settle_maximize_wait`] past the window.
    fn settle_maximize_wait_with(
        &mut self,
        read: Option<(window_geometry::WindowReading, Option<String>)>,
    ) {
        self.maximize_wait = window_geometry::MaximizeWait::Done;
        if let Some((reading, monitor)) = read {
            self.take_reading(reading, monitor);
        }
    }

    fn take_reading(&mut self, reading: window_geometry::WindowReading, monitor: Option<String>) {
        let reading = self
            .maximize_wait
            .filter(reading, std::time::Instant::now());
        self.saved_geometry.note(&reading);
        window_geometry::publish_window(self.facts_key, &reading, monitor);
        self.publish_layer_position();
    }

    /// Where a layer surface goes (#1523): the saved position (logical,
    /// output-relative), or `WindowProps::x`/`y` on a first appearance;
    /// `None` lets the compositor centre it.
    fn layer_position(&self, first_appearance: bool) -> Option<(f64, f64)> {
        match self.saved_geometry.position {
            Some(Position::Logical(p)) => return Some((p.x, p.y)),
            Some(Position::Physical(p)) => return Some((p.x as f64, p.y as f64)),
            None => {}
        }
        let props = self.app.window_props.as_ref()?;
        first_appearance
            .then(|| Some((props.x? as f64, props.y? as f64)))
            .flatten()
    }

    /// The window's Wayland app id ([`wayland_app_id_of`] its props). `None`
    /// for a window without props, and off Linux.
    fn wayland_app_id(&self) -> Option<String> {
        self.app.window_props.as_ref().and_then(wayland_app_id_of)
    }

    /// The layer surface the window is made as: the app's own (#2413), or an
    /// overlay (#1523) placed by its margins (the saved position, or the
    /// requested one on a first appearance). Its namespace is the surface's
    /// own, else the window's app id (#2821), else `"rinch"`.
    pub(super) fn layer_spec(&self, first_appearance: bool) -> LayerSpec {
        LayerSpec::for_window(
            self.app
                .window_props
                .as_ref()
                .unwrap_or(&Default::default()),
            self.layer_position(first_appearance),
            self.output_override.clone(),
            self.wayland_app_id().as_deref().unwrap_or("rinch"),
        )
    }

    /// After a main window is created: publish what it got (#1523) and keep
    /// the layer-shell state of a layer surface.
    fn note_surface_kind(&mut self, window: &dyn winit::window::Window, first_appearance: bool) {
        let kind = crate::shell::layer_shell::surface_kind_of(window);
        crate::shell::layer_shell::publish_surface_kind(self.facts_key, kind);
        self.take_surface_kind(kind, first_appearance);
    }

    /// [`Self::note_surface_kind`] past the window: the layer-shell state
    /// for a window that got `kind` — none for a toplevel (on GNOME too, so
    /// moves and resizes go to the compositor), the app's own surface
    /// (#2413), or an overlay at its position.
    fn take_surface_kind(&mut self, kind: WindowSurfaceKind, first_appearance: bool) {
        let app_placed = self
            .app
            .window_props
            .as_ref()
            .is_some_and(|p| p.wayland_layer.is_some());
        self.layer = (kind == WindowSurfaceKind::LayerShell).then(|| {
            if app_placed {
                return LayerState::app_placed();
            }
            let position = self.layer_position(first_appearance);
            if let Some((x, y)) = position {
                self.saved_geometry.position = Some(Position::Logical(LogicalPosition::new(x, y)));
            }
            LayerState::new(position)
        });
    }

    /// Publish a layer surface's position, which no window reading has
    /// (Wayland reports none): its margins (#1523).
    fn publish_layer_position(&self) {
        if let Some(position) = self.layer.as_ref().and_then(|l| l.position) {
            window_geometry::publish_hidden(self.facts_key, Some(position), None);
        }
    }

    /// Move the live layer surface to `position` (logical, on its output),
    /// anchored top-left, now: what a move gesture does at each pointer
    /// move.
    pub(super) fn place_layer(&mut self, position: (f64, f64)) {
        let placed = self.note_layer_placement(position);
        #[cfg(target_os = "linux")]
        if let Some(w) = self.window.as_ref().filter(|_| placed) {
            use winit::platform::wayland::{LayerShellAnchor, WindowExtWayland};
            let raw = w.raw();
            raw.set_layer_shell_anchor(LayerShellAnchor::TOP_LEFT);
            // Confirmed by a `WindowEvent::Moved` (`layer_moved`).
            raw.set_layer_shell_margins(crate::shell::layer_shell::margins(position));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = placed;
    }

    /// `set_current_window_position` on the live layer surface: placed as
    /// [`Self::place_layer`] places it, with the change staged for this
    /// turn's one commit ([`Self::flush_layer_changes`], #2464).
    pub(super) fn stage_layer_placement(&mut self, position: (f64, f64)) {
        if self.note_layer_placement(position) {
            self.pending_layer
                .extend(crate::shell::layer_shell::placement_sets(position));
        }
    }

    /// The layer state's half of placing the live layer surface at
    /// `position`: where it is, what it comes back at, what is published.
    /// `false` when there is no live layer surface, or it is the app's own,
    /// which its anchors and margins place.
    fn note_layer_placement(&mut self, position: (f64, f64)) -> bool {
        let Some(layer) = self.layer.as_mut() else {
            return false;
        };
        // The app's own surface (#2413) is placed by its anchors and margins.
        if layer.app_placed {
            tracing::debug!(
                "a layer surface with WindowProps::wayland_layer has no position to set: \
                 change its margins with set_current_window_layer"
            );
            return false;
        }
        layer.place(position);
        self.saved_geometry.position = Some(Position::Logical(LogicalPosition::new(
            position.0, position.1,
        )));
        window_geometry::publish_hidden(self.facts_key, Some(position), None);
        true
    }

    /// `set_current_window_size` on the live layer surface: staged for this
    /// turn's one commit ([`Self::flush_layer_changes`], #2464), the newest
    /// size winning. `false` when there is no live layer surface, whose size
    /// is asked for at once.
    pub(super) fn stage_layer_size(&mut self, size: Size) -> bool {
        if self.layer.is_none() {
            return false;
        }
        self.pending_layer_size = Some(size);
        true
    }

    /// What this turn's native events staged for the layer surface
    /// ([`ShellWindow::pending_layer`], [`ShellWindow::pending_layer_size`]),
    /// taken: the one request [`Self::flush_layer_changes`] sends.
    pub(super) fn take_layer_turn(&mut self) -> crate::shell::layer_shell::LayerTurn {
        crate::shell::layer_shell::LayerTurn::of(
            std::mem::take(&mut self.pending_layer),
            self.pending_layer_size.take(),
        )
    }

    /// Send what this turn's native events staged for the layer surface
    /// ([`Self::take_layer_turn`]) in **one** commit (#2464): the compositor
    /// sees the turn's result, never a state in between, whatever order the
    /// app asked for the changes and the size in. Nothing staged sends
    /// nothing; so does a window with no OS window, whose changes are in its
    /// props and saved geometry. Answers the size applied at once, for the
    /// caller to hand to the window's resize path
    /// ([`RinchRuntime::flush_layer_turn`]).
    pub(super) fn flush_layer_changes(&mut self) -> Option<winit::dpi::PhysicalSize<u32>> {
        let turn = self.take_layer_turn();
        turn.send(self.window.as_ref()?.raw())
    }

    /// Start a move or resize of a layer surface at the pointer (#1523): the
    /// compositor has none. `false` when the window is no layer surface.
    pub(super) fn start_layer_gesture(&mut self, kind: GestureKind) -> bool {
        let Some(layer) = self.layer.as_ref() else {
            return false;
        };
        // The app places its own surface (#2413): no gesture moves it.
        if layer.app_placed {
            tracing::debug!(
                "window drag/resize ignored: a layer surface with WindowProps::wayland_layer \
                 is placed by its anchors and margins"
            );
            return true;
        }
        let Some(w) = self.window.as_ref() else {
            return false;
        };
        // Only while the primary button is held: nothing but its release ends
        // the gesture, so one started without it would follow the hovering
        // pointer (a compositor refuses a move with no live press, too).
        if !self.pressed_pointers.primary_down() {
            tracing::debug!("window drag/resize refused: no button is down");
            return true;
        }
        // A layer surface's place and size are in the display's logical
        // pixels, without the app's zoom.
        let scale = w.os_scale_factor();
        let size = w.raw().surface_size().to_logical::<f64>(scale);
        let size = (size.width, size.height);
        let position = match self.layer.as_ref().and_then(|l| l.position) {
            Some(p) => p,
            // Centred by the compositor: read where, from the output the
            // surface is on.
            None => {
                let output = w.raw().current_monitor().and_then(|m| {
                    let mode = m.current_video_mode()?.size();
                    Some((mode.width as f64 / scale, mode.height as f64 / scale))
                });
                let p = crate::shell::layer_shell::centred_position(output.unwrap_or(size), size);
                self.place_layer(p);
                if let Some(layer) = self.layer.as_mut() {
                    layer.place_centred(p);
                }
                p
            }
        };
        // The pointer is in CSS pixels; the gesture in the display's.
        let (cx, cy) = self.app.cursor_pos.unwrap_or((0.0, 0.0));
        let zoom = crate::zoom::current();
        let cursor = (cx as f64 * zoom, cy as f64 * zoom);
        let limits = self.size_limits();
        if let Some(layer) = self.layer.as_mut() {
            layer.gesture = Some(Gesture::start(kind, cursor, position, size).within(limits));
        }
        true
    }
}

impl RinchRuntime {
    /// Follow the pointer, at `local` (logical, over the surface), with the
    /// layer gesture. `false` when there is none.
    pub(super) fn update_layer_gesture(
        &mut self,
        role: WindowRole,
        local: (f64, f64),
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        let Some(resize) = self.w(role).follow_layer_gesture(local) else {
            return false;
        };
        if let Some(new_size) = resize {
            let current = self.w(role).window.as_ref().map(|w| {
                let s = w
                    .raw()
                    .surface_size()
                    .to_logical::<f64>(w.os_scale_factor());
                (s.width, s.height)
            });
            if current != Some(new_size) {
                let size = Size::Logical(LogicalSize::new(new_size.0, new_size.1));
                if let Some(w) = &self.w(role).window {
                    if let Some(physical) = w.raw().request_surface_size(size) {
                        self.window_event_for(
                            role,
                            event_loop,
                            WindowEvent::SurfaceResized(physical),
                        );
                    }
                }
            }
        }
        true
    }
}

impl ShellWindow {
    /// The window-free half of [`RinchRuntime::update_layer_gesture`]: move the
    /// surface where the gesture puts the pointer at `local`, read against
    /// where the compositor has the surface ([`LayerState`]). `None` when no
    /// gesture runs; `Some(Some(size))` for a resize, which the caller asks
    /// the window for.
    pub(super) fn follow_layer_gesture(&mut self, local: (f64, f64)) -> Option<Option<(f64, f64)>> {
        let layer = self.layer.as_ref()?;
        let kind = layer.gesture?.kind;
        let (new_position, new_size) = layer.follow(local)?;
        if Some(new_position) != layer.position {
            self.place_layer(new_position);
        }
        Some(matches!(kind, GestureKind::Resize(_)).then_some(new_size))
    }

    /// Whether the GPU surface is made to composite with its alpha (#1523):
    /// for a `WindowProps::transparent` window.
    #[cfg_attr(not(feature = "gpu-renderer"), allow(dead_code))]
    pub(super) fn gpu_surface_transparent(&self) -> bool {
        self.app.is_transparent()
    }

    /// A layer surface's `WindowEvent::Moved` (#1523): the compositor has
    /// processed the move to `physical`, and pointer positions after this
    /// are over the surface there.
    pub(super) fn layer_moved(&mut self, physical: (i32, i32)) {
        // The fork sends the margins times the display's scale, without the
        // app's zoom: the gesture works in the display's logical px.
        let scale = self.os_scale_factor();
        if let Some(layer) = self.layer.as_mut() {
            layer.moved(crate::shell::layer_shell::moved_origin(physical, scale));
        }
    }

    /// [`Self::set_layer_surface`]'s first step, apart from the OS window so
    /// that it is tested without one: `surface` replaces
    /// `WindowProps::wayland_layer` (and the output chosen since), keeping
    /// the namespace of a live layer surface (#2821), and logging the
    /// warning [`NamespaceKept::keep`] returns. A live layer surface is one
    /// with layer-shell state (`self.layer`), which is never set without the
    /// OS window: `take_surface_kind` sets it right after the window is made
    /// (as a layer surface, not yet mapped), the `Apply` branch of
    /// `set_layer_surface` only on a live window, and `hide_window` clears it
    /// as it drops the window. So it is the same as asking for both, as #2821
    /// first did, in every state:
    ///
    /// - the compositor closed the surface and the window waits for an
    ///   output (`layer_awaiting_output`): `layer_surface_closed` hid it, so
    ///   neither is there, and a namespace given then is taken;
    /// - remade for a new output (`Recreate`): `hide_window` and
    ///   `show_window` run in one call, so nothing is given in between;
    /// - made but not mapped yet: both are there, and the namespace is kept;
    /// - made hidden at start (#1520): the window is there without layer
    ///   state, and the namespace given is the one it is shown with;
    /// - a second window closed (`ShellWindow::close`) or the runtime
    ///   dropped: the window goes with its state, and nothing is given after.
    ///
    /// [`NamespaceKept::keep`]: crate::shell::layer_shell::NamespaceKept::keep
    pub(super) fn store_layer_surface(
        &mut self,
        mut surface: rinch_core::element::LayerSurface,
        backend: Backend,
    ) -> StoredLayer {
        let position = self.layer.and_then(|l| l.position);
        let props = self.app.window_props.get_or_insert_with(Default::default);
        let was_layer = crate::shell::layer_shell::uses_layer_shell(props, backend);
        let was = LayerSpec::for_window(props, position, self.output_override.take(), "").surface;
        if self.layer.is_some() {
            let app_id = wayland_app_id_of(props);
            let app_id = app_id.as_deref().unwrap_or("rinch");
            if let Some(warning) = self.layer_namespace.keep(&was, &mut surface, app_id) {
                tracing::warn!("{warning}");
            }
        }
        props.wayland_layer = Some(surface.clone());
        StoredLayer {
            was,
            was_layer,
            surface,
        }
    }

    /// `set_current_window_layer` (#2413): the new configuration replaces
    /// `WindowProps::wayland_layer`. A live layer surface takes the changes
    /// through the fork's setters, or is made again for a new output; a live
    /// window that was not asked to be a layer surface is made again as one.
    pub(super) fn set_layer_surface(
        &mut self,
        surface: rinch_core::element::LayerSurface,
        event_loop: &dyn ActiveEventLoop,
        native_menu: Option<&crate::menu::NativeMenuBar>,
    ) {
        let backend = Backend::of(event_loop);
        let StoredLayer {
            was,
            was_layer,
            surface,
        } = self.store_layer_surface(surface, backend);
        if self.window.is_none() {
            return;
        }
        if self.layer.is_none() {
            // A toplevel asked for (becomes a layer surface), or given for a
            // layer surface (GNOME: stays one).
            if !was_layer && backend == Backend::Wayland {
                self.hide_window(native_menu);
                self.show_window(event_loop, native_menu);
            }
            return;
        }
        match crate::shell::layer_shell::layer_update(&was, &surface) {
            crate::shell::layer_shell::LayerUpdate::Recreate => {
                self.hide_window(native_menu);
                self.show_window(event_loop, native_menu);
            }
            crate::shell::layer_shell::LayerUpdate::Apply(sets) => {
                crate::shell::layer_shell::warn_unassignable(&surface);
                self.layer = Some(LayerState::app_placed());
                // Sent with the rest of the turn's changes (#2464).
                self.pending_layer.extend(sets);
                // A window sized by its content: a new negotiation in the new
                // configuration, its size staged with these changes when the
                // drain sends them (`stage_content_size_for_layer_turn`), so
                // it goes in their one commit (#2829).
                self.restart_content_size();
            }
        }
    }

    /// The compositor closed the layer surface (#1523): its output was
    /// unplugged or disabled. Make it again, at the same position and size,
    /// on the output the compositor picks — the named one may be gone, so
    /// the name is dropped until `set_current_window_output` sets one again.
    /// With no output left, wait for one.
    pub(super) fn layer_surface_closed(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        native_menu: Option<&crate::menu::NativeMenuBar>,
    ) {
        tracing::warn!(
            "the compositor closed the layer surface (its output went away); making it again"
        );
        self.output_override = Some(None);
        self.hide_window(native_menu);
        if event_loop.available_monitors().next().is_some() {
            self.show_window(event_loop, native_menu);
        } else {
            self.layer_awaiting_output = true;
            arm_layer_output_retry();
        }
    }

    /// Whether the main window asked to stay on top: `always_on_top`, or
    /// any raised `WindowProps::level` (#1549).
    pub(super) fn main_window_always_on_top(&self) -> bool {
        self.app
            .window_props
            .as_ref()
            .is_some_and(|p| p.effective_level() != rinch_core::element::WindowLevel::Normal)
    }

    /// Take a title `set_window_title` stored (#1770) by a document `owns`
    /// answers true for (#2416: this window's) into `self.title`, so a window
    /// created later (or re-created by `show_window`) has it, and set it on
    /// the live window.
    pub(super) fn take_stored_title(&mut self, owns: impl Fn(Option<u64>) -> bool) {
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
    fn requested_position(&self) -> Option<RequestedPosition> {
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
    fn begin_appearance(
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

    pub(super) fn create_window(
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

        // Request initial draw
        self.window.as_ref().unwrap().request_redraw();
    }

    /// Hide the window by destroying the OS window and GPU surface.
    ///
    /// On Wayland, `set_visible(false)` is a no-op, so we must destroy the
    /// actual winit Window (which destroys the xdg_toplevel) to make it
    /// disappear. The app state and DOM are preserved.
    pub(super) fn hide_window(&mut self, native_menu: Option<&crate::menu::NativeMenuBar>) {
        // Changes staged for a surface that is going: the props and the saved
        // geometry already hold them for the next one (#2464), and a staged
        // size goes into the saved geometry below.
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
        if let Some(mut renderer) = self.renderer.take() {
            renderer.detach_surface();
            self.parked_renderer = Some(renderer);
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
    pub(super) fn show_window(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        native_menu: Option<&crate::menu::NativeMenuBar>,
    ) {
        if self.window.is_some() {
            return; // Already visible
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

        self.repaint_whole_after_show();
        self.prepared = None;
        self.window.as_ref().unwrap().request_redraw();
    }

    /// List this window's counters in `rinch::perf::windows` (#2657), the
    /// main window's or (`main` false) another's, whose `RINCH_PERF` lines
    /// then name it.
    pub(super) fn register_perf(&self, main: bool) {
        if let Some(doc) = &self.app.doc {
            crate::window_perf::register(self.handle, main, self.app.window_props.as_ref(), doc);
        }
    }

    /// What a show asks of the document (`show_window`): a full repaint of
    /// the existing DOM on a new surface, which nothing named. A prepared
    /// window's is painted from what the preparation left (#2633).
    pub(super) fn repaint_whole_after_show(&mut self) {
        self.app.mark_scene_dirty();
    }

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
    pub(super) fn prepare_hidden(&mut self, scale: Option<f64>) {
        self.prepare_hidden_as(super::renderer::resolved(), scale);
    }

    /// [`Self::prepare_hidden`] for the renderer `choice`, at `scale` (the
    /// app's) or else the [`likely_scale`](Self::likely_scale).
    pub(super) fn prepare_hidden_as(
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
    pub(super) fn keep_prepared(&mut self) {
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
    pub(super) fn initial_surface_scale(&self, first_appearance: bool) -> f64 {
        self.initial_surface_scale_or(first_appearance, self.app.device_pixel_ratio)
    }

    /// [`Self::initial_surface_scale`], with `document_scale` (zoom
    /// included) standing in for its document's scale where it would read
    /// that: a second window's document is not mounted yet when its mount
    /// scale is chosen, so its own scale is the unset 1.0, and the window
    /// that opens it gives its scale instead (#2886).
    pub(super) fn initial_surface_scale_or(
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
    pub(super) fn hidden_size(&self, scale: f64) -> (u32, u32) {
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
    pub(super) fn laid_out_size(&self) -> Option<(u32, u32)> {
        let viewport = self.app.doc.as_ref()?.borrow().tree.viewport;
        (viewport.width > 0.0 && viewport.height > 0.0).then(|| {
            (
                viewport.width.round() as u32,
                viewport.height.round() as u32,
            )
        })
    }

    /// [`Self::prepare_hidden`]'s GPU half: `false` when the window will not
    /// present on the GPU (software chosen, a CPU adapter declined, or the
    /// GPU would not start and the choice falls back), and the software
    /// renderer is prepared instead.
    #[cfg(feature = "gpu-renderer")]
    fn prepare_gpu(
        &mut self,
        choice: super::renderer::Renderer,
        scale: f64,
        size: (u32, u32),
    ) -> bool {
        use super::renderer::tries_gpu;
        let configured = super::desktop::gpu_init_installed();
        if !tries_gpu(choice, configured) {
            return false;
        }
        let physical = (
            (size.0 as f64 * scale).round() as u32,
            (size.1 as f64 * scale).round() as u32,
        );
        let mut renderer = match self.parked_renderer.take() {
            Some(renderer) => renderer,
            None => match self.start_offscreen_with(
                std::time::Instant::now(),
                choice,
                configured,
                |_| WgpuRenderer::try_new_offscreen(physical.0, physical.1, choice),
            ) {
                OffscreenStart::Built(renderer) => {
                    self.note_renderer_built(true);
                    renderer
                }
                OffscreenStart::Software => return false,
                OffscreenStart::Nothing | OffscreenStart::Waits => return true,
            },
        };
        renderer.size_detached(physical.0, physical.1);
        self.renderer = Some(renderer);
        let painted = self.paint_gpu_at(scale, size);
        self.parked_renderer = self.renderer.take();
        if let Err(e) = painted {
            tracing::warn!("rinch: preparing the hidden window failed: {e}");
        }
        true
    }

    /// The renderer [`Self::prepare_gpu`] builds for a hidden window with no
    /// renderer parked, made by `build`, and what the preparation does when
    /// the GPU will not start: within a device loss's recovery (#2824, as
    /// [`Self::start_renderer_with`] for a show), the window waits for the
    /// rebuild ([`Self::awaits_gpu`]), which builds its renderer on the new
    /// device and prepares it again; otherwise the startup rule decides: it
    /// prepares with software where the show would fall back to it, and
    /// prepares nothing where the show would panic (the show says so then).
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn start_offscreen_with<R>(
        &mut self,
        now: std::time::Instant,
        choice: super::renderer::Renderer,
        configured: bool,
        build: impl FnOnce(&mut Self) -> Result<R, super::desktop::GpuStartError>,
    ) -> OffscreenStart<R> {
        use super::desktop::GpuStartError;
        use super::renderer::{OnGpuFailure, on_gpu_failure};
        match build(self) {
            Ok(renderer) => OffscreenStart::Built(renderer),
            Err(GpuStartError::DeclinedCpuAdapter(_)) => OffscreenStart::Software,
            Err(e) if super::device_loss::gpu_recovering(now) => {
                tracing::info!(
                    "rinch: no GPU renderer yet after the device loss ({e}); the prepared window \
                     waits for the device"
                );
                self.awaits_gpu = true;
                OffscreenStart::Waits
            }
            Err(e) => {
                tracing::warn!("rinch: the GPU renderer could not be prepared ({e})");
                match on_gpu_failure(choice, configured) {
                    OnGpuFailure::FallBack => OffscreenStart::Software,
                    OnGpuFailure::Panic => OffscreenStart::Nothing,
                }
            }
        }
    }

    /// The GPU renderer for `window` ([`start_gpu_renderer`]): the one kept
    /// from the hidden window when there is one and it presents to `window`
    /// (#2545), else a new one; and whether a new one was built.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn start_gpu_renderer(
        &mut self,
        window: &dyn winit::window::Window,
        transparent: bool,
    ) -> (Option<WgpuRenderer>, bool) {
        self.start_renderer_with(
            std::time::Instant::now(),
            |w| w.try_start_gpu_renderer(window, transparent),
            |w| {
                let parked = w.parked_renderer.take();
                start_gpu_renderer(window, transparent, parked)
            },
            (None, false),
        )
    }

    /// Start a renderer with `startup` (the startup rule), except within a
    /// device loss's recovery (#1788, [`super::device_loss::gpu_recovering`]):
    /// a window shown or made then (a tray app's window, DevTools) tries with
    /// `try_start`, and one whose GPU will not start yet answers `waiting`
    /// and waits for the rebuild ([`Self::awaits_gpu`]) instead of panicking
    /// or falling back to software for good.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn start_renderer_with<R>(
        &mut self,
        now: std::time::Instant,
        try_start: impl FnOnce(&mut Self) -> Result<R, String>,
        startup: impl FnOnce(&mut Self) -> R,
        waiting: R,
    ) -> R {
        if !super::device_loss::gpu_recovering(now) {
            return startup(self);
        }
        match try_start(self) {
            Ok(started) => started,
            Err(e) => {
                tracing::info!(
                    "rinch: no GPU renderer yet after the device loss ({e}); the window waits \
                     for the device"
                );
                self.awaits_gpu = true;
                waiting
            }
        }
    }

    /// [`Self::start_gpu_renderer`] that answers a GPU that would not start
    /// with its error instead of the startup rule (a fallback to software,
    /// or a panic): for the rebuild after a device loss (#1788), which tries
    /// again while a driver reset settles.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn try_start_gpu_renderer(
        &mut self,
        window: &dyn winit::window::Window,
        transparent: bool,
    ) -> Result<(Option<WgpuRenderer>, bool), String> {
        let parked = self.parked_renderer.take();
        try_start_gpu_renderer(window, transparent, parked).map_err(|(e, _)| e)
    }

    /// Count a renderer [`Self::start_gpu_renderer`] built in
    /// `gpu_renderers_built` (a no-op before the document is mounted).
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn note_renderer_built(&self, built: bool) {
        if built {
            self.app
                .perf_add(rinch_dom::perf::Counter::GpuRenderersBuilt, 1);
        }
    }

    /// Take the main window's new renderer (`None`: it presents with
    /// software), note what it does with vsync on and off, and publish what
    /// it does now (#2095): the GPU renderer's surface says; the software
    /// renderer has no present mode to switch.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn renderer_started(&mut self, mut renderer: Option<WgpuRenderer>) {
        if let Some(r) = renderer.as_mut() {
            // The main window hands its frames to `on_frame_composited`
            // (#2215); the DevTools window's renderer is made elsewhere, and
            // a second window's keeps its own.
            r.hands_over_frames = !self.app.own_window_facts;
        }
        self.renderer = renderer;
        self.note_renderer_pacing();
    }

    /// [`Self::renderer_started`]'s second half; a build without `gpu-renderer` has
    /// only the software renderer, and calls it alone.
    fn note_renderer_pacing(&mut self) {
        #[cfg(feature = "gpu-renderer")]
        let outcomes = self
            .renderer
            .as_ref()
            .map_or(crate::window::PacingOutcomes::UNSUPPORTED, |r| {
                r.pacing_outcomes()
            });
        #[cfg(not(feature = "gpu-renderer"))]
        let outcomes = crate::window::PacingOutcomes::UNSUPPORTED;
        self.pacing = Some(outcomes);
        // `rinch::window::vsync` describes the main window's surface.
        if !self.app.own_window_facts {
            crate::window::publish_pacing(self.pacing);
        }
    }
}

impl RinchRuntime {
    /// [`ShellWindow::keep_prepared`] for every window, at the end of each
    /// turn of the event loop, before the turn's own work.
    pub(super) fn keep_prepared(&mut self) {
        for role in self.roles() {
            if role != WindowRole::DevTools {
                self.w(role).keep_prepared();
            }
        }
    }

    /// Create the main window ([`ShellWindow::create_window`]), with the
    /// app's native menu bar.
    pub(super) fn create_window(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.main
            .create_window(event_loop, self.native_menu.as_ref());
    }

    /// Hide the main window ([`ShellWindow::hide_window`]), taking the native
    /// menu bar off it.
    pub(super) fn hide_window(&mut self) {
        self.main.hide_window(self.native_menu.as_ref());
    }

    /// Show the main window again ([`ShellWindow::show_window`]), with the
    /// native menu bar.
    pub(super) fn show_window(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.main.show_window(event_loop, self.native_menu.as_ref());
    }

    /// Apply `rinch::window::set_vsync` (#2095) to every GPU surface this
    /// runtime presents to — the main window's, the DevTools window's and
    /// every other window's, so a window repainting beside an uncapped main
    /// window does not pace the loop to its refresh — publish what the main
    /// window's does, and redraw them all, so the new mode takes effect without waiting for
    /// something else to ask for a frame. Each surface is configured at its
    /// next present ([`WgpuRenderer::set_vsync`]).
    pub(super) fn apply_vsync(&mut self) {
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

/// The scale of the output with id `id` among `outputs`, else the one named
/// `name`, else of the first one listed (#2633, [`ShellWindow::likely_scale`]);
/// `None` with none listed.
fn likely_output_scale(
    outputs: &[crate::outputs::Output],
    id: Option<crate::outputs::OutputId>,
    name: Option<&str>,
) -> Option<f64> {
    id.and_then(|id| outputs.iter().find(|o| o.id == id))
        .or_else(|| name.and_then(|n| outputs.iter().find(|o| o.name.as_deref() == Some(n))))
        .or(outputs.first())
        .map(|o| o.scale)
}

/// Whether the app's window starts hidden: `WindowProps::visible` is `false`
/// (issue #1520). Absent props mean a visible window.
fn starts_hidden(props: Option<&rinch_core::element::WindowProps>) -> bool {
    props.is_some_and(|p| !p.visible)
}

/// `attrs` made at a content-sized window's content size, when it has one
/// (#2552). The content's size is in CSS px; winit's logical size is the
/// display's, which the app's `zoom` makes larger (as `follow_content_size`
/// asks), so the first buffer is the content's size at the zoomed scale.
pub(super) fn with_content_size(
    attrs: WindowAttributes,
    size: Option<(u32, u32)>,
    zoom: f64,
) -> WindowAttributes {
    match size {
        Some((width, height)) => {
            attrs.with_surface_size(LogicalSize::new(width as f64 * zoom, height as f64 * zoom))
        }
        None => attrs,
    }
}

/// The first creation's attributes for a hidden start (#1520): `visible:
/// false` whatever the overlay steps (#1519) chose. That window only sizes the
/// root and is destroyed before anything is presented (X11 and Windows honour
/// `with_visible(false)`; Wayland maps no toplevel until a buffer is attached,
/// and none ever is). The overlay steps' own creation visibility is about the
/// window `show_window` makes later — on macOS a non-activating panel is
/// created *visible*, since a hidden-then-`set_visible` show would make it key —
/// and that re-creation takes the overlay attributes unchanged. A start that
/// is not hidden is left exactly as the overlay steps built it.
fn hidden_start_attributes(attrs: WindowAttributes, hidden: bool) -> WindowAttributes {
    if hidden {
        attrs.with_visible(false)
    } else {
        attrs
    }
}

/// Whether `can_create_surfaces` creates the main window: only when there is
/// none **and** nothing is mounted. A mounted document with no window was
/// hidden on purpose (started hidden, #1520, or sent to the tray), and
/// creating the window here would mount the root a second time.
pub(super) fn creates_window_on_surfaces(has_window: bool, mounted: bool) -> bool {
    !has_window && !mounted
}

#[cfg(test)]
mod hidden_start_tests {
    use super::*;
    use rinch_core::element::WindowProps;

    /// #1520: `visible: false` starts hidden; the default and absent props
    /// do not.
    #[test]
    fn only_visible_false_starts_hidden() {
        assert!(!starts_hidden(None));
        assert!(!starts_hidden(Some(&WindowProps::default())));
        assert!(starts_hidden(Some(&WindowProps {
            visible: false,
            ..Default::default()
        })));
    }

    /// #1520 with #1519: a hidden start creates its sizing window invisible
    /// even where the overlay steps would create it visible (a macOS
    /// non-activating panel), and leaves every other start as the steps built
    /// it — an ordinary window visible, an X11 overlay created hidden.
    #[test]
    fn a_hidden_start_overrides_the_overlay_visibility_and_nothing_else() {
        use super::overlay_window::{Backend, WindowSteps, apply_to_attributes};
        let panel = WindowProps {
            non_activating: true,
            ..Default::default()
        };
        let mac = WindowSteps::plan(&panel, false, Backend::MacOs);
        let built = || {
            apply_to_attributes(
                WindowAttributes::default(),
                mac,
                Backend::MacOs,
                None,
                None,
                None,
                None,
                None,
            )
        };
        assert!(built().visible, "the macOS panel itself is created visible");
        assert!(!hidden_start_attributes(built(), true).visible);
        assert!(
            !hidden_start_attributes(built(), true).active,
            "the steps' other attributes stay"
        );
        assert!(hidden_start_attributes(built(), false).visible);
        let x11 = WindowSteps::plan(&panel, false, Backend::X11);
        let x11_attrs = apply_to_attributes(
            WindowAttributes::default(),
            x11,
            Backend::X11,
            None,
            None,
            None,
            None,
            None,
        );
        assert!(
            !hidden_start_attributes(x11_attrs, false).visible,
            "the X11 overlay is created hidden as before"
        );
        assert!(hidden_start_attributes(WindowAttributes::default(), false).visible);
    }

    /// #1520: after a hidden start the document is mounted and the window
    /// gone, and a later `can_create_surfaces` must not create (and mount)
    /// again. Only the first call, with nothing mounted, creates one.
    #[test]
    fn surfaces_create_the_window_only_before_anything_is_mounted() {
        assert!(creates_window_on_surfaces(false, false), "first start");
        assert!(
            !creates_window_on_surfaces(false, true),
            "hidden start or tray: mounted, no window"
        );
        assert!(!creates_window_on_surfaces(true, true), "already shown");
    }
}

// ── Renderer choice ──────────────────────────────────────────────────────────

/// What a hidden window's preparation does for a GPU renderer it has none of
/// ([`ShellWindow::start_offscreen_with`]).
#[cfg(feature = "gpu-renderer")]
#[derive(Debug, PartialEq)]
pub(super) enum OffscreenStart<R> {
    /// The renderer, built: the frame is prepared with it.
    Built(R),
    /// Prepare with the software renderer.
    Software,
    /// Prepare nothing: the show would panic, and says so then.
    Nothing,
    /// Prepare nothing yet: within a device loss's recovery the window waits
    /// for the rebuild, which prepares it on the new device (#2824).
    Waits,
}

/// How soon the loop looks again for Vello's counters of a frame the GPU has
/// not finished (#2071): half a 60 Hz frame. A window that overflowed is drawn
/// again this much after the GPU finishes, at the worst.
#[cfg(feature = "gpu-renderer")]
pub(super) const VELLO_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(8);

/// The GPU renderer for `window`, or `None` to present with software: when
/// software was chosen (and the app did not configure the GPU device itself,
/// see `renderer::tries_gpu`), or when the GPU would not start under
/// [`Renderer::Auto`](super::renderer::Renderer::Auto), a software adapter
/// included (`renderer::adapter_use`, #2436). Also records which one
/// presents (`renderer::gpu_presenting`) and logs it. `parked`, the renderer
/// a hidden window had, presents to `window` when it can (#2545), and a new
/// one is built only when it cannot; the `bool` says whether one was built.
///
/// # Panics
///
/// When the GPU would not start and the choice does not allow a fallback
/// (`Renderer::Gpu`, or a device the app configured itself).
#[cfg(feature = "gpu-renderer")]
fn start_gpu_renderer(
    window: &dyn winit::window::Window,
    transparent: bool,
    parked: Option<WgpuRenderer>,
) -> (Option<WgpuRenderer>, bool) {
    use super::renderer::{OnGpuFailure, on_gpu_failure, set_gpu_presenting};
    match try_start_gpu_renderer(window, transparent, parked) {
        Ok(started) => started,
        Err((e, choice)) => match on_gpu_failure(choice, super::desktop::gpu_init_installed()) {
            OnGpuFailure::FallBack => {
                set_gpu_presenting(false);
                tracing::warn!(
                    "rinch: the GPU renderer could not start ({e}); presenting with the \
                     software renderer"
                );
                (None, false)
            }
            OnGpuFailure::Panic => panic!("{e}"),
        },
    }
}

/// [`start_gpu_renderer`] up to the startup rule: a GPU that would not start
/// is the error, with the renderer choice the rule is applied to.
#[cfg(feature = "gpu-renderer")]
fn try_start_gpu_renderer(
    window: &dyn winit::window::Window,
    transparent: bool,
    parked: Option<WgpuRenderer>,
) -> Result<(Option<WgpuRenderer>, bool), (String, super::renderer::Renderer)> {
    use super::desktop::GpuStartError;
    use super::renderer::{resolved, set_gpu_presenting, tries_gpu};

    let choice = resolved();
    if !tries_gpu(choice, super::desktop::gpu_init_installed()) {
        set_gpu_presenting(false);
        tracing::info!("rinch: presenting with the software renderer (chosen)");
        return Ok((None, false));
    }
    let size = window.surface_size();
    // A window shown again presents with the renderer its hidden window had
    // (#2545), on a surface made for this one.
    if let Some(mut gpu) = parked {
        match gpu.attach_window(window, size.width, size.height, transparent) {
            Ok(()) => {
                set_gpu_presenting(true);
                return Ok((Some(gpu), false));
            }
            Err(e) => tracing::warn!(
                "rinch: the GPU renderer kept from the hidden window cannot present to the \
                 new one ({e}); building a new renderer"
            ),
        }
    }
    let gpu = match WgpuRenderer::try_new_for(
        window,
        size.width.max(1),
        size.height.max(1),
        transparent,
        choice,
    ) {
        Ok(gpu) => {
            set_gpu_presenting(true);
            Some(gpu)
        }
        Err(GpuStartError::DeclinedCpuAdapter(adapter)) => {
            set_gpu_presenting(false);
            tracing::warn!("{}", super::renderer::declined_adapter_warning(&adapter));
            None
        }
        Err(e) => return Err((e.to_string(), choice)),
    };
    let built = gpu.is_some();
    Ok((gpu, built))
}

#[cfg(test)]
mod layer_drag_tests {
    use super::*;
    use rinch_core::element::WindowProps;

    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }

    /// The runtime's half of a layer drag (#1523), with no window: each
    /// pointer position is followed against where the compositor has the
    /// surface, which only `layer_moved` changes. The compositor here holds
    /// `lag` margin commits before it processes the oldest and reports it.
    fn drag(lag: usize) -> (f64, f64) {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        let start = (80.0, 60.0);
        let grab = (16.0, 22.0);
        let mut layer = LayerState::new(Some(start));
        layer.gesture = Some(Gesture::start(GestureKind::Move, grab, start, (84.0, 84.0)));
        runtime.main.layer = Some(layer);
        let mut origin = start;
        let mut commits = std::collections::VecDeque::new();
        let mut pointer = (start.0 + grab.0, start.1 + grab.1);
        for _ in 0..60 {
            pointer = (pointer.0 + 10.0, pointer.1 + 6.0);
            let before = runtime.main.layer.unwrap().position;
            let resize = runtime
                .main
                .follow_layer_gesture((pointer.0 - origin.0, pointer.1 - origin.1));
            assert_eq!(resize, Some(None), "a move asks for no size");
            let after = runtime.main.layer.unwrap().position;
            if after != before {
                commits.push_back(after.unwrap());
            }
            while commits.len() > lag {
                origin = commits.pop_front().unwrap();
                runtime.main.layer_moved((origin.0 as i32, origin.1 as i32));
            }
        }
        while let Some(o) = commits.pop_front() {
            origin = o;
            runtime.main.layer_moved((o.0 as i32, o.1 as i32));
        }
        assert_eq!(runtime.main.layer.unwrap().position, Some(origin));
        origin
    }

    #[test]
    fn a_layer_drag_lands_under_the_pointer_at_every_lag() {
        for lag in [0, 1, 4, 60] {
            assert_eq!(drag(lag), (680.0, 420.0), "lag {lag}");
        }
    }

    #[test]
    fn no_gesture_follows_nothing() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        assert_eq!(
            runtime.main.follow_layer_gesture((5.0, 5.0)),
            None,
            "no layer"
        );
        runtime.main.layer = Some(LayerState::new(Some((10.0, 10.0))));
        assert_eq!(
            runtime.main.follow_layer_gesture((5.0, 5.0)),
            None,
            "no gesture"
        );
        assert_eq!(runtime.main.layer.unwrap().position, Some((10.0, 10.0)));
    }

    #[test]
    fn a_layer_resize_asks_for_its_size() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        let mut layer = LayerState::new(Some((100.0, 100.0)));
        layer.gesture = Some(Gesture::start(
            GestureKind::Resize(rinch_platform::ResizeDirection::East),
            (84.0, 40.0),
            (100.0, 100.0),
            (84.0, 84.0),
        ));
        runtime.main.layer = Some(layer);
        assert_eq!(
            runtime.main.follow_layer_gesture((94.0, 40.0)),
            Some(Some((94.0, 84.0)))
        );
    }

    fn bar_props() -> WindowProps {
        use rinch_core::element::{LayerAnchor, LayerAxes, LayerExclusiveZone, LayerSurface};
        WindowProps {
            height: 32,
            wayland_layer: Some(LayerSurface {
                anchor: LayerAnchor::BOTTOM | LayerAnchor::LEFT | LayerAnchor::RIGHT,
                exclusive_zone: LayerExclusiveZone::Reserve(32),
                compositor_size: LayerAxes::WIDTH,
                ..Default::default()
            }),
            // The shorthand would give a top-left overlay; the surface wins.
            non_activating: true,
            x: Some(40),
            y: Some(50),
            ..Default::default()
        }
    }

    /// An app's own layer surface (#2413) is placed by its anchors and
    /// margins: no move or resize gesture starts on it, and a position set
    /// on it re-anchors nothing. The request is taken (`true`), so it does
    /// not fall through to the compositor's move either.
    #[test]
    fn an_app_placed_layer_surface_takes_no_gesture_and_no_position() {
        let mut runtime = RinchRuntime::new("t", 800, 32, component, &[]);
        runtime.main.app.window_props = Some(bar_props());
        runtime
            .main
            .take_surface_kind(WindowSurfaceKind::LayerShell, true);
        assert_eq!(runtime.main.layer, Some(LayerState::app_placed()));
        assert!(runtime.main.start_layer_gesture(GestureKind::Move));
        assert!(
            runtime
                .main
                .start_layer_gesture(GestureKind::Resize(rinch_platform::ResizeDirection::West))
        );
        assert_eq!(runtime.main.layer.unwrap().gesture, None);
        runtime.main.place_layer((300.0, 200.0));
        assert_eq!(runtime.main.layer.unwrap().position, None);
        assert_eq!(
            runtime.main.saved_geometry.position, None,
            "x/y are not its margins"
        );
    }

    /// An overlay keeps its gestures and its position, as before #2413.
    #[test]
    fn an_overlay_layer_surface_keeps_its_position() {
        let mut runtime = RinchRuntime::new("t", 800, 32, component, &[]);
        runtime.main.app.window_props = Some(WindowProps {
            wayland_layer: None,
            ..bar_props()
        });
        runtime
            .main
            .take_surface_kind(WindowSurfaceKind::LayerShell, true);
        let layer = runtime.main.layer.unwrap();
        assert!(!layer.app_placed);
        assert_eq!(layer.position, Some((40.0, 50.0)));
    }

    /// GNOME (no layer shell): the window asked for a layer surface and got
    /// an ordinary toplevel. The decision is the layer role, its check warns,
    /// and the toplevel keeps no layer state, so moves and resizes go to the
    /// compositor as for any window.
    #[test]
    fn without_layer_shell_an_explicit_surface_is_an_ordinary_toplevel() {
        use super::overlay_window::{AfterCreate, WindowSteps, after_create_actions};
        let props = bar_props();
        let steps = WindowSteps::plan(&props, false, Backend::Wayland);
        assert!(steps.wayland_layer);
        assert!(!steps.wayland_unsupported);
        assert!(after_create_actions(steps, false).contains(&AfterCreate::CheckLayerShell));
        let mut runtime = RinchRuntime::new("t", 800, 32, component, &[]);
        runtime.main.app.window_props = Some(props);
        runtime
            .main
            .take_surface_kind(WindowSurfaceKind::Toplevel, true);
        assert_eq!(runtime.main.layer, None);
        assert!(!runtime.main.start_layer_gesture(GestureKind::Move));
    }

    #[test]
    fn only_a_transparent_window_gets_a_blending_gpu_surface() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        assert!(!runtime.main.gpu_surface_transparent());
        runtime.main.app.window_props = Some(WindowProps {
            transparent: true,
            ..Default::default()
        });
        assert!(runtime.main.gpu_surface_transparent());
    }
}

/// A `WindowProps::x`/`y` the window can be reached at.
#[derive(Debug, Clone, PartialEq)]
struct RequestedPosition {
    /// As asked, logical pixels: what an app reads back.
    logical: (f64, f64),
    /// What winit is given.
    at: Position,
    /// The monitor it was read in the scale of, by name.
    monitor: Option<String>,
}

/// The platform's name for the monitor `window` is on (whose scale it has):
/// exactly what `MonitorHandle::name` answers, so a name published with a
/// position finds the same monitor in `connected_monitors`.
fn monitor_name(window: &dyn winit::window::Window) -> Option<String> {
    window
        .current_monitor()
        .and_then(|m| m.name().map(|n| n.into_owned()))
}

/// #1884: the runtime's half of bringing a window back — the requested
/// position filtered by reachability, a saved one dropped at a show, the
/// creation geometry published on a first appearance (a hidden start's
/// first show included), and readings taken through the maximize wait.
#[cfg(test)]
mod window_restore_tests {
    use super::window_geometry::{MonitorRect, WindowReading, published_test_guard};
    use super::*;
    use crate::windows::{WindowRestore, current_window_restore};
    use rinch_core::element::WindowProps;
    use winit::dpi::{PhysicalPosition, PhysicalSize};

    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }

    fn one_monitor() -> Vec<MonitorRect> {
        vec![MonitorRect {
            position: PhysicalPosition::new(0, 0),
            size: PhysicalSize::new(1920, 1080),
            scale: 1.0,
            name: None,
        }]
    }

    fn runtime(props: WindowProps) -> RinchRuntime {
        build_runtime(
            component,
            &WindowProps {
                width: 800,
                height: 600,
                ..props
            },
            None,
            &[],
        )
    }

    fn attributes(runtime: &mut RinchRuntime, first_appearance: bool) -> WindowAttributes {
        let steps = runtime.main.main_window_steps(Backend::X11, true);
        runtime
            .main
            .main_window_attributes(steps, Backend::X11, false, first_appearance)
    }

    /// #2095's runtime wiring, without a surface: a renderer that starts
    /// publishes what it does (software: `Unsupported`), `apply_vsync`
    /// publishes the request against it, hiding and shutting down return to
    /// `Pending`.
    #[test]
    fn the_runtime_publishes_its_windows_pacing_2095() {
        use crate::window::{Presentation, presentation, set_vsync};
        let _lock = crate::window::VSYNC_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_vsync(true);
        crate::window::publish_pacing(None);
        let mut rt = runtime(WindowProps::default());
        assert_eq!(presentation(), Presentation::Pending);

        // The software renderer (no GPU renderer started).
        #[cfg(feature = "gpu-renderer")]
        rt.main.renderer_started(None);
        #[cfg(not(feature = "gpu-renderer"))]
        rt.main.note_renderer_pacing();
        assert_eq!(presentation(), Presentation::Unsupported);
        assert_eq!(set_vsync(false), Presentation::Unsupported);

        // A GPU surface with Mailbox, as `pacing_outcomes` reports one.
        rt.main.pacing = Some(crate::window::PacingOutcomes {
            on: Presentation::Vsync,
            off: Presentation::Mailbox,
        });
        rt.apply_vsync();
        assert_eq!(presentation(), Presentation::Mailbox, "off, as applied");

        rt.hide_window();
        assert_eq!(presentation(), Presentation::Pending, "hidden");
        assert_eq!(set_vsync(true), Presentation::Pending);

        rt.main.pacing = Some(crate::window::PacingOutcomes::UNSUPPORTED);
        crate::window::publish_pacing(rt.main.pacing);
        drop(rt);
        assert_eq!(set_vsync(true), Presentation::Pending, "shut down");
        crate::window::publish_pacing(None);
    }

    impl RinchRuntime {
        fn take_reading_unnamed(&mut self, r: WindowReading) {
            self.main.take_reading(r, None);
        }
    }

    fn reading(maximized: bool, pos: (i32, i32), size: (u32, u32)) -> WindowReading {
        WindowReading {
            maximized,
            minimized: false,
            scale: 1.0,
            position: Some(PhysicalPosition::new(pos.0, pos.1)),
            surface: PhysicalSize::new(size.0, size.1),
        }
    }

    /// The tray-app path: `visible: false` + `maximized: true`. The first
    /// show is the first appearance, so it publishes the geometry the window
    /// is created with; without it the restore answered the maximized size
    /// and no position (Windows maximizes at creation, so the first reading
    /// is already maximized).
    #[test]
    fn a_hidden_start_publishes_the_restore_geometry_at_its_first_show() {
        let _guard = published_test_guard();
        let mut rt = runtime(WindowProps {
            visible: false,
            maximized: true,
            x: Some(100),
            y: Some(80),
            ..Default::default()
        });
        assert!(
            !rt.main.begin_appearance(one_monitor(), false),
            "the sizing window"
        );
        assert_eq!(current_window_restore(), None, "nothing on screen yet");
        assert!(
            rt.main.begin_appearance(one_monitor(), true),
            "the first show"
        );
        let attrs = attributes(&mut rt, true);
        assert!(attrs.maximized);
        assert_eq!(
            attrs.position,
            Some(Position::Physical(PhysicalPosition::new(100, 80)))
        );
        rt.main.maximize_wait =
            window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
        rt.take_reading_unnamed(reading(true, (0, 0), (1920, 1050)));
        assert_eq!(
            current_window_restore(),
            Some(WindowRestore {
                position: Some((100.0, 80.0)),
                size: (800.0, 600.0),
                maximized: true,
                monitor: None,
            })
        );
        // A later show is no first appearance and publishes nothing new.
        rt.main.shown_once = true;
        assert!(!rt.main.begin_appearance(one_monitor(), true));
    }

    /// X11: the window manager maximizes later, and a resize can come while
    /// the window does not say it is maximized yet. The restore keeps the
    /// creation geometry and `maximized: true`.
    #[test]
    fn a_resize_before_the_maximize_is_reported_is_not_the_restore_geometry() {
        let _guard = published_test_guard();
        let mut rt = runtime(WindowProps {
            maximized: true,
            x: Some(100),
            y: Some(80),
            ..Default::default()
        });
        assert!(rt.main.begin_appearance(one_monitor(), true));
        let attrs = attributes(&mut rt, true);
        rt.main.maximize_wait =
            window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
        rt.take_reading_unnamed(reading(false, (100, 80), (800, 600)));
        rt.take_reading_unnamed(reading(false, (0, 0), (1920, 1050)));
        assert_eq!(
            current_window_restore(),
            Some(WindowRestore {
                position: Some((100.0, 80.0)),
                size: (800.0, 600.0),
                maximized: true,
                monitor: None,
            })
        );
        assert_eq!(
            rt.main.saved_geometry.size, None,
            "no normal geometry recorded"
        );
    }

    /// `WindowProps::x`/`y` out of reach (a monitor unplugged since it was
    /// saved) is not given to winit; in reach it is.
    #[test]
    fn a_requested_position_out_of_reach_is_left_to_the_system() {
        let _guard = published_test_guard();
        let mut gone = runtime(WindowProps {
            x: Some(5000),
            y: Some(100),
            ..Default::default()
        });
        gone.main.begin_appearance(one_monitor(), true);
        assert_eq!(gone.main.requested_position(), None);
        assert_eq!(attributes(&mut gone, true).position, None);
        assert_eq!(current_window_restore().and_then(|r| r.position), None);
    }

    /// And one in reach is, in desktop pixels, and is what the restore
    /// answers.
    #[test]
    fn a_requested_position_in_reach_is_taken() {
        let _guard = published_test_guard();
        let mut here = runtime(WindowProps {
            x: Some(300),
            y: Some(200),
            ..Default::default()
        });
        here.main.begin_appearance(one_monitor(), true);
        assert_eq!(
            attributes(&mut here, true).position,
            Some(Position::Physical(PhysicalPosition::new(300, 200)))
        );
        assert_eq!(
            current_window_restore().and_then(|r| r.position),
            Some((300.0, 200.0))
        );
    }

    /// A show after a hide drops a saved position out of reach on the
    /// monitors connected now, and keeps one in reach.
    #[test]
    fn a_show_drops_a_saved_position_out_of_reach() {
        let _guard = published_test_guard();
        let mut rt = runtime(WindowProps::default());
        rt.main.shown_once = true;
        let gone = Position::Physical(PhysicalPosition::new(5000, 100));
        rt.main.saved_geometry.position = Some(gone);
        assert!(!rt.main.begin_appearance(one_monitor(), true));
        assert_eq!(rt.main.saved_geometry.position, None);

        let kept = Position::Physical(PhysicalPosition::new(300, 200));
        rt.main.saved_geometry.position = Some(kept);
        rt.main.begin_appearance(one_monitor(), true);
        assert_eq!(rt.main.saved_geometry.position, Some(kept));
        // With no saved size, the window's own size decides: 800 wide at
        // x = 1880 leaves 40 columns on screen.
        let sliver = Position::Physical(PhysicalPosition::new(1880, 200));
        rt.main.saved_geometry.position = Some(sliver);
        rt.main.begin_appearance(one_monitor(), true);
        assert_eq!(rt.main.saved_geometry.position, None);
    }

    /// #1884: `WindowProps::monitor` settles a mixed-scale position — A
    /// (scale 1) at x 0..1920, B (scale 2) at 1920..5760; (1050, 50) is on
    /// both — and the restore answers the monitor it was placed on.
    #[test]
    fn the_requested_monitor_places_the_window_and_is_published() {
        let _guard = published_test_guard();
        let mons = || {
            vec![
                MonitorRect {
                    position: PhysicalPosition::new(0, 0),
                    size: PhysicalSize::new(1920, 1080),
                    scale: 1.0,
                    name: Some("A".to_string()),
                },
                MonitorRect {
                    position: PhysicalPosition::new(1920, 0),
                    size: PhysicalSize::new(3840, 2160),
                    scale: 2.0,
                    name: Some("B".to_string()),
                },
            ]
        };
        let mut rt = runtime(WindowProps {
            x: Some(1050),
            y: Some(50),
            monitor: Some("B".to_string()),
            ..Default::default()
        });
        assert!(rt.main.begin_appearance(mons(), true));
        assert_eq!(
            attributes(&mut rt, true).position,
            Some(Position::Physical(PhysicalPosition::new(2100, 100)))
        );
        let restore = current_window_restore().unwrap();
        assert_eq!(
            (restore.position, restore.monitor.as_deref()),
            (Some((1050.0, 50.0)), Some("B"))
        );
    }

    /// A position the app sets while the window is hidden is on no monitor
    /// rinch can name: the published name goes with the old position.
    #[test]
    fn a_position_set_while_hidden_drops_the_monitor_name() {
        let _guard = published_test_guard();
        window_geometry::publish_window(
            None,
            &reading(false, (100, 80), (800, 600)),
            Some("A".to_string()),
        );
        assert_eq!(
            current_window_restore().unwrap().monitor.as_deref(),
            Some("A")
        );
        window_geometry::publish_hidden(None, Some((300.0, 200.0)), None);
        assert_eq!(current_window_restore().unwrap().monitor, None);
    }

    /// #1884 re-review (D1): the window manager never maximizes a window
    /// created maximized; it is dragged inside the grace and then left
    /// alone, so no event reads it again. The reading taken when the grace
    /// ends records the move and that it is not maximized; after it the
    /// wait has no deadline, so no timed wake is armed for it again.
    #[test]
    fn the_reading_at_the_end_of_the_grace_records_a_refused_maximize() {
        let _guard = published_test_guard();
        let mut rt = runtime(WindowProps {
            maximized: true,
            x: Some(100),
            y: Some(80),
            ..Default::default()
        });
        assert!(rt.main.begin_appearance(one_monitor(), true));
        let attrs = attributes(&mut rt, true);
        rt.main.maximize_wait =
            window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
        rt.take_reading_unnamed(reading(false, (100, 80), (800, 600)));
        rt.take_reading_unnamed(reading(false, (700, 400), (800, 600)));
        let restore = current_window_restore().unwrap();
        assert!(restore.maximized, "inside the grace: still waiting");
        assert!(rt.main.maximize_wait.deadline().is_some(), "a wake is due");
        rt.main
            .settle_maximize_wait_with(Some((reading(false, (700, 400), (800, 600)), None)));
        let restore = current_window_restore().unwrap();
        assert_eq!(
            (restore.maximized, restore.position),
            (false, Some((700.0, 400.0)))
        );
        assert_eq!(rt.main.maximize_wait.deadline(), None, "no wake after it");
        // A window that is not shown (or none) still ends the wait.
        rt.main.maximize_wait =
            window_geometry::MaximizeWait::after_create(&attrs, false, std::time::Instant::now());
        rt.main.window = None;
        rt.main.settle_maximize_wait();
        assert_eq!(rt.main.maximize_wait.deadline(), None);
    }
}

/// #2464: what the native events of a turn ask of a layer surface is staged,
/// in the order asked, for the turn's one commit. The commit itself, in
/// either order of the calls, is pinned live by
/// `tests/it/layer_one_commit_2464.rs`.
#[cfg(test)]
mod layer_commit_2464_tests {
    use super::*;
    use crate::shell::layer_shell::{LayerSet, LayerTurn, placement_sets};
    use rinch_core::element::{LayerAnchor, LayerExclusiveZone};

    fn component(scope: &mut RenderScope) -> NodeHandle {
        scope.create_element("div")
    }

    #[test]
    fn a_position_is_staged_for_the_turns_commit() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::new(Some((10.0, 10.0))));
        runtime.main.stage_layer_placement((200.0, 150.0));
        assert_eq!(
            runtime.main.pending_layer,
            placement_sets((200.0, 150.0)).to_vec()
        );
        // Placed as `place_layer` places it.
        assert_eq!(runtime.main.layer.unwrap().position, Some((200.0, 150.0)));
        assert_eq!(
            runtime.main.saved_geometry.position,
            Some(Position::Logical(LogicalPosition::new(200.0, 150.0)))
        );
        // Sent, so nothing is left for the next turn.
        runtime.main.flush_layer_changes();
        assert!(runtime.main.pending_layer.is_empty());
    }

    #[test]
    fn a_turns_changes_are_kept_in_the_order_asked() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::new(None));
        runtime.main.stage_layer_placement((40.0, 30.0));
        runtime.main.pending_layer.extend([
            LayerSet::Anchor(LayerAnchor::BOTTOM),
            LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(32)),
        ]);
        let mut wanted = placement_sets((40.0, 30.0)).to_vec();
        wanted.extend([
            LayerSet::Anchor(LayerAnchor::BOTTOM),
            LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(32)),
        ]);
        assert_eq!(runtime.main.pending_layer, wanted);
    }

    #[test]
    fn the_apps_own_surface_stages_no_position() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::app_placed());
        runtime.main.stage_layer_placement((200.0, 150.0));
        assert!(runtime.main.pending_layer.is_empty());
        assert_eq!(runtime.main.saved_geometry.position, None);
    }

    #[test]
    fn no_layer_surface_stages_nothing() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.stage_layer_placement((200.0, 150.0));
        assert!(runtime.main.pending_layer.is_empty());
    }

    #[test]
    fn hiding_drops_what_was_staged() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::new(None));
        runtime.main.stage_layer_placement((200.0, 150.0));
        runtime.hide_window();
        assert!(runtime.main.pending_layer.is_empty());
    }

    fn logical(w: f64, h: f64) -> Size {
        Size::Logical(LogicalSize::new(w, h))
    }

    fn panel_sets() -> Vec<LayerSet> {
        vec![
            LayerSet::Anchor(LayerAnchor::TOP),
            LayerSet::ExclusiveZone(LayerExclusiveZone::Reserve(60)),
        ]
    }

    /// The regression the live test found: the fork commits a layer
    /// surface's size request when it is made, so a size asked for at once
    /// and the layer changes sent at the drain's end were two commits. The
    /// size is staged, and the turn is one request, in either order.
    #[test]
    fn a_size_goes_in_the_turns_one_request_in_either_order() {
        for size_first in [true, false] {
            let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
            runtime.main.layer = Some(LayerState::app_placed());
            if size_first {
                assert!(runtime.main.stage_layer_size(logical(800.0, 60.0)));
                runtime.main.pending_layer.extend(panel_sets());
            } else {
                runtime.main.pending_layer.extend(panel_sets());
                assert!(runtime.main.stage_layer_size(logical(800.0, 60.0)));
            }
            assert_eq!(
                runtime.main.take_layer_turn(),
                LayerTurn::Changes(panel_sets(), Some(logical(800.0, 60.0))),
                "size first: {size_first}"
            );
            // All of it went in that one request.
            assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
        }
    }

    /// An overlay's position and size, in either order: one request.
    #[test]
    fn an_overlays_position_and_size_are_one_request() {
        for size_first in [true, false] {
            let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
            runtime.main.layer = Some(LayerState::new(Some((40.0, 30.0))));
            if size_first {
                runtime.main.stage_layer_size(logical(300.0, 120.0));
                runtime.main.stage_layer_placement((200.0, 150.0));
            } else {
                runtime.main.stage_layer_placement((200.0, 150.0));
                runtime.main.stage_layer_size(logical(300.0, 120.0));
            }
            assert_eq!(
                runtime.main.take_layer_turn(),
                LayerTurn::Changes(
                    placement_sets((200.0, 150.0)).to_vec(),
                    Some(logical(300.0, 120.0))
                ),
                "size first: {size_first}"
            );
        }
    }

    #[test]
    fn a_size_alone_is_a_size_request_and_the_newest_wins() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::app_placed());
        runtime.main.stage_layer_size(logical(800.0, 40.0));
        runtime.main.stage_layer_size(logical(800.0, 60.0));
        assert_eq!(
            runtime.main.take_layer_turn(),
            LayerTurn::Size(logical(800.0, 60.0))
        );
        assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
    }

    #[test]
    fn no_layer_surface_stages_no_size() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        assert!(!runtime.main.stage_layer_size(logical(300.0, 120.0)));
        assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
    }

    #[test]
    fn hiding_keeps_a_staged_size_for_the_next_surface() {
        let mut runtime = RinchRuntime::new("t", 800, 600, component, &[]);
        runtime.main.layer = Some(LayerState::app_placed());
        runtime.main.stage_layer_size(logical(800.0, 60.0));
        runtime.hide_window();
        assert_eq!(runtime.main.take_layer_turn(), LayerTurn::Nothing);
        assert_eq!(runtime.main.saved_geometry.size, Some(logical(800.0, 60.0)));
    }
}

#[cfg(all(test, software_shell))]
#[path = "prepare_2633_tests.rs"]
mod prepare_2633_tests;

#[cfg(all(test, software_shell))]
#[path = "prepare_2633_pixels_tests.rs"]
mod prepare_2633_pixels_tests;

#[cfg(test)]
#[path = "initial_scale_2652_tests.rs"]
mod initial_scale_2652_tests;

#[cfg(test)]
#[path = "layer_namespace_2821_tests.rs"]
mod layer_namespace_2821_tests;

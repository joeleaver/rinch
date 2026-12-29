//! The main window's layer-shell surface: its placement, staged changes, gestures and closing.

use super::*;

impl ShellWindow {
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
    /// for a window without props, and off Linux and the BSDs.
    pub(super) fn wayland_app_id(&self) -> Option<String> {
        self.app.window_props.as_ref().and_then(wayland_app_id_of)
    }

    /// The layer surface the window is made as: the app's own (#2413), or an
    /// overlay (#1523) placed by its margins (the saved position, or the
    /// requested one on a first appearance). Its namespace is the surface's
    /// own, else the window's app id (#2821), else `"rinch"`.
    pub(in crate::shell::rinch_runtime) fn layer_spec(&self, first_appearance: bool) -> LayerSpec {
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
    pub(super) fn note_surface_kind(
        &mut self,
        window: &dyn winit::window::Window,
        first_appearance: bool,
    ) {
        let kind = crate::shell::event_host::platform::surface_kind_of(window);
        crate::shell::layer_shell::publish_surface_kind(self.facts_key, kind);
        self.take_surface_kind(kind, first_appearance);
    }

    /// [`Self::note_surface_kind`] past the window: the layer-shell state
    /// for a window that got `kind` — none for a toplevel (on GNOME too, so
    /// moves and resizes go to the compositor), the app's own surface
    /// (#2413), or an overlay at its position.
    pub(super) fn take_surface_kind(&mut self, kind: WindowSurfaceKind, first_appearance: bool) {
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
    pub(super) fn publish_layer_position(&self) {
        if let Some(position) = self.layer.as_ref().and_then(|l| l.position) {
            window_geometry::publish_hidden(self.facts_key, Some(position), None);
        }
    }

    /// Move the live layer surface to `position` (logical, on its output),
    /// anchored top-left, now: what a move gesture does at each pointer
    /// move.
    pub(in crate::shell::rinch_runtime) fn place_layer(&mut self, position: (f64, f64)) {
        let placed = self.note_layer_placement(position);
        #[cfg(freedesktop)]
        if let Some(w) = self.window.as_ref().filter(|_| placed) {
            // Confirmed by a `WindowEvent::Moved` (`layer_moved`).
            crate::shell::event_host::platform::place_layer(w.raw(), position);
        }
        #[cfg(not(freedesktop))]
        let _ = placed;
    }

    /// `set_current_window_position` on the live layer surface: placed as
    /// [`Self::place_layer`] places it, with the change staged for this
    /// turn's one commit ([`Self::flush_layer_changes`], #2464).
    pub(in crate::shell::rinch_runtime) fn stage_layer_placement(&mut self, position: (f64, f64)) {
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
    pub(in crate::shell::rinch_runtime) fn stage_layer_size(&mut self, size: Size) -> bool {
        if self.layer.is_none() {
            return false;
        }
        self.pending_layer_size = Some(size);
        true
    }

    /// What this turn's native events staged for the layer surface
    /// ([`ShellWindow::pending_layer`], [`ShellWindow::pending_layer_size`]),
    /// taken: the one request [`Self::flush_layer_changes`] sends.
    pub(in crate::shell::rinch_runtime) fn take_layer_turn(
        &mut self,
    ) -> crate::shell::layer_shell::LayerTurn {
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
    pub(in crate::shell::rinch_runtime) fn flush_layer_changes(
        &mut self,
    ) -> Option<winit::dpi::PhysicalSize<u32>> {
        let turn = self.take_layer_turn();
        crate::shell::event_host::platform::send_layer_turn(turn, self.window.as_ref()?.raw())
    }

    /// Start a move or resize of a layer surface at the pointer whose press
    /// asks for it (#1523): the compositor has none. While the pointer of a
    /// running gesture is down, another's press starts none (#3951). `false`
    /// when the window is no layer surface.
    pub(in crate::shell::rinch_runtime) fn start_layer_gesture(
        &mut self,
        kind: GestureKind,
    ) -> bool {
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
        let pressed = &self.pressed_pointers;
        let Some(pointer) = self
            .app
            .press_pointer_id()
            .filter(|id| pressed.is_down(*id))
            .or_else(|| pressed.primary_pointer())
        else {
            tracing::debug!("window drag/resize refused: no button is down");
            return true;
        };
        if let Some(running) = layer.gesture
            && running.pointer != pointer
            && pressed.is_down(running.pointer)
        {
            tracing::debug!("window drag/resize refused: another pointer is at it");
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
        let (cx, cy) = self.app.press_pointer_pos().unwrap_or((0.0, 0.0));
        let zoom = crate::zoom::current();
        let cursor = (cx as f64 * zoom, cy as f64 * zoom);
        let limits = self.size_limits();
        if let Some(layer) = self.layer.as_mut() {
            layer.gesture =
                Some(Gesture::start(kind, pointer, cursor, position, size).within(limits));
        }
        true
    }
}

impl RinchRuntime {
    /// Follow `pointer`, at `local` (logical, over the surface), with the
    /// layer gesture. `false` when none follows that pointer.
    pub(in crate::shell::rinch_runtime) fn update_layer_gesture(
        &mut self,
        role: WindowRole,
        pointer: u64,
        local: (f64, f64),
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        let layer = self.w(role).layer.as_ref();
        if !layer.is_some_and(|l| l.gesture_follows(pointer)) {
            return false;
        }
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
    pub(in crate::shell::rinch_runtime) fn follow_layer_gesture(
        &mut self,
        local: (f64, f64),
    ) -> Option<Option<(f64, f64)>> {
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
    pub(in crate::shell::rinch_runtime) fn gpu_surface_transparent(&self) -> bool {
        self.app.is_transparent()
    }

    /// A layer surface's `WindowEvent::Moved` (#1523): the compositor has
    /// processed the move to `physical`, and pointer positions after this
    /// are over the surface there.
    pub(in crate::shell::rinch_runtime) fn layer_moved(&mut self, physical: (i32, i32)) {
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
    pub(in crate::shell::rinch_runtime) fn store_layer_surface(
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
    pub(in crate::shell::rinch_runtime) fn set_layer_surface(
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
                #[cfg(feature = "gpu-renderer")]
                let threaded = self.is_presented_by_a_thread();
                self.hide_window(native_menu);
                // Its surface is a presenter thread's until that ends: the
                // new window is made then (#3894), as whatever is stored.
                #[cfg(feature = "gpu-renderer")]
                if threaded {
                    self.show_when_closed();
                    return;
                }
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
    pub(in crate::shell::rinch_runtime) fn layer_surface_closed(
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
}

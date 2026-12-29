//! Event dispatch: routes platform events to the appropriate handler.

use super::*;

/// What the event handlers `handle_event_inner` routes to need besides the
/// event itself: the logical (CSS-pixel) viewport every `resolve_and_repaint`
/// and hit test uses, and the scale factor and physical window size it came
/// from. Computed once per event. Only the editor's pointer handling reads the
/// window size, so it exists only where the editor does (`windowing`).
#[derive(Clone, Copy)]
pub(super) struct EventCx {
    pub(super) vp_w: f32,
    pub(super) vp_h: f32,
    #[cfg(feature = "windowing")]
    pub(super) window_size: (u32, u32),
    pub(super) scale_factor: f64,
}

impl RinchApp {
    /// Offer a wheel to the `onwheel` handler of the element under the
    /// pointer (`hit`) and then its ancestors', nearest first, stopping at the
    /// first that consumes it. Answers whether one did — the caller then
    /// scrolls no container. The ids are read before any handler runs, so a
    /// handler that changes the tree does not change who is asked.
    ///
    /// The event's [`target`](events::WheelEvent::target) is set here: the
    /// nearest element at or above `hit` (a text node's parent, as the DOM's
    /// `event.target` is).
    pub(super) fn offer_element_wheel(&mut self, hit: u64, event: &events::WheelEvent) -> bool {
        let mut event = *event;
        let ids: Vec<events::EventHandlerId> = {
            let Some(doc) = self.doc.as_ref() else {
                return false;
            };
            let d = doc.borrow();
            let mut ids = Vec::new();
            let mut cur = Some(hit);
            while let Some(id) = cur {
                let Some(node) = d.tree.get(id) else { break };
                if event.target.is_none() && node.is_element() {
                    event.target = Some(rinch_core::dom::NodeId(id));
                }
                if let Some(h) = node
                    .attributes()
                    .get("data-onwheel")
                    .and_then(|v| v.parse::<usize>().ok())
                {
                    ids.push(events::EventHandlerId(h));
                }
                cur = node.parent;
            }
            ids
        };
        !ids.is_empty() && events::dispatch_wheel_handler_chain(ids, &event)
    }

    /// A trackpad pinch no render surface took (macOS, Wayland): offered to
    /// the `onwheel` chain under the pointer as a wheel with Ctrl held, the
    /// way a browser reports a pinch. `delta` is winit's scale change (0.1 is
    /// 10% larger); the wheel's `delta_y` is chosen so
    /// [`events::WheelEvent::zoom_factor`] gives back `1 + delta`.
    ///
    /// Only the desktop shell and the tests call it, so embed and Android
    /// builds compile no caller.
    #[allow(dead_code)]
    pub(crate) fn pinch_as_wheel(&mut self, delta: f32) -> bool {
        let Some((x, y)) = self.cursor_pos else {
            return false;
        };
        let scale = 1.0 + delta;
        if !(scale.is_finite() && scale > 0.0) {
            return false;
        }
        let Some(hit) = self.move_target(x, y) else {
            return false;
        };
        let mut modifiers = self.modifier_state();
        modifiers.ctrl = true;
        let event =
            events::WheelEvent::new(0.0, -100.0 * scale.ln(), x, y).with_modifiers(modifiers);
        self.offer_element_wheel(hit, &event)
    }
}

impl RinchApp {
    /// Whether a visible scrollbar thumb should take a press that
    /// [`detect_resize_edge`] claimed.
    ///
    /// A borderless window's resize inset overlaps whatever is flush with the
    /// window edge, which for a `BorderlessWindow` (`100vw` x `100vh`, no
    /// margin) is the scroll container filling it — so the painted thumb sat
    /// entirely inside the East zone and a press dead-centre of it resized the
    /// window (#399, #420). "What you can see, you can grab": the thumb takes
    /// an *edge* press at its height — across the bar the grab is
    /// edge-forgiving, the whole hit strip margin included, see
    /// [`pointer_on_scrollbar_thumb`] — and the rest of the edge, the empty
    /// track past the thumb and any edge with no bar, still resizes.
    ///
    /// A **corner** never yields, so a diagonal resize stays reachable however
    /// tall the thumb grows. That is also the direction that resizes both axes
    /// at once, and at the bottom-right it lands on the square `find_scrollbar_hit`
    /// already declines when both bars are up.
    pub(super) fn scrollbar_thumb_beats_resize(
        &self,
        dir: rinch_platform::ResizeDirection,
        x: f32,
        y: f32,
    ) -> bool {
        if is_corner_resize(dir) {
            return false;
        }
        self.doc
            .as_ref()
            .is_some_and(|doc| pointer_on_scrollbar_thumb(&doc.borrow().tree, x, y))
    }

    /// The logical (CSS-pixel) viewport `window_size` presents.
    ///
    /// `window_size` is the **physical** surface size — the one genuinely
    /// physical quantity crossing this boundary. The document is laid out in CSS
    /// pixels and paint multiplies every layout coordinate by the scale factor,
    /// so anything that resolves layout — every `resolve_and_repaint` below, and
    /// `ClickContext`'s viewport — must be handed *this*, never the raw surface
    /// size. Handing layout the physical size lays the page out `scale_factor`
    /// times too wide and paint then scales it up again.
    ///
    /// Pointer coordinates do **not** need this: they arrive already logical
    /// (issue #299), converted by the shell with
    /// `rinch_platform::to_logical_point`.
    ///
    /// Shares `rinch_platform::to_logical` with the shells rather than dividing
    /// again here: mount and resize lay out at the *rounded* logical size, so a
    /// separately-rounded viewport would relayout the document to a fractionally
    /// different width on the next `ReRender`.
    pub(crate) fn layout_viewport(window_size: (u32, u32), scale_factor: f64) -> (f32, f32) {
        let (w, h) = rinch_platform::to_logical(window_size, scale_factor);
        (w as f32, h as f32)
    }

    /// Whether this `KeyDown` is a fresh physical press of `key`, for the
    /// once-per-press Enter/Space activation of a focused node (issue #463).
    ///
    /// The backend's answer wins wherever it has one, and only an `Unknown`
    /// falls back to the latch — which is the whole repair. A latch can only be
    /// cleared by a *second* event ([`PlatformEvent::KeyUp`], or the
    /// [`PlatformEvent::WindowFocus`] heal below), and a release that never
    /// reaches us — alt-tab while held, a window-manager grab, a native menu or
    /// modal taking the keyboard, an embed host that reports no focus changes —
    /// used to strand it for the rest of the session, silently killing that
    /// key on that node. [`KeyRepeat::Fresh`] cannot be swallowed that way
    /// because it rides the very press being judged.
    ///
    /// The latch is still written on a `Fresh` press, so a backend that mixes
    /// the two answers (or starts reporting them halfway through a session)
    /// stays consistent, and a `Repeat` never disturbs it.
    pub(super) fn press_is_fresh(&self, key: KeyCode, repeat: KeyRepeat) -> bool {
        match repeat {
            KeyRepeat::Fresh => true,
            KeyRepeat::Repeat => false,
            // No answer from the backend: the OS auto-repeats `KeyDown` and
            // nothing in the event tells the two apart, so infer it from the
            // press/release pair as rinch always has.
            KeyRepeat::Unknown => self.node_activation_held != Some(key),
        }
    }

    /// Process a platform event and return a list of actions for the shell.
    ///
    /// `window_size` is in **physical** pixels; the logical layout viewport is
    /// derived from it by `Self::layout_viewport`. The pointer coordinates
    /// carried by the mouse and file-drag events are **logical**, on every host
    /// — see [`rinch_platform::PlatformEvent`]'s *Coordinate space* note — so
    /// they compare directly against the layout tree `hit_test` probes.
    pub fn handle_event(
        &mut self,
        event: PlatformEvent,
        window_size: (u32, u32),
        scale_factor: f64,
    ) -> Vec<AppAction> {
        // The surfaces with a raw handler hear it first (#3893), and keep a
        // key that is theirs alone.
        let raw = crate::raw_input::in_use();
        if raw && self.route_raw_platform_event(&event, window_size, scale_factor) {
            #[cfg(feature = "windowing")]
            self.end_injected();
            return match self.settle_raw(window_size, scale_factor) {
                true => vec![AppAction::RequestRedraw],
                false => Vec::new(),
            };
        }
        #[cfg(feature = "windowing")]
        if raw && self.raw.routed && self.raw_press_is_elsewhere(&event, window_size, scale_factor)
        {
            return vec![AppAction::RequestRedraw];
        }
        let inside = match event {
            PlatformEvent::MouseMove { x, y } => {
                let (w, h) = Self::layout_viewport(window_size, scale_factor);
                x >= 0.0 && y >= 0.0 && x < w && y < h
            }
            _ => false,
        };
        // Where hover may be hit-tested again under a still pointer (#2766):
        // the mouse's own last position inside the window, never a finger's
        // or a pen's.
        match event {
            PlatformEvent::MouseMove { .. } => {
                self.mouse_in_window = inside
                    && crate::render_surface::current_pointer(false).kind
                        == crate::render_surface::SurfacePointerKind::Mouse;
            }
            PlatformEvent::MouseLeft => self.mouse_in_window = false,
            _ => {}
        }
        // A press a menu popup's grab can name (#2552).
        #[cfg(feature = "windowing")]
        if matches!(
            event,
            PlatformEvent::MouseDown { .. } | PlatformEvent::KeyDown { .. }
        ) && self.doc.is_some()
        {
            crate::window_handle::note_press(self.doc_key());
        }
        // Each press answers `key_down_unused` afresh; only the places where
        // a key ends with nothing done set it (#3062).
        if matches!(event, PlatformEvent::KeyDown { .. }) {
            self.key_down_unused = false;
        }
        self.note_input_modality(&event);
        // Only a secondary press repeats: a primary press delivered twice
        // would count as a double click.
        let press = matches!(
            event,
            PlatformEvent::MouseDown { button, .. } if button != rinch_platform::MouseButton::Left
        )
        .then(|| event.clone());
        if press.is_some() {
            // A request left by anything but this press's own handlers is
            // not this press's.
            events::take_repeat_press();
        }
        let pointer_press = matches!(
            event,
            PlatformEvent::MouseDown { .. } | PlatformEvent::MouseUp { .. }
        );
        if pointer_press {
            self.begin_pointer_press();
        }
        let wheel = matches!(event, PlatformEvent::MouseWheel { .. });
        let released = match event {
            PlatformEvent::MouseUp { button, .. } => Some(button),
            _ => None,
        };
        if released.is_some() {
            Self::begin_release();
        }
        let mut actions = self.handle_event_inner(event, window_size, scale_factor);
        // Here, not in `on_mouse_up`: an open menu may have taken it.
        if let Some(button) = released {
            self.forget_released_pointer(button);
        }
        // A gesture's source belongs to the wheel after it alone, even one
        // that never reached its default scroll (a text menu took it; #3658).
        if wheel {
            self.snap_gestures.take_next_wheel();
        }
        // A handler that took an overlay down asked for its press again
        // (`events::repeat_press`, #2170: a right press outside an open
        // context menu re-opens it on what is under the point). Laid out
        // first, so the hit test no longer finds the overlay; once only.
        if let Some(press) = press
            && events::take_repeat_press()
        {
            let (w, h) = Self::layout_viewport(window_size, scale_factor);
            self.lay_out_for_repeated_press(w, h);
            self.route_repeated_press(&press, window_size, scale_factor);
            actions.extend(self.handle_event_inner(press, window_size, scale_factor));
            events::take_repeat_press();
        }
        // A window leave owed since a press held the pointer (#2672 review):
        // forgotten when the pointer comes back, applied once nothing holds
        // it (its release, or the heal of a missed one).
        if self.left_while_captured {
            if inside {
                self.left_while_captured = false;
            } else if !self.pointer_captured() {
                self.left_while_captured = false;
                let _dispatching = rinch_core::push_dispatching_doc(self.doc_key());
                if self.pointer_left_window() {
                    actions.push(AppAction::RequestRedraw);
                }
            }
        }
        if pointer_press {
            self.end_pointer_press();
        }
        // The element focus events (#2731) for whatever this event did to the
        // focus or the window's: one diff after the event, so no route that
        // moves the focus can skip them.
        let _dispatching = rinch_core::push_dispatching_doc(self.doc_key());
        if self.fire_focus_events() {
            actions.push(AppAction::RequestRedraw);
        }
        #[cfg(feature = "windowing")]
        self.end_injected();
        // The shell settles after all it hands on of one window event: between
        // a flushed move and the press that flushed it, the interface's focus
        // is behind the router's.
        if raw && !self.raw.routed && self.settle_raw(window_size, scale_factor) {
            actions.push(AppAction::RequestRedraw);
        }
        actions
    }

    /// Whether rinch had no use for the last `KeyDown` given to
    /// [`handle_event`](Self::handle_event) (#3062): nothing took it (an
    /// element's or a registered widget's key handler, an app-wide key
    /// listener, the dismiss stack, an open popup, the focused editor, a
    /// menu shortcut routed through the app) and rinch's own default actions
    /// did nothing with it: no keyboard scroll, no focus move (Tab with
    /// nowhere to go is unused; inside a `trap_focus` overlay it is used),
    /// no caret, selection or edit in a field (an arrow with nothing focused
    /// is unused), no change, submit or line break on Enter, no activation
    /// (a repeated Enter or Space on a focused node is unused), no character
    /// typed into a field, and not F12 with DevTools on. The clipboard,
    /// select-all and undo chords are reported used whatever they found.
    ///
    /// **A focused `RenderSurface` uses a key only by claiming it** with
    /// `RenderSurfaceHandle::set_key_handler`. Its event handler still
    /// receives every key, but a key the key handler does not claim goes
    /// on to rinch's defaults like any other and, if nothing takes it, is
    /// unused: a game that opens its pause menu on Escape from the event
    /// handler alone also has Android go back on Back. Claim the key.
    ///
    /// A shell answers its platform with it: the Android shell hands such a
    /// key back to the system, so Back (delivered to the app as Escape) goes
    /// back when no popup or handler took it. An embedding host can pass the
    /// key on to its own bindings the same way (camera keys on arrows, for
    /// one). `false` before any key.
    pub fn key_down_unused(&self) -> bool {
        self.key_down_unused
    }

    /// Whether a press holds the pointer: a pointer-capture `Drag`, a
    /// pending or active element drag, a scrollbar-thumb drag, a text or
    /// editor drag-select, or a render surface's press. The browser's
    /// pointer capture: while it holds, the pointer leaving the viewport
    /// fires no `mouseleave` (Chrome and Firefox).
    pub(crate) fn pointer_captured(&self) -> bool {
        rinch_core::Drag::is_active()
            || !self.surface_captures.is_empty()
            || self.press_gesture_held()
    }

    /// Whether a left press holds a gesture of the document's own: any of
    /// [`Self::pointer_captured`]'s but the `Drag` and the surfaces.
    pub(super) fn press_gesture_held(&self) -> bool {
        #[cfg(feature = "windowing")]
        let editor_drag = crate::editor::drag_anchor(self.input_doc()).is_some();
        #[cfg(not(feature = "windowing"))]
        let editor_drag = false;
        self.pending_drag.is_some()
            || self.active_dnd.is_some()
            || self.scrollbar_drag.is_some()
            || self.range_drag.is_some()
            || self.text_selecting
            || self.field_select_held()
            || editor_drag
    }

    /// [`Self::pointer_captured`], asked from outside an event (the desktop
    /// shell, at the end of a turn, #381): this document's own question, so a
    /// pointer-capture drag another document armed does not count (#139).
    #[cfg(feature = "windowing")]
    pub(crate) fn press_holds_pointer(&self) -> bool {
        let _dispatching = rinch_core::push_dispatching_doc(self.doc_key());
        self.pointer_captured()
    }

    #[allow(clippy::too_many_lines)]
    fn handle_event_inner(
        &mut self,
        event: PlatformEvent,
        window_size: (u32, u32),
        scale_factor: f64,
    ) -> Vec<AppAction> {
        // Where a pixel wheel's gesture is (#3630): it tells scroll snapping
        // when the gesture ends, and does nothing else.
        if let PlatformEvent::ScrollGesture { source, phase, .. } = event {
            self.on_scroll_gesture(source, phase);
            return Vec::new();
        }
        // The pointer leaving or the focus going may take a finger
        // gesture's end with it (#3658).
        if matches!(
            event,
            PlatformEvent::MouseLeft | PlatformEvent::WindowFocus(false)
        ) {
            self.snap_on_pointer_gone();
        }
        // A line wheel (#2287) is the `MouseWheel` of its pixel distance in
        // every respect — `onwheel`, surfaces, the menus and tooltips a wheel
        // closes, which container scrolls — except that its default scroll
        // glides; `on_mouse_wheel` reads `line_wheel` for that.
        if let PlatformEvent::MouseWheelLines {
            x,
            y,
            lines_x,
            lines_y,
        } = event
        {
            let outer = std::mem::replace(&mut self.smooth_wheel.line_wheel, true);
            let actions = self.handle_event(
                PlatformEvent::MouseWheel {
                    x,
                    y,
                    delta_x: lines_x * rinch_platform::WHEEL_LINE_PX,
                    delta_y: lines_y * rinch_platform::WHEEL_LINE_PX,
                },
                window_size,
                scale_factor,
            );
            self.smooth_wheel.line_wheel = outer;
            return actions;
        }
        // Mark this document as the one dispatching, for the whole of the call
        // (issue #139). Several `RinchApp`s share one thread — an app and its
        // DevTools panel, or two embedded `RinchContext`s — and process-lifetime
        // input state (the pointer-capture drag) must be able to tell whose
        // event stream it is being fed. RAII, not a set/clear pair: handlers,
        // effect flushes and layout all run under this and any of them may
        // unwind.
        let _dispatching = rinch_core::push_dispatching_doc(self.doc_key());
        // A key press or a pointer press or release: what its handlers ask
        // for is the user's asking (an activation token, #2501).
        let _action = super::user_input::enter(&event);
        // Hit tests are shared within one event only (`shared_hit`).
        self.hit_memo.set(None);

        let mut actions = Vec::new();
        // Logical (CSS-pixel) viewport — for ClickContext *and* for every
        // `resolve_and_repaint` below.
        let (vp_w, vp_h) = Self::layout_viewport(window_size, scale_factor);

        // The desktop shell's proof that the mouse's press was released
        // without the release reaching the window (issue #381: the OS says no
        // button is held, confirmed against the event stream). Every press
        // gesture of this document ends as a missed release — a
        // pointer-capture drag through `on_cancel`, an element drag cancelled
        // — before anything else sees the move, which is then an ordinary
        // hover move.
        if matches!(event, PlatformEvent::MouseMove { .. })
            && super::released_buttons::take()
            && self.end_press_of_pointer(
                crate::render_surface::current_pointer(false).id,
                vp_w,
                vp_h,
            )
        {
            actions.push(AppAction::RequestRedraw);
        }
        if self.event_preamble(&event, window_size, scale_factor, &mut actions) {
            return actions;
        }
        let cx = EventCx {
            vp_w,
            vp_h,
            #[cfg(feature = "windowing")]
            window_size,
            scale_factor,
        };

        match event {
            PlatformEvent::Resumed => {
                // Handled by the shell (window creation)
            }
            PlatformEvent::CloseRequested => {
                let should_exit = self
                    .window_props
                    .as_ref()
                    .and_then(|p| p.on_close_requested.as_ref())
                    .is_none_or(|cb| cb());
                if should_exit {
                    actions.push(AppAction::Exit);
                }
            }
            PlatformEvent::Resized { width, height } => {
                self.window_resized(width, height);
                actions.push(AppAction::RequestRedraw);
            }
            PlatformEvent::RedrawRequested => {
                // Paint is handled by the shell after building the scene
            }
            PlatformEvent::MouseMove { x, y } => self.on_mouse_move(x, y, cx, &mut actions),
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            } => {
                self.snap_on_press();
                self.on_primary_press(x, y, cx, &mut actions);
            }
            PlatformEvent::MouseDown { x, y, button } => {
                self.snap_on_press();
                self.on_other_press(x, y, button, cx, &mut actions);
            }
            PlatformEvent::MouseUp { x, y, button } => {
                self.on_mouse_up(x, y, button, cx, &mut actions);
            }
            PlatformEvent::MouseWheel {
                x,
                y,
                delta_x,
                delta_y,
            } => self.on_mouse_wheel(x, y, delta_x, delta_y, &mut actions),
            PlatformEvent::PointerCancel => {
                let cancelled = match crate::render_surface::named_pointer() {
                    Some(pointer) => self.cancel_named_pointer(pointer.id, vp_w, vp_h),
                    None => self.cancel_pointer_interaction(vp_w, vp_h),
                };
                if cancelled {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            PlatformEvent::MouseLeft => {
                // A press holding the pointer keeps its hover until it ends
                // (`handle_event`); the leave is applied then.
                if self.pointer_captured() {
                    self.left_while_captured = true;
                } else if self.pointer_left_window() {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            PlatformEvent::ModifiersChanged(mods) => {
                self.modifiers = mods;
                // A real modifier change supersedes what a modified debug
                // `mouse_down` remembered, so a `mouse_up` that never came
                // (the MCP client went away) cannot replay it later. Debug
                // commands' own synthesized changes keep it
                // (`debug_modifiers_changed`).
                #[cfg(feature = "debug")]
                {
                    self.debug_modifiers_to_restore = None;
                }
            }
            PlatformEvent::WindowFocus(focused) => self.on_window_focus(focused, cx, &mut actions),
            PlatformEvent::KeyDown {
                key,
                logical_key,
                text,
                modifiers,
                repeat,
            } => self.handle_key_down(
                key,
                logical_key,
                text,
                modifiers,
                repeat,
                (vp_w, vp_h),
                &mut actions,
            ),
            PlatformEvent::KeyUp {
                key,
                logical_key,
                modifiers,
            } => self.handle_key_up(key, logical_key, modifiers, &mut actions),
            PlatformEvent::Ime(ime) => self.on_ime(ime, cx, &mut actions),
            PlatformEvent::ScaleFactorChanged(sf) => {
                // Push the new display scale into Stylo — `resolution` media
                // queries, `image-set()` and border-width snapping re-resolve
                // (issue #211). The document marks itself style- and
                // layout-dirty, so the desktop paint preamble
                // (`has_pending_layout`) and embed's post-event dirty check
                // both re-resolve before the next frame — at the live logical
                // viewport, which may itself be changing (winit follows this
                // event with a `SurfaceResized`). No-op when the value is
                // unchanged. The shell handles reconfiguring the renderer; we
                // just need a redraw.
                self.set_device_pixel_ratio(sf);
                actions.push(AppAction::RequestRedraw);
            }
            PlatformEvent::UserEvent(UserEvent::ReRender) => {
                if self.resolve_and_repaint(vp_w, vp_h) {
                    actions.push(AppAction::RequestRedraw);
                }
                // Process any pending input focus request (e.g., from an Effect
                // triggered by run_on_main_thread that called request_focus).
                // It applies any set_selection_range()/select() (issue #552)
                // after the focus request, for the same reason.
                if self.drain_focus_requests(true) {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            PlatformEvent::UserEvent(UserEvent::MinimizeWindow) => {
                actions.push(AppAction::SetMinimized(true));
            }
            PlatformEvent::UserEvent(UserEvent::ToggleMaximizeWindow) => {
                // The shell must query `is_maximized` and toggle.
                // We cannot know from here, so emit a special action.
                // The shell interprets this as "toggle".
                actions.push(AppAction::SetMaximized(true)); // placeholder; shell toggles
            }
            PlatformEvent::UserEvent(UserEvent::CloseWindow) => {
                actions.push(AppAction::Exit);
            }
            PlatformEvent::UserEvent(UserEvent::ShowWindow) => {
                actions.push(AppAction::SetVisible(true));
            }
            PlatformEvent::UserEvent(UserEvent::HideWindow) => {
                actions.push(AppAction::SetVisible(false));
            }
            PlatformEvent::UserEvent(UserEvent::DebugCommand) => {
                #[cfg(feature = "debug")]
                self.handle_debug_commands(&mut actions, scale_factor, window_size);
            }
            PlatformEvent::FileHoverEnter { .. } | PlatformEvent::FileDragMoved { .. } => {
                self.on_file_hover(&event, &mut actions);
            }
            PlatformEvent::FileHoverCancelled => {
                // OS file drag left the window without dropping.
                if self.end_file_drag() {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            PlatformEvent::FileDropped { paths, position } => {
                self.on_file_dropped(paths, position, cx, &mut actions);
            }
            PlatformEvent::AboutToWait => self.on_about_to_wait(cx, &mut actions),
            // `PlatformEvent` is `#[non_exhaustive]`: a future variant is a no-op
            // here until this match is taught about it.
            _ => {}
        }

        actions
    }
}

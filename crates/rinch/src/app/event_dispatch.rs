//! Event dispatch: routes platform events to the appropriate handler.

use super::hover::HoverAt;
use super::*;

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
        let mut actions = self.handle_event_inner(event, window_size, scale_factor);
        // A handler that took an overlay down asked for its press again
        // (`events::repeat_press`, #2170: a right press outside an open
        // context menu re-opens it on what is under the point). Laid out
        // first, so the hit test no longer finds the overlay; once only.
        if let Some(press) = press
            && events::take_repeat_press()
        {
            let (w, h) = Self::layout_viewport(window_size, scale_factor);
            self.lay_out_for_repeated_press(w, h);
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
        #[cfg(feature = "windowing")]
        let editor_drag = crate::editor::drag_anchor(self.input_doc()).is_some();
        #[cfg(not(feature = "windowing"))]
        let editor_drag = false;
        rinch_core::Drag::is_active()
            || self.pending_drag.is_some()
            || self.active_dnd.is_some()
            || self.scrollbar_drag.is_some()
            || self.text_selecting
            || self.field_select_held()
            || !self.surface_captures.is_empty()
            || editor_drag
    }

    #[allow(clippy::too_many_lines)]
    fn handle_event_inner(
        &mut self,
        event: PlatformEvent,
        window_size: (u32, u32),
        scale_factor: f64,
    ) -> Vec<AppAction> {
        // A line wheel (#2287) is the `MouseWheel` of its pixel distance in
        // every respect — `onwheel`, surfaces, the menus and tooltips a wheel
        // closes, which container scrolls — except that its default scroll
        // glides; the `MouseWheel` arm reads `line_wheel` for that.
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

        // A fresh press drops any stale record of its key among the app-wide
        // key listeners, before anything below can consume it (#3062).
        if let PlatformEvent::KeyDown {
            key,
            repeat: KeyRepeat::Fresh,
            ..
        } = &event
        {
            rinch_core::note_fresh_key_press(&format!("{key:?}"));
        }

        // Pointer lock (#2092). A lock whose element left the document ends
        // here, on whatever event comes next (`AboutToWait` ends every turn of
        // the desktop loop); a window that lost focus gives the pointer back,
        // as a browser does; and Escape ends a held lock and goes no further —
        // not to the dismiss stack, a key handler or a drag — as the browser
        // consumes the Escape that exits its lock. Raw motion goes to the lock
        // and the motion handlers, and is nothing else's.
        // Only a lock this app asked for: several apps can share the thread
        // (embedded contexts), and another's blur or Escape is not this one's.
        // The Escape's auto-repeats are the lock's too, until it is released:
        // a press that may be a repeat (`Unknown`, Android) counts as one
        // until the `KeyUp` (or a focus loss) says the key went up.
        crate::pointer_lock::prune();
        match &event {
            PlatformEvent::WindowFocus(false) => {
                crate::pointer_lock::window_blurred(self.doc_key());
            }
            PlatformEvent::KeyDown {
                key: KeyCode::Escape,
                repeat,
                ..
            } if crate::pointer_lock::escape(self.doc_key(), *repeat == KeyRepeat::Fresh) => {
                actions.push(AppAction::RequestRedraw);
                return actions;
            }
            PlatformEvent::KeyUp {
                key: KeyCode::Escape,
                ..
            } => crate::pointer_lock::escape_released(self.doc_key()),
            PlatformEvent::PointerMotion { dx, dy } => {
                crate::pointer_lock::dispatch_pointer_motion(*dx, *dy);
                if self.has_pending_layout() {
                    self.resolve_and_repaint(vp_w, vp_h);
                    actions.push(AppAction::RequestRedraw);
                }
                return actions;
            }
            _ => {}
        }

        // A drag move deferred its layout to the frame. Anything but another
        // move is settled against it first: a press, release, wheel or drop
        // hit-tests, and must see the dragged box where the last move put it,
        // as it did when the drag arm laid out per move — through the desktop
        // shell (which flushes the move right before the release), an MCP
        // `mouse_move` + `mouse_up` in one wake, embed's `update(&[move, up])`
        // and Android alike, since all of them come through here.
        if self.drag_layout_owed && !matches!(event, PlatformEvent::MouseMove { .. }) {
            self.resolve_and_repaint(vp_w, vp_h);
        }

        // The built-in text context menu (issue #813) lives exactly as long as
        // its target holds the keyboard and is in the document. Checked on
        // every event rather than cleared by a second one — a removal, a
        // programmatic focus move or a replaced document would otherwise
        // leave it armed with nothing to act on (the #189/#463 shape).
        if !self.text_menu_target_is_live() {
            self.close_text_context_menu();
            actions.push(AppAction::RequestRedraw);
        }
        // An OS file drag in progress takes the pointer: while it lasts the
        // window hears no press, release, wheel or key of its own, and a
        // window that lost the keyboard is not where it is dropping. So any of
        // them proves the drag ended, whether or not its `FileHoverCancelled`
        // arrived (the #189 shape: a drop caret and an edge-band scroll armed
        // by the hover must not wait for a cancel that may never come, #1649).
        // A pointer move is weaker proof: on X11 the source's ungrab at the
        // release sends the window a crossing Enter (a move to the shell)
        // *before* the XdndDrop (measured with a GTK source, review of
        // #1655), so a move only hides the caret and stops the scroll; the
        // shown position and the hover target wait for the drop.
        if self.file_drag_live() || self.file_hover_target.is_some() {
            let over = matches!(
                event,
                PlatformEvent::MouseDown { .. }
                    | PlatformEvent::MouseUp { .. }
                    | PlatformEvent::MouseWheel { .. }
                    | PlatformEvent::KeyDown { .. }
                    | PlatformEvent::PointerCancel
                    | PlatformEvent::WindowFocus(false)
            );
            if over && self.end_file_drag() {
                actions.push(AppAction::RequestRedraw);
            }
            if matches!(event, PlatformEvent::MouseMove { .. }) && self.suspend_file_drag() {
                actions.push(AppAction::RequestRedraw);
            }
        }
        // Focus work parked by the handler of an earlier event (an `on_key`,
        // an `oninput`, an interceptor or a menu shortcut that called
        // `focus()` or `blur()`) is applied before the next key, press or
        // composition is routed. The frame clock's drain comes only after
        // every event the platform already has queued, so without this a key
        // queued behind an Escape whose handler blurred the editor was still
        // typed into it (review of #1481, F2). No layout has run, so a
        // request that needs one stays parked, with the releases around it.
        //
        // A key, a composition and the window's keyboard enter go further
        // (#2731): a request that needs a layout, or the mount's `autofocus`,
        // gets one first, so the key lands in the field it focuses and the app
        // hears the window has the keyboard with its field already focused.
        let drained = match event {
            PlatformEvent::KeyDown { .. }
            | PlatformEvent::Ime(_)
            | PlatformEvent::WindowFocus(true) => self.drain_focus_before_input(vp_w, vp_h),
            PlatformEvent::MouseDown { .. } => self.drain_focus_requests(false),
            _ => false,
        };
        if drained {
            actions.push(AppAction::RequestRedraw);
        }
        // Where the pointer is, before anything can take the move: the desktop
        // shell reads a press's position back out of `cursor_pos` (the move it
        // flushed just before is what set it). The text menu below takes every
        // move while it is open, so recording it only in the `MouseMove` arm
        // left a real press judged where the menu was opened, inside its
        // panel: an item never ran and a press elsewhere never closed it.
        if let PlatformEvent::MouseMove { x, y } = event {
            self.cursor_pos = Some((x, y));
        }

        // A primary press while a pointer-capture drag, an editor
        // drag-select, an element drag, a scrollbar-thumb drag or a text
        // selection drag is still live proves its release was missed (issues
        // #381, #1028): a button cannot be pressed twice without being
        // released in between. Desktop cannot see the button state on a move
        // (see the `MouseMove` arm), so this is the first event that can tell. Ended
        // **before** the press is dispatched — its handlers must not see the
        // stranded drag, and a drag this very press arms is not the one being
        // ended — and through `on_cancel`: left alone, the next release ran
        // `finish_drag` and committed the stranded drag at this click's
        // position, and a stranded element drag was dropped (`data-ondrop`)
        // by that release. Scoped to this document, like every other ending
        // (#139).
        // Here rather than in the `MouseDown` arm because the text menu below
        // swallows a press: the press that closes it would otherwise skip the
        // heal, and its release, reaching the `MouseUp` arm with the menu gone,
        // committed the stranded drag after all.
        // Every press, handler or not and before anything can swallow it,
        // names the button a pointer-capture drag armed from now on belongs to
        // (issue #1087): the `MouseUp` arm ends a drag only on that button's
        // release.
        if let PlatformEvent::MouseDown { button, .. } = event {
            rinch_core::note_pointer_press(Self::core_button(button));
        }
        // A surface that went away (unmounted, unregistered) holds no press.
        self.prune_surface_captures();
        if matches!(
            event,
            PlatformEvent::MouseDown {
                button: MouseButton::Left,
                ..
            }
        ) && self.heal_missed_release(
            vp_w,
            vp_h,
            Some(crate::render_surface::current_pointer(true).id),
        ) {
            actions.push(AppAction::RequestRedraw);
        }

        // The `title` tooltip (#1646) goes on anything the user does: a press,
        // a wheel or a key keeps it away from what the pointer is over until
        // the pointer reaches another `title`; a cancel, blur or resize just
        // takes it down. Before the menu below, which swallows presses.
        let tooltip_up = self.title_tooltip.shown.is_some();
        match &event {
            PlatformEvent::MouseDown { .. }
            | PlatformEvent::MouseWheel { .. }
            | PlatformEvent::KeyDown { .. } => self.dismiss_title_tooltip(),
            PlatformEvent::PointerCancel
            | PlatformEvent::MouseLeft
            | PlatformEvent::Resized { .. }
            | PlatformEvent::WindowFocus(false)
            | PlatformEvent::FileHoverEnter { .. } => self.hide_title_tooltip(),
            _ => {}
        }
        // A hide is a frame to draw: nothing else this event does need ask
        // for one (a bare Shift press, an embed host's lone press).
        if tooltip_up && self.title_tooltip.shown.is_none() {
            actions.push(AppAction::RequestRedraw);
        }

        // An open native `<select>` popup takes the press first. A press on
        // its list is the popup's; one anywhere else closes it and comes on
        // to the page below, as Chrome delivers it (#3457), so everything
        // after this hits the document without the popup's backdrop.
        if let PlatformEvent::MouseDown { x, y, button } = event {
            self.select_closed_by_press = None;
            if self.handle_open_select_press(x, y, button, vp_w, vp_h) {
                actions.push(AppAction::RequestRedraw);
                return actions;
            }
        }

        // Where a keyboard scroll starts while nothing has focus (#2977): the
        // node the last press, of any button, landed on.
        if let PlatformEvent::MouseDown { x, y, .. } = event {
            self.keyboard_scroll_anchor = self.doc.as_ref().and_then(|doc| {
                let d = doc.borrow();
                self.shared_target(&d, x, y)
            });
        }

        // An open runtime popup's resize, file drag and composition (#822).
        if self.runtime_popup_intercept(&event, vp_w, vp_h, &mut actions) {
            return actions;
        }
        // While it is open the pointer belongs to the menu: an item press runs
        // it, any other press closes it unacted and is swallowed.
        if let Some(menu_actions) = self.text_menu_intercept_pointer(&event, vp_w, vp_h) {
            actions.extend(menu_actions);
            return actions;
        }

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
            PlatformEvent::MouseMove { x, y } => {
                self.cursor_pos = Some((x, y));

                // New editor (M5): extend an in-progress drag-select. The
                // `drag_anchor` lookup lives inside `extend_editor_drag`, which
                // answers `false` when this document has no drag-select — no
                // need to run it twice on every single pointer move.
                #[cfg(feature = "windowing")]
                if self.extend_editor_drag(x, y, scale_factor, window_size) {
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }

                // One hit test per move, shared by the `data-onmousemove`
                // dispatch, the drop-target search and hover (update-path
                // audit F2.1). A handler that mutates the document bumps the
                // hit cache's generation, and `shared_hit` re-tests after that,
                // so sharing never answers from a tree a handler changed.

                // Additive: fire data-onmousemove before any drag/scroll/hover
                // logic below (which can early-return). Skipped outright —
                // walk and hit test alike — when no node carries the
                // attribute, which is what every pointer move of an app
                // without a mousemove handler used to pay for.
                if self
                    .doc
                    .as_ref()
                    .is_some_and(|doc| doc.borrow().tree.counts.mousemove_handlers > 0)
                {
                    let hit = self.move_target(x, y);
                    self.dispatch_mouse_attr_at(
                        "data-onmousemove",
                        hit,
                        x,
                        y,
                        events::MouseButton::Left,
                        vp_w,
                        vp_h,
                    );
                }

                // ── Drag-and-drop: pending → active transition ────────────
                if let Some(ref pending) = self.pending_drag {
                    let dx = x - pending.mousedown_pos.0;
                    let dy = y - pending.mousedown_pos.1;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist >= DRAG_THRESHOLD {
                        let node_id = pending.node_id;
                        let mousedown_pos = pending.mousedown_pos;
                        self.pending_drag = None;

                        // Capture snapshot and compute anchor
                        self.activate_drag(node_id, mousedown_pos, (x, y), scale_factor);

                        // Fire ondragstart handler, its click context the
                        // press point and the source's painted box (#2154):
                        // a source that draws its own ghost keeps the point
                        // it was grabbed at under the pointer.
                        if let Some(doc) = &self.doc {
                            let (ex, ey, ew, eh) = {
                                let d = doc.borrow();
                                crate::app::hit_testing::painted_element_box(&d.tree, node_id)
                            };
                            events::set_click_context(events::ClickContext {
                                mouse_x: mousedown_pos.0,
                                mouse_y: mousedown_pos.1,
                                element_x: ex,
                                element_y: ey,
                                element_width: ew,
                                element_height: eh,
                                text_hit: Default::default(),
                                viewport_width: vp_w,
                                viewport_height: vp_h,
                                button: events::MouseButton::Left,
                                modifiers: self.modifier_state(),
                            });
                            Self::dispatch_drag_attr(doc, node_id, "data-ondragstart");
                        }

                        actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Grabbing));
                        // Not hover's: the next re-check sends hover's again.
                        self.hover_cursor = None;
                        actions.push(AppAction::RequestRedraw);
                        return actions;
                    }
                    // Under threshold — stay pending, suppress all other mouse handling
                    return actions;
                }

                // ── Drag-and-drop: active drag tracking ───────────────────
                if let Some(ref mut drag) = self.active_dnd {
                    drag.cursor = (x, y);

                    self.track_drag_pointer(vp_w, vp_h);

                    self.scene_dirty = true;
                    actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Grabbing));
                    // Not hover's: the next re-check sends hover's again.
                    self.hover_cursor = None;
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }

                // Handle component drag (sliders, floating panels, etc.)
                //
                // `PrimaryButton::Unknown`, and honestly so: `PlatformEvent::
                // MouseMove` carries no button mask, and neither does what
                // produces it — winit 0.31's `WindowEvent::PointerMoved` gives a
                // position and a `PointerSource`, nothing about which buttons
                // are held. So desktop cannot detect the swallowed release that
                // issue #189's heal keys off on a move, and a flag `RinchApp`
                // maintained itself would be no help: the missed `MouseUp` that
                // strands the drag is the same event that would have cleared
                // the flag. What desktop heals on instead is the next primary
                // press and a window blur (`heal_missed_release`, issue #381);
                // an OS query for the button state is the remaining option there.
                let (drag_active, drag_forward_surface) =
                    rinch_core::update_drag_with_button(x, y, rinch_core::PrimaryButton::Unknown);
                if drag_active && !drag_forward_surface {
                    // No layout here. `on_move` wrote its signals and their
                    // effects have already patched the DOM; the layout that
                    // makes it visible runs once, at `AboutToWait` or in the
                    // paint preamble, however many moves arrived before it.
                    // Resolving per move laid the document out once per
                    // pointer event — several times a frame on a high-rate
                    // mouse (update-path audit F2.2). Owed, so that any other
                    // event settles it first (see the top of this function).
                    self.drag_layout_owed = true;
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }

                // A drag whose container a scroll lock has since shut out is
                // **over**, not merely inert (#474). The gate that refused the
                // press is at the arm, and this continuation re-reads nothing —
                // so an overlay opened mid-drag by something other than the user
                // (a timer, a network reply, a menu callback) used to leave the
                // page scrolling under the lock for as long as the button was
                // held. State armed by one event and cleared only by a second
                // that may never arrive; ending it here is the independent
                // second clearing condition. Ended rather than suspended
                // deliberately: if the lock lifts mid-drag the pointer is
                // somewhere unrelated by then, and resuming would jump the
                // container to it.
                if let Some(drag) = &self.scrollbar_drag
                    && let Some(doc) = &self.doc
                    && doc.borrow().tree.scroll_locked_out(drag.node_id)
                {
                    self.scrollbar_drag = None;
                }

                // Handle scrollbar drag
                if let Some(drag) = &self.scrollbar_drag {
                    let node_id = drag.node_id;
                    let axis = drag.axis;
                    // Identical arithmetic on either axis. The pointer is
                    // measured in the container's own space, where the track
                    // is: a 10px pointer move inside a `scale(2)` container is
                    // 5px of track (#203). The conversion from track distance
                    // to scroll distance is the paint pass's own geometry
                    // (`ScrollbarTrack::scroll_for_drag`), so the thumb moves
                    // exactly as far as the pointer did (#400) — it used to
                    // divide by a track measured across the *content* box while
                    // paint drew one across the border box, and to ignore the
                    // 20px minimum thumb entirely.
                    let local = self
                        .doc
                        .as_ref()
                        .map(|doc| pointer_in_node(&doc.borrow().tree, node_id, x, y))
                        .unwrap_or((x, y));
                    let moved = (axis.along(local.0, local.1) - drag.start_pos) as f64;
                    let new_scroll = drag.track.scroll_for_drag(drag.start_scroll, moved);

                    let mut scroll_handler_to_fire: Option<usize> = None;
                    if let Some(doc) = &self.doc {
                        let mut d = doc.borrow_mut();
                        // Extract handler ID before mutable node access to avoid borrow conflicts
                        let handler_id = d
                            .tree
                            .nodes
                            .get(node_id)
                            .and_then(|n| n.attributes().get("data-onscroll"))
                            .and_then(|s| s.parse::<usize>().ok());
                        if let Some(node) = d.tree.nodes.get_mut(node_id) {
                            match axis {
                                ScrollAxis::Vertical => node.scroll_offset.1 = new_scroll,
                                ScrollAxis::Horizontal => node.scroll_offset.0 = new_scroll,
                            }
                            // Whole-container repaint: covers the thumb's old
                            // rect as well as its new one (see the mousedown
                            // arm).
                            d.tree.mark_scrolled(node_id);
                        }
                        d.tree.invalidation.dirty_nodes.insert(node_id);
                        if let Some(hid) = handler_id {
                            scroll_handler_to_fire = Some(hid);
                        }
                    }
                    let to_fire = scroll_handler_to_fire.and_then(|hid| {
                        self.doc
                            .as_ref()
                            .map(|doc| (hid, Self::scroll_event_for(&doc.borrow().tree, node_id)))
                    });
                    if let Some((handler_id, event)) = to_fire {
                        use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
                        dispatch_scroll_event(EventHandlerId(handler_id), event);
                    }
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }

                // Handle read-only text selection drag
                if self.text_selecting
                    && let Some(sel) = &mut self.text_selection
                    && !sel.dragged
                {
                    // Not a drag until the pointer leaves the press's spot.
                    let (px, py) = sel.press;
                    sel.dragged = (x - px).hypot(y - py) > 3.0;
                }
                // A drag-select in the focused text field (#3255).
                if self.extend_field_selection_to(x, y).is_some() {
                    actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Text));
                    self.hover_cursor = None;
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }
                if self.text_selecting && self.text_selection.as_ref().is_some_and(|s| s.dragged) {
                    self.extend_text_selection_to(x, y);
                    actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Text));
                    self.hover_cursor = None;
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }

                // Check resize edge for borderless windows. Deliberately AFTER
                // every live press gesture above, not before (#483): a
                // scrollbar thumb drag, a pointer-capture `Drag` (even one
                // forwarding to a captured render surface) and a read-only
                // text-selection drag each either returned above already or
                // (the surface-forwarding `Drag` case) left `drag_active`
                // true, so a stray resize-edge hit mid-gesture must not steal
                // the move and flip the cursor to a resize arrow instead of
                // tracking it. That used to drop the frame whenever the
                // pointer overshot the thumb's own extent (past the track
                // end) or wandered into the corner square, which never yields
                // to the thumb by design (#399/#439). Element DnD
                // (`pending_drag`/`active_dnd`) and the editor's own
                // drag-select already return above this point and need no
                // guard here.
                if self.scrollbar_drag.is_none() && !drag_active && !self.text_selecting {
                    if let Some(ref props) = self.window_props {
                        if props.borderless && props.resizable {
                            if let Some(inset) = props.resize_inset {
                                // Compared in one unit — logical (#299). `x`/`y`
                                // and the viewport are already logical, and
                                // `resize_inset` is documented as matching a CSS
                                // margin, so it is a CSS-pixel quantity to begin
                                // with; the old `inset * scale` against a physical
                                // `window_size` was compensating for a physical
                                // pointer.
                                if let Some(dir) = detect_resize_edge(x, y, vp_w, vp_h, inset)
                                    && !self.scrollbar_thumb_beats_resize(dir, x, y)
                                {
                                    // On a resize handle, over no content.
                                    self.note_title_tooltip_move(
                                        None,
                                        x,
                                        y,
                                        rinch_core::timer::now(),
                                    );
                                    // The arrow is not hover's cursor.
                                    self.hover_cursor = None;
                                    actions.push(AppAction::SetCursor(resize_direction_to_cursor(
                                        &dir,
                                    )));
                                    return actions;
                                }
                            }
                        }
                    }
                }

                // Update hover state and cursor
                let mut tooltip_hit = None;
                if let Some(doc) = self.doc.clone() {
                    let doc = &doc;
                    // `hovered` is the hit (the block, for an IFC's text),
                    // which the surface and editor lookups below ask about;
                    // `target` the element under the pointer (an inline one
                    // in the text), which `:hover`, the cursor, the enter and
                    // leave handlers and the tooltip take, as in Chrome
                    // (#2648).
                    let HoverAt {
                        hovered,
                        target,
                        cursor: cursor_style,
                        ..
                    } = self.hover_at(doc, x, y);
                    // Don't request redraw — AboutToWait batches dirty state.
                    actions.push(AppAction::SetCursor(cursor_style));
                    tooltip_hit = Some(target);

                    // A press on a surface holds its pointer until the release
                    // (`SurfaceEvent`'s capture note): the move is that surface's,
                    // in its coordinates, wherever it is, and no surface hears
                    // an enter or a leave meanwhile.
                    let pointer = crate::render_surface::current_pointer(false);
                    let captured = self
                        .surface_captures
                        .iter()
                        .find(|c| c.pointer == pointer.id)
                        .map(|c| (c.surface, c.node));
                    if let Some((sid, nid)) = captured {
                        let (local_x, local_y) = {
                            let d = doc.borrow();
                            Self::surface_local_coords(&d.tree, nid, x, y)
                        };
                        crate::render_surface::dispatch_surface_pointer(
                            sid,
                            crate::render_surface::PointerPhase::Move,
                            local_x,
                            local_y,
                            crate::render_surface::current_pointer(true),
                        );
                    } else {
                        // Dispatch MouseMove + MouseEnter/MouseLeave to render surfaces.
                        // During an active drag with forward_surface_events, dispatch MouseMove
                        // to the captured surface even when the mouse is outside its bounds
                        // (pointer capture semantics).
                        let new_surface = if let Some(hit_id) = hovered {
                            let d = doc.borrow();
                            Self::find_render_surface_at_full(&d.tree, hit_id, x, y)
                        } else {
                            None
                        };

                        let new_surface_entry =
                            new_surface.as_ref().map(|(id, nid, _, _)| (*id, *nid));

                        if new_surface_entry != self.hovered_surface {
                            if !drag_active {
                                // Normal (non-drag) path: dispatch enter/leave
                                if let Some((old_id, _)) = self.hovered_surface {
                                    crate::render_surface::dispatch_surface_event(
                                        old_id,
                                        crate::render_surface::SurfaceEvent::MouseLeave,
                                    );
                                }
                                if let Some((sid, _, lx, ly)) = &new_surface {
                                    crate::render_surface::dispatch_surface_event(
                                        *sid,
                                        crate::render_surface::SurfaceEvent::MouseEnter {
                                            x: *lx,
                                            y: *ly,
                                        },
                                    );
                                }
                                self.hovered_surface = new_surface_entry;
                            }
                            // During drag: don't update hovered_surface or send
                            // enter/leave — the captured surface keeps getting events.
                        }

                        if let Some((surface_id, _, local_x, local_y)) = new_surface {
                            // Mouse is over a surface — dispatch with hit-tested coords
                            crate::render_surface::dispatch_surface_pointer(
                                surface_id,
                                crate::render_surface::PointerPhase::Move,
                                local_x,
                                local_y,
                                crate::render_surface::current_pointer(false),
                            );
                        } else if drag_active && drag_forward_surface {
                            // Mouse is OFF any surface during a drag with forwarding.
                            // Pointer capture: dispatch to the captured surface with
                            // coordinates relative to its bounds (may be negative or
                            // beyond width/height).
                            if let Some((captured_sid, captured_nid)) = self.hovered_surface {
                                let d = doc.borrow();
                                let (local_x, local_y) =
                                    Self::surface_local_coords(&d.tree, captured_nid, x, y);
                                drop(d);
                                crate::render_surface::dispatch_surface_pointer(
                                    captured_sid,
                                    crate::render_surface::PointerPhase::Move,
                                    local_x,
                                    local_y,
                                    crate::render_surface::current_pointer(false),
                                );
                            }
                        }
                    }

                    // Link and image hover for editors that asked for them: the
                    // move's one hit test, and nothing at all while no editor
                    // has a hover callback. Last, because the callbacks are app
                    // code that may change the document the hit above was taken
                    // in — so the image under the pointer is read before any
                    // link hover callback runs, not after.
                    #[cfg(feature = "windowing")]
                    {
                        let image_hover = crate::editor::image_hover_wanted()
                            .then(|| hovered.and_then(|hit| self.editor_image_at_hit(hit)));
                        if crate::editor::link_hover_wanted() {
                            self.update_editor_link_hover(hovered, x, y);
                        }
                        if let Some(image_hover) = image_hover {
                            crate::editor::set_image_hover(self.input_doc(), image_hover);
                        }
                    }
                }
                // The `title` tooltip (#1646): (re)start the rest timer, or
                // take down one that no longer describes what the pointer is
                // over. Shown or hidden at `AboutToWait`.
                if let Some(hovered) = tooltip_hit {
                    self.note_title_tooltip_move(hovered, x, y, rinch_core::timer::now());
                }
            }
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            } => {
                // A missed release was already healed at the top of
                // `handle_event`, ahead of the text menu (issue #381).

                // Additive: fire data-onmousedown before the resize/drag/scroll/
                // click logic below (which can early-return).
                self.dispatch_mouse_attr(
                    "data-onmousedown",
                    x,
                    y,
                    events::MouseButton::Left,
                    vp_w,
                    vp_h,
                );

                // Check resize edge for borderless windows
                if let Some(ref props) = self.window_props {
                    if props.borderless && props.resizable {
                        if let Some(inset) = props.resize_inset {
                            // One unit — logical; see the `MouseMove` twin above.
                            if let Some(dir) = detect_resize_edge(x, y, vp_w, vp_h, inset)
                                && !self.scrollbar_thumb_beats_resize(dir, x, y)
                            {
                                actions.push(AppAction::DragResizeWindow(dir));
                                return actions;
                            }
                        }
                    }
                }

                // Multi-click detection, on rinch's clock (#2842): the
                // virtual one under the test harness, so a second click
                // `advance_time` puts 501 ms on is a single click.
                let now = rinch_core::timer::now();
                let elapsed = now.duration_since(self.last_click_time);
                let (last_x, last_y) = self.last_click_pos;
                let distance = ((x - last_x).powi(2) + (y - last_y).powi(2)).sqrt();

                const DOUBLE_CLICK_TIMEOUT: rinch_platform::Duration =
                    rinch_platform::Duration::from_millis(500);
                const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

                if elapsed < DOUBLE_CLICK_TIMEOUT && distance < DOUBLE_CLICK_DISTANCE {
                    self.click_count = (self.click_count % 3) + 1;
                } else {
                    self.click_count = 1;
                }

                self.last_click_time = now;
                self.last_click_pos = (x, y);
                // The second press of a run arms `data-ondblclick` for its
                // release (#3341); any other press disarms it.
                self.arm_dblclick(x, y);

                // New editor (M5): a left click inside an editor places the cursor
                // (and arms a drag-select). This MUST run in the Left-specific arm —
                // the general MouseDown arm below never sees left buttons (the cause
                // of the original "click does nothing" bug).
                //
                // Not when the press is on a scrollbar: a scroller holding an
                // editor paints its bar over the editor's edge, and a press on
                // the thumb or the track is the scroller's (as in Chrome), not a
                // click in the text. The scrollbar check below takes it. The
                // same holds for a draggable under the bar (below).
                //
                // Searched once per press: the scrollbar branch below takes
                // this answer. Nothing between here and there lays out, so
                // the bar and its track are where they were.
                let scrollbar_hit = self
                    .doc
                    .as_ref()
                    .and_then(|doc| find_scrollbar_hit(&doc.borrow().tree, x, y));
                let on_scrollbar = scrollbar_hit.is_some();
                #[cfg(feature = "windowing")]
                if !on_scrollbar
                    && self.try_new_editor_click(
                        x,
                        y,
                        scale_factor,
                        window_size,
                        self.click_count,
                        self.modifier_state(),
                    )
                {
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }

                // Update :active and :focus pseudo-class state, and move the
                // keyboard claim. Don't request redraw here — AboutToWait will
                // pick up the dirty styles and batch them into a single repaint.
                // Not on a press that reaches here with a `<select>` popup
                // still open, which is one on the list's own scrollbar
                // (`handle_open_select_press`): the list keeps the keyboard,
                // and the claim would put `:focus` on its panel.
                if !self.is_select_open() {
                    self.claim_press_focus(x, y, true);
                }

                // Check for draggable element — enter pending drag instead of
                // immediate click handling. An IFC's text is hit as its root,
                // so the walk starts where the click walk starts, at the text
                // node under the glyphs (`event_target_at`): an inline
                // `<span draggable>` or `<a draggable>` in a paragraph is on
                // the way, as Chrome starts its drag (#2233).
                let draggable_node = if let Some(doc) = &self.doc {
                    let d = doc.borrow();
                    if let Some(hit_id) = self.shared_hit(&d, x, y) {
                        let from = self.shared_event_target(&d, x, y).unwrap_or(hit_id);
                        Self::find_draggable(&d.tree, from)
                    } else {
                        None
                    }
                } else {
                    None
                };

                // Not when the press is on a scrollbar: a board of draggable
                // columns paints its bar over them, and a press on the thumb
                // or the track is the scroller's, as in Chrome.
                if let Some(drag_node_id) = draggable_node.filter(|_| !on_scrollbar) {
                    self.pending_drag = Some(PendingDrag {
                        node_id: drag_node_id,
                        mousedown_pos: (x, y),
                    });
                    // Don't fire click yet — wait for threshold or mouseup
                    return actions;
                }

                // The scrollbar hit, searched above.
                if let Some(hit) = scrollbar_hit {
                    let ScrollbarHit {
                        node_id,
                        axis,
                        track,
                    } = hit;
                    let mut scroll_handler_to_fire: Option<usize> = None;
                    if let Some(doc) = &self.doc {
                        let mut d = doc.borrow_mut();
                        // Jump-to-click: a position along the track maps
                        // linearly onto the scroll range, on either axis, read
                        // along the one that was hit. The track is measured in
                        // the container's own space — the space the painted
                        // thumb lives in — so the pointer is mapped into it
                        // rather than compared against a window-space origin,
                        // which under a `scale()` ancestor is a different unit
                        // (#203). The track itself comes from the paint pass
                        // (#400), so the press and the thumb agree about where
                        // the track's ends are.
                        //
                        // A press on the thumb itself grabs it in place (#443):
                        // only the motion after it scrolls, as in every browser
                        // and toolkit. Jumping there made the thumb leap so its
                        // leading edge landed under the pointer before the drag
                        // began. The thumb is the one paint draws at the
                        // current offset — the same `thumb_contains` the resize
                        // zone asks (#399, #420).
                        let local = pointer_in_node(&d.tree, node_id, x, y);
                        let along = axis.along(local.0, local.1) as f64;
                        let current = d
                            .tree
                            .nodes
                            .get(node_id)
                            .map(|n| match axis {
                                ScrollAxis::Vertical => n.scroll_offset.1,
                                ScrollAxis::Horizontal => n.scroll_offset.0,
                            })
                            .unwrap_or(0.0);
                        let on_thumb = track.thumb_contains(current, along);
                        let new_scroll = if on_thumb {
                            current
                        } else {
                            // On the grid `mark_scrolled` keeps (#1543), so a
                            // jump that snaps to where it is moves nothing.
                            d.tree.snap_scroll_offset(track.scroll_for_click(along))
                        };

                        // A press that moved nothing dirties nothing and
                        // fires no `onscroll`: the first scroll is the first
                        // move's. That is every grab, and a track press whose
                        // jump clamps to the offset it already has — past the
                        // thumb at the far end, before it at the start (#444,
                        // the #1135 review's L3).
                        if new_scroll != current {
                            let handler_id = d
                                .tree
                                .nodes
                                .get(node_id)
                                .and_then(|n| n.attributes().get("data-onscroll"))
                                .and_then(|s| s.parse::<usize>().ok());
                            if let Some(node) = d.tree.nodes.get_mut(node_id) {
                                match axis {
                                    ScrollAxis::Vertical => node.scroll_offset.1 = new_scroll,
                                    ScrollAxis::Horizontal => node.scroll_offset.0 = new_scroll,
                                }
                                // The thumb lives inside the container's own layout
                                // rect, which `compute_dirty_region` unions whole —
                                // so marking the container paint-dirty covers where
                                // the thumb was as well as where it now is, and the
                                // software renderer leaves no #173-style trail.
                                d.tree.mark_scrolled(node_id);
                            }
                            d.tree.invalidation.dirty_nodes.insert(node_id);
                            if let Some(hid) = handler_id {
                                scroll_handler_to_fire = Some(hid);
                            }
                        }

                        self.scrollbar_drag = Some(ScrollbarDrag {
                            node_id,
                            axis,
                            // In the container's own space, like the ratio
                            // above and like every later move.
                            start_pos: axis.along(local.0, local.1),
                            start_scroll: new_scroll,
                            track,
                        });
                    }
                    let to_fire = scroll_handler_to_fire.and_then(|hid| {
                        self.doc
                            .as_ref()
                            .map(|doc| (hid, Self::scroll_event_for(&doc.borrow().tree, node_id)))
                    });
                    if let Some((handler_id, event)) = to_fire {
                        use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
                        dispatch_scroll_event(EventHandlerId(handler_id), event);
                    }
                    actions.push(AppAction::RequestRedraw);
                } else {
                    let drag_action = self.handle_click(x, y, scale_factor, vp_w, vp_h);
                    actions.extend(drag_action);
                }
            }
            PlatformEvent::MouseDown { x, y, button } => {
                // Another button's press ends a left run, as Chrome counts
                // clicks per button: left, right, left is no double click
                // (#3341) and selects no word. It also disarms a double
                // click whose second left press is still held (#3362): in
                // Chrome that press's release then fires no `dblclick`.
                self.click_count = 0;
                self.dblclick_press = None;
                self.dispatch_mouse_attr(
                    "data-onmousedown",
                    x,
                    y,
                    Self::core_button(button),
                    vp_w,
                    vp_h,
                );

                let mut handled = false;
                // An editor press is resolved on the tree as it was pressed, and
                // the app's `data-oncontextmenu` claim is looked up on it too —
                // both BEFORE the caret moves. Moving the caret re-runs the
                // editor's decorations, which can re-render the very run the
                // press landed on (a spellchecker that withdraws its squiggle
                // once the caret is inside the word), and nothing lays the
                // document out again before the next read: a claim walk would
                // start from a detached node, and a second caret resolution
                // would map `(x, y)` against a text node with no layout and
                // land at the block start (review of #836). The web backend
                // orders it the same way (`rinch-web`'s `editor_input`).
                #[cfg(feature = "windowing")]
                let editor_press = if button == MouseButton::Right {
                    self.resolve_editor_context_press(x, y)
                } else {
                    None
                };
                // Focus, for every button (issue #452): a browser's mousedown
                // focuses the nearest focusable ancestor of what it lands on
                // whatever the button, and before `contextmenu` fires — so the
                // claim runs ahead of both the app's `data-oncontextmenu` and
                // the built-in text menu. A press on an editor is someone
                // else's to place, whatever the button, and the claim stays
                // out of it, as the left arm hands it to
                // `try_new_editor_click` before its own claim runs. Asked of
                // the hit rather than of `editor_press`, which is resolved
                // for a right press only: a middle press in a focused editor
                // inside a `tabindex` wrapper handed the keyboard to the
                // wrapper (review of #1140). Chrome keeps it on the
                // contenteditable.
                #[cfg(feature = "windowing")]
                let editor_owns_press = editor_press.is_some()
                    || matches!(
                        self.text_target_at(x, y),
                        Some(super::text_context_menu::TextTarget::Editor(_))
                    );
                #[cfg(not(feature = "windowing"))]
                let editor_owns_press = false;
                if !editor_owns_press {
                    self.claim_press_focus(x, y, false);
                }
                if button == MouseButton::Right {
                    let mods = self.modifier_state();
                    let claim = self.doc.as_ref().and_then(|doc| {
                        let hit_id = {
                            let d = doc.borrow();
                            self.shared_target(&d, x, y)
                        }?;
                        Self::oncontextmenu_handler_at(doc, hit_id)
                    });
                    if let Some(claim) = claim {
                        // The app claimed the press over an editor: place the
                        // caret (and take the keyboard, as the web's mousedown
                        // does) before its handler runs, so a handler drawing its
                        // own menu — a spellchecker's suggestions — reads the
                        // word under the pointer off `EditorHandle::selection`.
                        #[cfg(feature = "windowing")]
                        if let Some(press) = &editor_press
                            && crate::editor::editor_for_doc(self.doc_key(), press.container)
                                .is_some()
                        {
                            self.set_focus_target(FocusTarget::Editor(press.container));
                            self.editor_goal_x = None;
                            self.apply_editor_context_press(press);
                            self.refresh_editor_overlays();
                        }
                        Self::fire_oncontextmenu(claim, x, y, vp_w, vp_h, mods);
                        actions.push(AppAction::RequestRedraw);
                        handled = true;
                    }
                }
                // Nothing handled a right press: on a text target it is the
                // built-in Cut / Copy / Paste / Select all menu's gesture
                // (issue #813), which runs the click path itself and reports
                // so. A `data-oncontextmenu` above the field keeps winning.
                if !handled
                    && button == MouseButton::Right
                    && self.text_context_menu_gesture(
                        x,
                        y,
                        vp_w,
                        vp_h,
                        &mut actions,
                        #[cfg(feature = "windowing")]
                        editor_press,
                    )
                {
                    handled = true;
                }
                if !handled {
                    // Non-left button clicks (or right-click with no contextmenu handler):
                    // use handle_click_with_button so the surface gets focus.
                    let click_actions =
                        self.handle_click_with_button(x, y, scale_factor, button, vp_w, vp_h);
                    actions.extend(click_actions);
                }
            }
            PlatformEvent::MouseUp { x, y, button } => {
                self.dispatch_mouse_attr(
                    "data-onmouseup",
                    x,
                    y,
                    Self::core_button(button),
                    vp_w,
                    vp_h,
                );

                // A gesture ends on the release of the button that started it
                // (issue #1087). Every gesture ended below except the
                // pointer-capture `Drag` — the element drag, the scrollbar
                // thumb, the text-selection and editor drag-selects, `:active`
                // — is armed only by a left press, so a right or middle release
                // while the left button is still held is a chord, not their
                // end: it used to drop a live element drag wherever the pointer
                // was. `Drag` records the button that armed it and checks it
                // itself (`finish_drag_for_button`). The release still reaches
                // `data-onmouseup` above and a focused render surface below,
                // which are told which button it was.
                let primary = button == MouseButton::Left;
                // A double click's second release (#3341), read before the
                // drags below end: a press that became a drag is no click.
                let dblclick_press = if primary {
                    self.take_dblclick_press()
                } else {
                    None
                };

                // New editor (M5): end any drag-select.
                #[cfg(feature = "windowing")]
                if primary {
                    crate::editor::end_drag(self.input_doc());
                }

                // ── Drag-and-drop: complete or cancel ─────────────────────
                if !primary {
                    // A chord: the element drag, pending or active, stays live.
                } else if let Some(pending) = self.pending_drag.take() {
                    // Threshold was never crossed — fire normal click instead
                    let (px, py) = pending.mousedown_pos;
                    let click_actions = self.handle_click(px, py, scale_factor, vp_w, vp_h);
                    actions.extend(click_actions);
                } else if let Some(drag) = self.active_dnd.take() {
                    // Check if dropping on a surface
                    if let Some((surface_sid, surface_nid)) = self.drag_over_surface.take() {
                        // Dispatch Drop to the surface
                        if let Some(doc) = &self.doc {
                            let d = doc.borrow();
                            let (lx, ly) = Self::surface_local_coords(&d.tree, surface_nid, x, y);
                            drop(d);
                            crate::render_surface::dispatch_surface_event(
                                surface_sid,
                                crate::render_surface::SurfaceEvent::Drop { x: lx, y: ly },
                            );
                            // Also send DragLeave after Drop (cleanup)
                            crate::render_surface::dispatch_surface_event(
                                surface_sid,
                                crate::render_surface::SurfaceEvent::DragLeave,
                            );
                        }
                    } else if let Some(target_id) = drag.over_target {
                        // Dropping on a DOM element
                        if let Some(doc) = &self.doc {
                            Self::dispatch_drag_attr(doc, target_id, "data-ondrop");
                            Self::dispatch_drag_attr(doc, target_id, "data-ondragleave");
                        }
                    }
                    self.end_active_dnd(&drag, vp_w, vp_h);
                    actions.push(AppAction::RequestRedraw);
                }

                // After the press's click, which a draggable's pending drag
                // ran just above: `click`, then `dblclick`, as in a browser.
                if let Some(pressed) = dblclick_press {
                    self.dispatch_dblclick(pressed, (x, y), (vp_w, vp_h));
                    actions.push(AppAction::RequestRedraw);
                }

                // The release of a press that started on a surface is that
                // surface's, wherever it happens. The release of the button
                // that started it frees the pointer, which then leaves the
                // surface if it is no longer over it; a release of another
                // button meanwhile is a chord (#1087): the surface hears it,
                // and keeps the pointer.
                let pointer = crate::render_surface::current_pointer(false);
                let captured = self
                    .surface_captures
                    .iter()
                    .position(|c| c.pointer == pointer.id)
                    .map(|i| {
                        let capture = self.surface_captures[i];
                        if capture.button == button {
                            self.surface_captures.remove(i);
                        }
                        capture
                    });
                if let Some(capture) = captured {
                    let (surface_id, surface_node) = (capture.surface, capture.node);
                    let ended = capture.button == button;
                    if let Some(doc) = self.doc.clone() {
                        let (local_x, local_y, now_over) = {
                            let d = doc.borrow();
                            let (lx, ly) = Self::surface_local_coords(&d.tree, surface_node, x, y);
                            let over = self.shared_hit(&d, x, y).and_then(|hit| {
                                Self::find_render_surface_at_full(&d.tree, hit, x, y)
                            });
                            (lx, ly, over)
                        };
                        crate::render_surface::dispatch_surface_pointer(
                            surface_id,
                            crate::render_surface::PointerPhase::Up(
                                crate::render_surface::SurfaceMouseButton::from_platform(button),
                            ),
                            local_x,
                            local_y,
                            pointer,
                        );
                        let now_over = now_over.map(|(sid, nid, lx, ly)| ((sid, nid), lx, ly));
                        if ended
                            && self.surface_captures.is_empty()
                            && self.hovered_surface != now_over.map(|(entry, _, _)| entry)
                        {
                            if let Some((old_id, _)) = self.hovered_surface {
                                crate::render_surface::dispatch_surface_event(
                                    old_id,
                                    crate::render_surface::SurfaceEvent::MouseLeave,
                                );
                            }
                            if let Some(((sid, _), lx, ly)) = now_over {
                                crate::render_surface::dispatch_surface_event(
                                    sid,
                                    crate::render_surface::SurfaceEvent::MouseEnter {
                                        x: lx,
                                        y: ly,
                                    },
                                );
                            }
                            self.hovered_surface = now_over.map(|(entry, _, _)| entry);
                        }
                    }
                } else if let Some(surface_id) = crate::render_surface::focused_surface_id() {
                    // A release with no press on a surface behind it goes to
                    // the focused surface, as it always has.
                    if let Some(doc) = &self.doc {
                        let surface_hit = {
                            let d = doc.borrow();
                            if let Some(hit_id) = self.shared_hit(&d, x, y) {
                                Self::find_render_surface_at(&d.tree, hit_id, x, y)
                            } else {
                                None
                            }
                        };
                        let (local_x, local_y) = surface_hit
                            .filter(|(sid, _, _)| *sid == surface_id)
                            .map(|(_, lx, ly)| (lx, ly))
                            .unwrap_or((x, y));
                        crate::render_surface::dispatch_surface_event(
                            surface_id,
                            crate::render_surface::SurfaceEvent::MouseUp {
                                x: local_x,
                                y: local_y,
                                button: crate::render_surface::SurfaceMouseButton::from_platform(
                                    button,
                                ),
                            },
                        );
                    }
                }

                rinch_core::finish_drag_for_button(x, y, Self::core_button(button));
                if primary {
                    self.scrollbar_drag = None;
                    self.text_selecting = false;
                    self.release_field_select();
                    self.release_held_link_click();

                    // Clear :active pseudo-class state on mouse release.
                    // Don't request redraw — AboutToWait batches dirty state.
                    if let Some(doc) = &self.doc {
                        doc.borrow_mut().update_active(None);
                    }
                }
            }
            PlatformEvent::MouseWheel {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                self.cursor_pos = Some((x, y));
                // A line wheel's default scroll glides (#2287) unless the app
                // turned that off. Taken, so nothing this wheel dispatches
                // reads it as its own.
                let glide =
                    std::mem::take(&mut self.smooth_wheel.line_wheel) && self.smooth_wheel.enabled;

                // One hit test serves both questions below — is the wheel
                // over a render surface, and which container does it scroll —
                // since nothing between them touches the document (#911).
                let hit = self
                    .doc
                    .as_ref()
                    .and_then(|doc| self.shared_hit(&doc.borrow(), x, y));

                // Check if scrolling over a render surface — dispatch and skip normal scroll
                let surface_consumed = if let Some(doc) = &self.doc {
                    let surface_hit = {
                        let d = doc.borrow();
                        if let Some(hit_id) = hit {
                            Self::find_render_surface_at(&d.tree, hit_id, x, y)
                        } else {
                            None
                        }
                    };
                    if let Some((surface_id, local_x, local_y)) = surface_hit {
                        // Ctrl+wheel zooms a surface with pointer events (a
                        // `Pinch`, as the browser backend reports it); every
                        // other wheel is a wheel.
                        let zoomed = self.modifiers.ctrl
                            && crate::render_surface::dispatch_surface_zoom(
                                surface_id,
                                local_x,
                                local_y,
                                // Desktop's `delta_y` is winit's sign, the
                                // opposite of the DOM's `deltaY` (a positive
                                // one scrolls content up: the wheel turned
                                // away from the user, which zooms in).
                                crate::render_surface::wheel_zoom_scale(-(delta_y as f32)),
                            );
                        if !zoomed {
                            crate::render_surface::dispatch_surface_event(
                                surface_id,
                                crate::render_surface::SurfaceEvent::MouseWheel {
                                    x: local_x,
                                    y: local_y,
                                    delta_x: delta_x as f32,
                                    delta_y: delta_y as f32,
                                },
                            );
                        }
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };

                // The element's own `onwheel`, then its ancestors', nearest
                // first; one that consumes the wheel scrolls nothing. The
                // handlers get the DOM's sign, the opposite of winit's.
                // From the element under the pointer, an inline one in a
                // paragraph's text included (#2648).
                let wheel_consumed = !surface_consumed
                    && self.move_target(x, y).is_some_and(|hit| {
                        let event = events::WheelEvent::new(-delta_x as f32, -delta_y as f32, x, y)
                            .with_modifiers(self.modifier_state());
                        self.offer_element_wheel(hit, &event)
                    });
                if wheel_consumed {
                    actions.push(AppAction::RequestRedraw);
                }

                // Shift turns a plain vertical wheel sideways where the
                // platform does (`WheelEvent::scroll_deltas`: Linux and
                // Windows, as Chrome and Firefox scroll there; not macOS,
                // which sends a Shift mouse wheel sideways itself and keeps a
                // trackpad with Shift held vertical). Only the default scroll:
                // the `onwheel` payload above keeps the deltas as they came.
                let (delta_x, delta_y) = if self.modifiers.shift
                    && delta_x == 0.0
                    && events::shift_wheel_turns_sideways()
                {
                    (delta_y, 0.0)
                } else {
                    (delta_x, delta_y)
                };

                if !surface_consumed
                    && !wheel_consumed
                    && let Some(doc) = &self.doc
                {
                    if let Some(hit_node) = hit {
                        let mut doc_mut = doc.borrow_mut();
                        // One container takes the whole wheel
                        // (`wheel_scroll_target`): the nearest from the hit up
                        // that can still move toward it, so a list at its end
                        // chains to the scroller around it, and a diagonal
                        // wheel is not split across two containers (Chrome and
                        // Firefox send it to one). The walk falls back to the
                        // container under the point when the hit is in another
                        // branch (a fixed overlay). `lock_scroll` (#474) is in
                        // the rule: a container outside an open `Modal`/
                        // `Drawer` cannot move, on either route — it gates
                        // here, at the *arm*, rather than restyling the body
                        // (see `RinchDocument::set_scroll_locked`).
                        //
                        // `scrolled` keeps (container, handler) for the
                        // container if it moved; the payload is read back off
                        // the node once both axes have been applied, so a
                        // diagonal's single `onscroll` carries both offsets.
                        let mut scrolled: Vec<(u64, usize)> = Vec::new();
                        let target =
                            wheel_scroll_target(&doc_mut.tree, hit_node, x, y, -delta_x, -delta_y);
                        let moves_on = |doc: &RinchDocument, axis| {
                            target.filter(|&id| {
                                rinch_dom::paint::scrollbar::overflows(&doc.tree, id, axis)
                            })
                        };

                        // Vertical scrolling
                        if delta_y.abs() > 0.0
                            && let Some(scroll_node_id) = moves_on(
                                &doc_mut,
                                rinch_dom::paint::scrollbar::ScrollbarAxis::Vertical,
                            )
                        {
                            if glide {
                                // A glide moves nothing yet: its frames do,
                                // from the `AboutToWait` clock
                                // (`tick_wheel_scroll`), each a scroll write
                                // and an `onscroll` of its own.
                                self.smooth_wheel.animate(
                                    &doc_mut,
                                    scroll_node_id,
                                    smooth_wheel::WheelAxis::Vertical,
                                    -delta_y,
                                );
                            } else {
                                let (moved, handler_id) = Self::scroll_vertically_by(
                                    &mut doc_mut,
                                    scroll_node_id,
                                    -delta_y,
                                );
                                if moved {
                                    self.scene_dirty = true;
                                    if let Some(hid) = handler_id {
                                        scrolled.push((scroll_node_id, hid));
                                    }
                                }
                            }
                        }

                        // Horizontal scrolling
                        if delta_x.abs() > 0.0
                            && let Some(scroll_node_id) = moves_on(
                                &doc_mut,
                                rinch_dom::paint::scrollbar::ScrollbarAxis::Horizontal,
                            )
                        {
                            if glide {
                                self.smooth_wheel.animate(
                                    &doc_mut,
                                    scroll_node_id,
                                    smooth_wheel::WheelAxis::Horizontal,
                                    -delta_x,
                                );
                            } else {
                                let (moved, handler_id) = Self::scroll_horizontally_by(
                                    &mut doc_mut,
                                    scroll_node_id,
                                    -delta_x,
                                );
                                if moved {
                                    self.scene_dirty = true;
                                    if let Some(hid) = handler_id
                                        && !scrolled.iter().any(|(n, _)| *n == scroll_node_id)
                                    {
                                        scrolled.push((scroll_node_id, hid));
                                    }
                                }
                            }
                        }

                        // Read the payloads only now, after both axes have been
                        // applied: a diagonal fires one event and it must carry
                        // both new offsets (#177).
                        let to_fire: Vec<(usize, rinch_core::events::ScrollEvent)> = scrolled
                            .iter()
                            .map(|&(node_id, handler_id)| {
                                (handler_id, Self::scroll_event_for(&doc_mut.tree, node_id))
                            })
                            .collect();
                        drop(doc_mut);
                        for (handler_id, event) in to_fire {
                            use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
                            dispatch_scroll_event(EventHandlerId(handler_id), event);
                        }
                        actions.push(AppAction::RequestRedraw);
                    }
                }
            }
            PlatformEvent::PointerCancel => {
                if self.cancel_pointer_interaction(vp_w, vp_h) {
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
            PlatformEvent::WindowFocus(focused) => {
                // Modifiers a debug `mouse_down` is holding are released with
                // the keyboard, as a physical key would be: a window that lost
                // focus holds no key down, and the matching debug `mouse_up`
                // may never come.
                #[cfg(feature = "debug")]
                if !focused {
                    if let Some(m) = self.debug_modifiers_to_restore.take() {
                        self.modifiers = m;
                    }
                }
                // Notify-and-retain (issue #147, decision 1): the in-document
                // claim survives an alt-tab — releasing it would fire
                // `data-onchange` on every window switch, a straight #226
                // regression — but a registered target is told, and told again
                // when the window comes back, so it can hide its caret and idle
                // its blink timer. `ime_state()` reports disabled meanwhile.
                // A window that lost focus may not be sent the release of a
                // drag in progress (issues #381, #1028: every gesture
                // `heal_missed_release` ends) — on Windows it goes to the
                // window that took focus. On X11/Wayland the implicit pointer
                // grab still delivers it, and a blur can be a transient
                // keyboard grab (a global hotkey, Alt+Tab) mid-drag: that
                // healthy drag is cancelled too. Accepted — a cancel, never a
                // wrong commit.
                if !focused && self.heal_missed_release(vp_w, vp_h, None) {
                    actions.push(AppAction::RequestRedraw);
                }
                if self.window_focused != focused {
                    self.window_focused = focused;
                    if !focused {
                        // A native menu closes when its window loses the
                        // keyboard; so does the built-in text menu (#813). The
                        // field's claim itself is kept, as below.
                        self.close_text_context_menu();
                        // So does a native `<select>`'s popup, in a browser as
                        // on every desktop toolkit; the control keeps the
                        // keyboard, as a closed one would (#1171). And a popup
                        // built on a key entry (the `Select` component's list):
                        // the claim is kept, so `notify_focus_moved` would see
                        // focus still inside it and close nothing.
                        if self.is_select_open() {
                            self.close_select_popup_returning_focus();
                        }
                        rinch_core::notify_window_blurred(self.doc_key());
                        // The app-wide key listeners forget nothing here: the
                        // release of a key held across the blur may come in
                        // another of the app's windows, and goes to the
                        // listeners that heard its press (#3062).
                        // The matching `KeyUp` of anything held across the blur
                        // goes to the window that took the keyboard, so the
                        // Enter/Space activation latch (issue #228) would stay
                        // armed and swallow the first press after we come back.
                        // A window that lost focus holds no key down.
                        //
                        // Still load-bearing after #463, and only for a backend
                        // that answers `KeyRepeat::Unknown` — one that reports
                        // repeat needs no clearing at all, which is the point:
                        // this heal is itself a second event, and a second
                        // event can be swallowed too (a WM grab need not blur).
                        self.node_activation_held = None;
                    }
                    if let FocusTarget::Node(id) = self.focus_target {
                        let doc_key = self.doc_key();
                        if focused {
                            crate::focus_registry::notify_focus_gained(doc_key, id);
                        } else {
                            crate::focus_registry::notify_focus_lost(doc_key, id);
                        }
                    }
                    self.scene_dirty = true;
                    actions.push(AppAction::RequestRedraw);
                }
                // The element's own `blur` / `focus` (#2731), before the
                // window's state is published, so a reader of
                // `window_focused()` sees them done.
                self.fire_focus_events();
                // Last, so a reader of `window_focused` (#1770) runs after the
                // app's own blur handling above: keys released, menus closed,
                // the drag healed, key entries told.
                self.publish_window_state(crate::window::WindowFacts {
                    focused: Some(focused),
                    ..Default::default()
                });
            }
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
            PlatformEvent::Ime(ime) => {
                // Route IME composition through the focus arbiter (design A10),
                // exactly like KeyDown: whichever text target holds focus consumes
                // it. IME is a shared runtime service, not a per-widget path.
                match self.focus_target {
                    #[cfg(feature = "windowing")]
                    FocusTarget::Editor(container) => {
                        if let Some(handle) =
                            crate::editor::editor_for_doc(self.doc_key(), container)
                        {
                            self.dispatch_editor_ime(&handle, ime);
                            self.refresh_editor_overlays();
                            self.resolve_and_repaint(vp_w, vp_h);
                            actions.push(AppAction::RequestRedraw);
                        } else {
                            // Focused editor unmounted out from under us.
                            self.focus_target = FocusTarget::None;
                            self.sync_keyboard_editor();
                        }
                    }
                    FocusTarget::Input(node_id) => {
                        // A disabled field composes nothing (issue #315).
                        // `dispatch_input_ime`'s `Preedit` arm writes
                        // `data-preedit` straight to the DOM without touching
                        // `live_focused_input_handler`, so it sat outside every
                        // gate the rest of that issue installed: a preedit
                        // painted into a disabled field, and — since `Commit`
                        // *is* gated — could never resolve. Probing here
                        // releases the claim through the same path a keystroke
                        // would, so a field that goes disabled mid-composition
                        // ends up in exactly one state whichever event lands
                        // first.
                        // An input method enabled changes nothing on screen:
                        // its redraw presented the same frame again (#2698).
                        // Nor does the empty composition winit's Wayland text
                        // input clears at each keyboard enter and leave, when
                        // none was showing (#2763).
                        let changes = !matches!(ime, ImeEvent::Enabled)
                            && (self.live_focused_input_handler().is_none()
                                || self.dispatch_input_ime(node_id, ime));
                        if changes {
                            actions.push(AppAction::RequestRedraw);
                        }
                    }
                    // A registered custom text component (issue #176) consumes
                    // the same portable `ImeEvent` as the two built-in engines
                    // — the routing half of "IME is a shared runtime service",
                    // not a parallel path.
                    FocusTarget::Node(node_id) => {
                        // Self-heal a stale claim before delivering, exactly
                        // like the KeyDown arm: node ids are recycled slab
                        // indices, so a claim whose node was unmounted must not
                        // keep the OS composing into nothing.
                        if !self.node_target_is_live(node_id) {
                            self.set_focus_target(FocusTarget::None);
                        } else if crate::focus_registry::offer_ime(self.doc_key(), node_id, &ime) {
                            actions.push(AppAction::RequestRedraw);
                        }
                    }
                    // Surfaces and no focus do not consume IME.
                    _ => {}
                }
            }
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
                // OS file drag entered or is moving over the window.
                // Hit-test the drag position and fire data-onfiledragenter
                // on the first ancestor with that attribute (like ondragenter for
                // internal DnD).
                let (position, path) = match &event {
                    PlatformEvent::FileHoverEnter { path, position } => (*position, Some(path)),
                    PlatformEvent::FileDragMoved { position } => (*position, None),
                    _ => unreachable!(),
                };
                #[cfg(not(feature = "windowing"))]
                let _ = path;
                let (x, y) = (position.0 as f32, position.1 as f32);
                // Where a picture dropped here would land in an editor (#1649).
                #[cfg(feature = "windowing")]
                if self.note_file_drag((x, y), path.map(|p| p.as_path())) {
                    actions.push(AppAction::RequestRedraw);
                }
                if let Some(doc) = &self.doc {
                    // From the inline element under the point, as the
                    // element-drag drop target is found (#2246).
                    let hit_id = {
                        let d = doc.borrow();
                        self.shared_event_target(&d, x, y)
                    };
                    if let Some(hit_id) = hit_id {
                        let target = Self::find_file_drop_target(&doc.borrow().tree, hit_id);
                        let old_target = self.file_hover_target;
                        if target != old_target {
                            // Fire leave on old target, enter on new target
                            if let Some(old_id) = old_target {
                                Self::dispatch_drag_attr(doc, old_id, "data-onfiledragleave");
                            }
                            if let Some(new_id) = target {
                                Self::dispatch_drag_attr(doc, new_id, "data-onfiledragenter");
                            }
                            self.file_hover_target = target;
                            actions.push(AppAction::RequestRedraw);
                        }
                    }
                }
            }
            PlatformEvent::FileHoverCancelled => {
                // OS file drag left the window without dropping.
                if self.end_file_drag() {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            PlatformEvent::FileDropped { paths, position } => {
                // Files were dropped from the OS. Hit-test and dispatch to the
                // nearest ancestor with data-onfiledrop.
                let (x, y) = (position.0 as f32, position.1 as f32);
                if let Some(doc) = self.doc.clone() {
                    let doc = &doc;
                    // From the inline element under the point (#2246).
                    let hit_id = {
                        let d = doc.borrow();
                        self.shared_event_target(&d, x, y)
                    };
                    // An editor that takes pictures itself gets a drop of image
                    // files first; anything else is the app's file-drop handler's.
                    // What it does not take (the PDF dropped with a
                    // photo, a file only named like a picture) is the app's
                    // handler's still.
                    // The drop lands where its drop caret showed it would.
                    #[cfg(feature = "windowing")]
                    let indicated = self.file_drag.take().and_then(|drag| drag.caret);
                    #[cfg(feature = "windowing")]
                    if let Some(caret) = &indicated {
                        caret.handle.show_drop_caret(None);
                    }
                    #[cfg(feature = "windowing")]
                    let paths = self.editor_file_drop(x, y, paths, indicated);
                    if let Some(hit_id) = hit_id.filter(|_| !paths.is_empty()) {
                        let context = (x, y, vp_w, vp_h, self.modifier_state());
                        Self::dispatch_file_drop(doc, hit_id, paths, context);
                    }
                    // Clean up hover state
                    if let Some(target_id) = self.file_hover_target.take() {
                        Self::dispatch_drag_attr(doc, target_id, "data-onfiledragleave");
                    }
                    actions.push(AppAction::RequestRedraw);
                }
            }
            PlatformEvent::AboutToWait => {
                // A focused registered target `set_inner_html` freed (#1509):
                // release the claim now, so its `on_focus_lost` runs and the
                // claim is not left on a dead (or re-minted) id until the next
                // key, Tab or click. One scan of an empty list otherwise.
                if let FocusTarget::Node(id) = self.focus_target
                    && crate::focus_registry::was_freed(self.doc_key(), id)
                {
                    self.set_focus_target(FocusTarget::None);
                }
                // Was there anything to tick? Not: is anything still running
                // afterwards. A transition that *finishes* on this tick applies
                // its end value and then reports nothing active, and that last
                // tick is the one that puts the sheet in its open position. On
                // a shell whose first paint after the tap is slower than the
                // transition is long — Android's is around 300ms against a
                // 220ms slide — it is the *only* tick the transition ever gets,
                // so gating the repaint on "still running" drops every frame
                // there was.
                //
                // "Anything to tick" means anything the tick can *move*. A
                // paused animation stays in `active_animations` — its frozen
                // sample still has to reach `computed_style` on each cascade —
                // but it has nothing to advance, and counting it here marked
                // the scene dirty on every pass, which the Android loop reads
                // as a frame to present (#763). A running animation that the
                // tick judges unchanged moves nothing either (#3318), so the
                // scene is dirtied by the animations and transitions that drew
                // (#3344: a transition is judged as an animation is, and the
                // tick that ends one always draws its end value);
                // `had_running` still holds the drag auto-scroll's clock.
                // A window that cannot be seen, or a turn sooner than the
                // app's rate cap allows, ticks nothing (#3328, #3329).
                let may_tick = self.begin_animation_turn();
                let had_running = self.doc.as_ref().is_some_and(|doc| {
                    let d = doc.borrow();
                    !d.tree.animations.active_transitions.is_empty()
                        || d.tree.has_running_animations()
                });

                // Tick active CSS transitions — this updates interpolated values
                // in computed_style and marks affected nodes dirty.
                if let Some(doc) = &self.doc
                    && may_tick
                {
                    doc.borrow_mut().tick_transitions();
                }

                // Whether anything still runs is not what asks for a frame
                // (#3318): what the tick drew is (`animation_tick_drew`), and
                // `animation_deadline` wakes the loop for the rest.
                if let Some(doc) = &self.doc
                    && may_tick
                {
                    doc.borrow_mut().tick_animations();
                }

                // Transitions/animations modify computed_style directly — mark scene dirty
                // so build_scene() rebuilds the Vello scene with interpolated values.
                // An animation or a transition counts only when the tick wrote
                // a sample or ended it (#3318, #3344): one judged unchanged left
                // the frame on screen as it is, and `animation_deadline` wakes
                // the loop when it next moves.
                let drew = self.animation_tick_drew();
                if drew {
                    self.scene_dirty = true;
                }
                self.end_animation_turn(drew);

                // A drag resting in an edge band scrolls a frame's worth, and
                // keeps the clock turning for the next one.
                if self.tick_drag_auto_scroll(rinch_core::timer::now(), vp_w, vp_h, had_running) {
                    actions.push(AppAction::RequestRedraw);
                }
                // A field drag-select held outside its field scrolls it
                // toward the pointer each frame (#3255).
                if self.tick_field_select_auto_scroll() {
                    actions.push(AppAction::RequestRedraw);
                }
                // A wheel notch gliding (#2287) moves a frame's worth; the
                // clock stops once the last one has arrived.
                if self.tick_wheel_scroll() {
                    actions.push(AppAction::RequestRedraw);
                }

                if self.has_dirty_nodes() {
                    if self.resolve_and_repaint(vp_w, vp_h) {
                        actions.push(AppAction::RequestRedraw);
                    }
                }

                // Process any pending input focus request from effects
                // It applies any set_selection_range()/select() (issue #552)
                // after the focus request. A selection applied here is drawn:
                // the wake that sent it decided before this turn (#2608 review).
                if self.drain_focus_requests(true) {
                    actions.push(AppAction::RequestRedraw);
                }

                // Poll active video players for signal updates (position, duration, etc.)
                // and keep the render loop active while video is playing.
                let any_video = {
                    #[cfg(feature = "video")]
                    {
                        let active = rinch_video::is_video_active();
                        if active {
                            rinch_video::poll_active_players();
                        }
                        active
                    }
                    #[cfg(not(feature = "video"))]
                    {
                        false
                    }
                };

                // Video polling may have dirtied nodes (signal updates) — check again
                if any_video && self.has_dirty_nodes() {
                    if self.resolve_and_repaint(vp_w, vp_h) {
                        actions.push(AppAction::RequestRedraw);
                    }
                }

                // A tick that drew asks for its frame, the one that ended the
                // last animation (writing a fill, handing back the cascaded
                // values) as well as a moving one; a running animation or
                // transition the tick judged unchanged asks for none (#3318,
                // #3344). The tick that finished the last transition drew too
                // (it is in `transitions_ticked`): `tick_transitions` answers
                // only whether any still run, and its end value was once left
                // unpainted until something else asked for a frame — a step a
                // visible window's last frame hid, and the whole run for a
                // window shown again after the transition ended while it was
                // hidden (#3328).
                if drew || any_video {
                    actions.push(AppAction::RequestRedraw);
                }

                // Content a layout or scroll moved under a still mouse is
                // hovered (#2766), after every resolve above.
                if self.rehover_still_pointer(vp_w, vp_h, &mut actions) {
                    actions.push(AppAction::RequestRedraw);
                }

                // A pointer that has rested long enough shows its `title`
                // (#1646); a shown tooltip follows its `title`.
                if self.tick_title_tooltip(rinch_core::timer::now(), vp_w, vp_h) {
                    actions.push(AppAction::RequestRedraw);
                }
            }
            // `PlatformEvent` is `#[non_exhaustive]`: a future variant is a no-op
            // here until this match is taught about it.
            _ => {}
        }

        actions
    }
}

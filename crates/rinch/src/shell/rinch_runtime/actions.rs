//! Carrying out the app's actions, the pointer's pending moves, the per-turn work and the timed wakes.

use super::*;

impl RinchRuntime {
    /// Process the actions returned by RinchApp.
    pub(super) fn process_actions(
        &mut self,
        role: WindowRole,
        actions: Vec<AppAction>,
        event_loop: &dyn ActiveEventLoop,
    ) {
        for action in actions {
            match action {
                // Not for a window waiting for its renderer after a device
                // loss (#1788): nothing presents, so nothing paces the
                // redraws, and an animation would spin the loop. The rebuild
                // redraws it once it has its renderer.
                #[cfg(feature = "gpu-renderer")]
                AppAction::RequestRedraw if self.awaits_gpu(role) => {}
                // Paced to the display on the software renderer (#3317).
                AppAction::RequestRedraw => self.w(role).request_frame(),
                // The window's app agreed to its close (its close button,
                // `close_current_window`, a debug `close_app`): the process
                // ends with the main window, and DevTools just closes.
                AppAction::Exit => {
                    if self.close_soon(role) {
                        event_loop.exit();
                    }
                }
                AppAction::SetMinimized(minimized) => {
                    if let Some(w) = &self.w(role).window {
                        w.set_minimized(minimized);
                    }
                }
                AppAction::SetMaximized(_) => {
                    // Toggle maximize: the app doesn't know current state,
                    // so we toggle it here.
                    if let Some(w) = &self.w(role).window {
                        let is_max = w.is_maximized();
                        w.set_maximized(!is_max);
                    }
                }
                // DevTools is opened and closed by F12, not hidden.
                AppAction::SetVisible(_) if role == WindowRole::DevTools => {}
                AppAction::SetVisible(visible) => {
                    // The app decides now: no pending re-show (#1523).
                    self.w(role).layer_awaiting_output = false;
                    if visible {
                        self.show_role(role, event_loop);
                    } else {
                        self.hide_role(role);
                    }
                }
                AppAction::DragWindow => {
                    // A layer surface has no compositor move (#1523).
                    if !self.w(role).start_layer_gesture(GestureKind::Move) {
                        if let Some(w) = &self.w(role).window {
                            let _ = w.drag_window();
                        }
                    }
                }
                AppAction::DragResizeWindow(dir) => {
                    if !self.w(role).start_layer_gesture(GestureKind::Resize(dir)) {
                        if let Some(w) = &self.w(role).window {
                            let _ = w.drag_resize_window(dir);
                        }
                    }
                }
                AppAction::SetCursor(style) => {
                    if self.w(role).applied_cursor == Some(style) {
                        continue;
                    }
                    let win = self.w(role);
                    if let Some(w) = &win.window {
                        w.window.set_cursor(winit::cursor::Cursor::from(
                            Self::cursor_style_to_winit(style),
                        ));
                        win.applied_cursor = Some(style);
                    }
                }
                AppAction::ToggleDevTools => {
                    self.toggle_devtools(event_loop);
                }
                // Desktop keeps the runtime's DOM menu (issue #813): this is
                // only ever emitted under a presentation the desktop shell
                // never asks for.
                AppAction::ShowTextContextMenu => {}
            }
        }
    }
}

impl RinchRuntime {}

impl RinchRuntime {
    /// Carry out what [`super::os_file_drag::OsFileDrag`] answered for a drag
    /// event (accept the drag, ask for its URI list, log), then hand the app
    /// the events it produced, in order.
    pub(super) fn run_file_drag_steps(
        &mut self,
        role: WindowRole,
        steps: Vec<super::os_file_drag::DragStep>,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let mut host = WinitDragHost {
            event_loop,
            events: Vec::new(),
        };
        super::os_file_drag::run_steps(&mut self.w(role).os_file_drag, steps, &mut host);
        for event in host.events {
            self.dispatch_event(role, event, event_loop);
        }
    }
}

impl ShellWindow {
    /// This window's pointer lock goes through it (#2092; each window its
    /// own host, #2416).
    pub(super) fn install_pointer_lock_host(&mut self) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        // Where the window is the event thread's, so are its raw input and its
        // lock (#3893).
        if let Some(id) = crate::shell::event_host::raw::routed_window(&*window.window) {
            self.app.route_raw_on_event_thread(id);
        }
        crate::pointer_lock::set_pointer_lock_host_for(
            self.facts_key,
            Some(Box::new(crate::shell::pointer_lock::WindowPointerLock {
                window: Arc::downgrade(&window.window),
            })),
        );
    }

    /// One device motion (#2092): summed into the turn's motion when it has
    /// anywhere to go (a lock is held, or an `on_pointer_motion` handler
    /// listens), dropped otherwise, so an app that never asks pays nothing.
    pub(super) fn note_device_event(&mut self, event: &DeviceEvent) {
        let DeviceEvent::PointerMotion { delta } = event else {
            return;
        };
        self.route_raw_motion(delta.0, delta.1);
        if crate::pointer_lock::wants_motion() {
            tracing::trace!(dx = delta.0, dy = delta.1, "device motion");
            self.pending_motion.add(delta.0, delta.1);
        }
    }
}

impl RinchRuntime {
    /// Hand the app the motion summed since the last flush, as one
    /// `PointerMotion`: before any other event (so a press or a key comes
    /// after the motion that preceded it) and when the turn ends.
    pub(super) fn flush_pointer_motion(&mut self, event_loop: &dyn ActiveEventLoop) {
        for role in self.roles() {
            if let Some(motion) = self.w(role).take_pointer_motion() {
                self.dispatch_routed_event(role, motion, event_loop);
            }
        }
    }

    /// The window the device's raw motion is for: the one whose host holds
    /// the pointer lock (#2416), else the main window (an
    /// `on_pointer_motion` handler with no lock hears it there, #2092).
    pub(super) fn motion_role(&mut self) -> WindowRole {
        self.roles()
            .find(|&role| crate::pointer_lock::is_locked_in(self.w(role).facts_key))
            .unwrap_or(WindowRole::Main)
    }
}

impl ShellWindow {
    /// Once no lock holds the pointer, the position it reached meanwhile is
    /// the move the app is owed (unless a newer one is already waiting): the
    /// document's hover catches up with the pointer.
    pub(super) fn restore_held_pointer_move(&mut self) {
        if crate::pointer_lock::is_locked_in(self.facts_key) {
            return;
        }
        if let Some(held) = self.held_pointer_move.take()
            && self.pending_pointer_move.is_none()
        {
            self.pending_pointer_move = Some(held);
            self.note_mouse_pos(held);
        }
    }

    /// A move of `pointer` to `(x, y)` is on its way to the app.
    fn note_mouse_pos(&mut self, (x, y, pointer): (f32, f32, SurfacePointer)) {
        if pointer.kind == SurfacePointerKind::Mouse {
            self.mouse_pos = Some((x, y));
        }
    }

    /// The position the app has, or is about to be handed: the last one of
    /// any pointer.
    pub(super) fn last_pointer_pos(&self) -> Option<(f32, f32)> {
        self.pending_pointer_move
            .map(|(x, y, _)| (x, y))
            .or(self.app.cursor_pos)
    }

    /// Where a press or release of the mouse is judged: where the mouse was
    /// last, whatever pointer has moved since (#3951).
    pub(super) fn mouse_button_pos(&self) -> Option<(f32, f32)> {
        self.mouse_pos.or_else(|| self.last_pointer_pos())
    }

    /// The motion [`RinchRuntime::flush_pointer_motion`] hands the app, taken.
    fn take_pointer_motion(&mut self) -> Option<PlatformEvent> {
        self.pending_motion
            .take()
            .map(|(dx, dy)| PlatformEvent::PointerMotion { dx, dy })
    }
}

impl RinchRuntime {
    /// Hand the app the pointer move [`Self::window_event`] held back, if any.
    pub(super) fn flush_pointer_move(
        &mut self,
        role: WindowRole,
        event_loop: &dyn ActiveEventLoop,
    ) {
        if let Some((x, y, pointer)) = self.w(role).pending_pointer_move.take() {
            crate::render_surface::set_current_pointer(Some(pointer));
            self.dispatch_routed_event(role, PlatformEvent::MouseMove { x, y }, event_loop);
            crate::render_surface::set_current_pointer(None);
        }
    }

    /// Hold back a move of `pointer` to `(x, y)` (logical px) until the
    /// batch ends or another event comes, replacing a held move of the same
    /// pointer: one move per pointer per frame. A held move of **another**
    /// pointer (the other finger of a pinch) is handed over first, so no
    /// pointer's last position is lost.
    pub(super) fn queue_pointer_move(
        &mut self,
        role: WindowRole,
        x: f32,
        y: f32,
        pointer: SurfacePointer,
        event_loop: &dyn ActiveEventLoop,
    ) {
        if self
            .w(role)
            .pending_pointer_move
            .is_some_and(|(_, _, held)| held.id != pointer.id)
        {
            self.flush_pointer_move(role, event_loop);
        }
        let w = self.w(role);
        w.pending_pointer_move = Some((x, y, pointer));
        w.note_mouse_pos((x, y, pointer));
    }

    /// [`Self::dispatch_event`] for a move or motion held back since its
    /// window event, when the raw surfaces heard it (#3893).
    fn dispatch_routed_event(
        &mut self,
        role: WindowRole,
        event: PlatformEvent,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let before = std::mem::replace(&mut self.w(role).app.raw.routed, true);
        self.dispatch_event(role, event, event_loop);
        if self.roles().any(|r| r == role) {
            self.w(role).app.raw.routed = before;
        }
    }

    /// Dispatch one event to `role`'s app and act on what it asks for.
    pub(super) fn dispatch_event(
        &mut self,
        role: WindowRole,
        platform_event: PlatformEvent,
        event_loop: &dyn ActiveEventLoop,
    ) {
        // Inspect mode: intercept the main window's moves for hit-testing
        if role == WindowRole::Main
            && let Some(store) = &self.devtools_store
        {
            if store.inspect_mode.get() {
                if let PlatformEvent::MouseMove { x, y } = &platform_event {
                    // Hit-test the main app's document
                    self.main.app.cursor_pos = Some((*x, *y));
                    if let Some(doc) = &self.main.app.doc {
                        let d = doc.borrow();
                        let hit = crate::app::hit_testing::hit_test(&d.tree, *x, *y);
                        store.hovered_node_id.set(hit);
                    }
                }
            }
        }

        // A file dialog this window parented is open: its input waits
        // (#3146).
        #[cfg(desktop_dialogs)]
        if self.file_dialog_holds(role, &platform_event) {
            // The `ScrollGesture` before a dropped wheel went through (its
            // `Ended` must): it names no wheel now (#3658).
            if matches!(platform_event, PlatformEvent::MouseWheel { .. }) {
                self.w(role).app.scroll_gesture_had_no_wheel();
            }
            return;
        }
        let size = self.w(role).window_size();
        let scale = self.w(role).scale_factor();
        let actions = self.w(role).app.handle_event(platform_event, size, scale);
        self.process_actions(role, actions, event_loop);
    }

    pub(super) fn about_to_wait_inner(&mut self, event_loop: &dyn ActiveEventLoop) {
        if !self.main_closed {
            self.about_to_wait_for(WindowRole::Main, event_loop);
        }
        self.about_to_wait_others(event_loop);

        // Notify DevTools when main app DOM changed, then resolve its layout
        if self.devtools.is_some() {
            // Bump version counter so DevTools effects re-read the document.
            // The version only changes when the main app actually resolved
            // dirty nodes (scene_dirty is set in resolve_and_repaint).
            if self.main.app.scene_dirty {
                if let Some(store) = &self.devtools_store {
                    store.bump_version();
                }
            }

            // Its turn, after the bump, so it lays out what the bump changed.
            self.about_to_wait_for(WindowRole::DevTools, event_loop);

            // If hovered node changed in DevTools, request main window repaint
            // for inspect highlight
            if let Some(store) = &self.devtools_store {
                let new_hovered = store.hovered_node_id.get();
                if new_hovered != self.devtools_prev_hovered {
                    self.devtools_prev_hovered = new_hovered;
                    if let Some(w) = &self.main.window {
                        w.request_redraw();
                    }
                }
            }
        }

        // Reconcile each window's IME state with its focus arbiter (enable on
        // a focused text target, follow the caret, disable on blur).
        for role in self.roles() {
            self.w(role).sync_ime();
        }

        // Send each window's accessibility changes (nothing while no
        // assistive technology listens).
        #[cfg(feature = "a11y")]
        for role in self.roles() {
            self.w(role).sync_a11y();
        }

        // Drive the focused editor's caret blink, and wake for a resting
        // pointer's `title` tooltip (#1646) and a file drop's deadline (#1962).
        // These are the only timed wakes (`WaitUntil`); with none it returns
        // the loop to `Wait` so the app stays idle.
        #[cfg(feature = "windowing")]
        self.tick_caret_blink(event_loop);

        // The turn's work under no document, when no single window's frames
        // take it (#2798): `[PERF] pass N`.
        crate::window_perf::end_pass();
    }

    /// One window's `AboutToWait`: its transitions, animations, glides and
    /// layout for the turn, and what it asks for after them.
    pub(super) fn about_to_wait_for(&mut self, role: WindowRole, event_loop: &dyn ActiveEventLoop) {
        let size = self.w(role).window_size();
        let scale = self.w(role).scale_factor();
        let actions = self
            .w(role)
            .app
            .handle_event(PlatformEvent::AboutToWait, size, scale);
        self.process_actions(role, actions, event_loop);
        // A change of a content-sized window's content asks for its size (#2552).
        self.follow_content_size(role, event_loop);
    }
}

impl RinchRuntime {
    /// Blink the focused editor's caret by arming a `WaitUntil` wake for the next
    /// phase toggle (see [`crate::editor::caret_blink_tick`]), for a pending
    /// `title` tooltip's deadline, for a file drop's (ending the drops past
    /// theirs), or for a CSS animation's next visible change (#3318),
    /// whichever is sooner. Owns the event loop's control flow:
    /// `WaitUntil` while any is due, `Wait` otherwise.
    ///
    /// *Which* editor blinks is [`RinchApp::blinking_editor_id`]'s decision, not
    /// this function's — it excludes a blurred window, so a backgrounded app
    /// stops arming the only timed wake the loop has (issue #316).
    #[cfg(feature = "windowing")]
    fn tick_caret_blink(&mut self, event_loop: &dyn ActiveEventLoop) {
        let soonest = |a: Option<std::time::Instant>, b: Option<std::time::Instant>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let mut wake = None;
        for role in self.roles() {
            // Each window's document blinks its own focused editor.
            let w = self.w(role);
            let focused = w.app.blinking_editor_id();
            if let Some(blink) = crate::editor::caret_blink_tick(w.app.doc_key(), focused) {
                if blink.redraw
                    && let Some(w) = &w.window
                {
                    w.request_redraw();
                }
                wake = soonest(wake, Some(std::time::Instant::now() + blink.next));
            }
            // A pointer resting over a `title` shows its tooltip at its
            // deadline (#1646): another timed wake.
            wake = soonest(wake, self.w(role).app.title_tooltip_deadline());
            // A file drop still waiting for its paths gives up at its
            // deadline (#1962): the third.
            let expired = self.w(role).os_file_drag.expire(std::time::Instant::now());
            if !expired.is_empty() {
                self.run_file_drag_steps(role, expired, event_loop);
            }
            wake = soonest(wake, self.w(role).os_file_drag.next_deadline());
            // A CSS animation whose next frames would draw nothing new sleeps
            // until its next visible change or boundary (#3318): the seventh.
            wake = soonest(wake, self.w(role).app.animation_deadline());
        }
        // A window created maximized is read once more when the maximize
        // wait's grace ends (#1884): the fourth. Settled, the wait has no
        // deadline, so it arms nothing after.
        if self
            .main
            .maximize_wait
            .deadline()
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            self.main.settle_maximize_wait();
        }
        // A software window's frame deferred to its refresh (#3317): asked
        // for once due, else woken for.
        let now = std::time::Instant::now();
        for role in self.roles() {
            wake = soonest(wake, self.w(role).release_due_frame(now));
        }
        let wake = match (wake, self.main.maximize_wait.deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // Vello's counters on their way back from the GPU (#2071): the fifth.
        // Armed only until they arrive, so a window at rest goes back to `Wait`.
        #[cfg(feature = "gpu-renderer")]
        let wake = match (wake, self.check_vello_frames()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        // A rebuild after a device loss tries again at its time (#1788): the
        // sixth.
        #[cfg(feature = "gpu-renderer")]
        let wake = match (wake, self.gpu_rebuild_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        match wake {
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    /// See what became of the frames the windows gave Vello (#2071). A frame
    /// that overflowed Vello's buffers went out undrawn, and on a window at rest
    /// nothing else would ever draw it, so this asks for the redraw that does:
    /// [`WgpuRenderer::check_frames`] has made the next frame a full one, at the
    /// buffers' new sizes. Every open window with a GPU renderer is asked: the
    /// main one, DevTools and each window `open_window` opened (#2781), which
    /// in a windowless app are all of them. Vello learns of an overflow, and
    /// grows its buffers, only here or in a later frame's render, so a window
    /// left out keeps an undrawn frame for as long as it is at rest. Answers
    /// when to look again, `None` once every frame is accounted for: a window
    /// with no frames out costs a call that returns at once, and arms nothing.
    #[cfg(feature = "gpu-renderer")]
    pub(super) fn check_vello_frames(&mut self) -> Option<std::time::Instant> {
        self.look_at_frames(ShellWindow::check_vello_frames)
            .pending
            .then(|| std::time::Instant::now() + VELLO_CHECK_INTERVAL)
    }

    /// [`Self::check_vello_frames`], each window's renderer asked through
    /// `check` (`None`: the window has no GPU renderer). A test stands in for
    /// Vello there.
    #[cfg(feature = "gpu-renderer")]
    fn look_at_frames(
        &mut self,
        mut check: impl FnMut(&mut ShellWindow) -> Option<vello::FrameCheck>,
    ) -> FramesLook {
        use vello::FrameCheck;
        let mut look = FramesLook::default();
        for role in self.roles() {
            let w = self.w(role);
            match check(w) {
                Some(FrameCheck::Lost) => {
                    // A frame drawn here is out from now on: look again.
                    look.pending |= w.redraw_lost_frame();
                    look.lost.push(role);
                }
                Some(FrameCheck::Pending) => look.pending = true,
                Some(FrameCheck::Settled) | None => {}
            }
        }
        look
    }
}

/// What [`RinchRuntime::look_at_frames`] found.
#[cfg(feature = "gpu-renderer")]
#[derive(Debug, Default)]
struct FramesLook {
    /// The windows that lost a frame, each asked to draw again.
    lost: Vec<WindowRole>,
    /// A window's frames are still on their way back: look again.
    pending: bool,
}

#[cfg(feature = "gpu-renderer")]
impl ShellWindow {
    /// What this window's GPU renderer says of the frames it gave Vello
    /// (#2071); `None` with no GPU renderer. A hidden window's is the one
    /// parked for its next show (#2545): frames still out when it was hidden,
    /// and a prepared window's frames (#2633), come back to it.
    fn check_vello_frames(&mut self) -> Option<vello::FrameCheck> {
        self.renderer
            .as_mut()
            .or(self.parked_renderer.as_mut())
            .map(WgpuRenderer::check_frames)
    }

    /// The redraw a lost frame takes (#2071): the renderer has made the next
    /// frame a full one, at its buffers' new sizes. A shown window draws
    /// again; a hidden one that is prepared (#2633) is prepared again at the
    /// scale it was, so its show presents a drawn frame; any other hidden
    /// window draws nothing until its show, whose frame is full. Answers
    /// whether it drew a frame itself (the preparation), whose counters are
    /// then out.
    pub(super) fn redraw_lost_frame(&mut self) -> bool {
        if let Some(w) = &self.window {
            w.request_redraw();
            false
        } else if let Some((scale, _)) = self.prepared {
            self.prepare_hidden(Some(scale));
            true
        } else {
            false
        }
    }
}

impl ShellWindow {
    /// Push the focus arbiter's desired IME state to the window. Enables IME with
    /// a cursor area when a text target is focused, disables it otherwise, and
    /// moves the candidate-box rect as the caret moves. Diffs against the
    /// last-applied state so it only issues a `request_ime_update` on a real
    /// change. This is the single place the winit IME surface is touched; every
    /// text target (editor, `<input>`, …) feeds it through [`RinchApp::ime_state`].
    ///
    /// An editor that ended a composition itself has the input method switched off
    /// and on again, which is how winit has every platform drop what it composes.
    pub(super) fn sync_ime(&mut self) {
        use winit::window::{ImeCapabilities, ImeEnableRequest, ImeRequest, ImeRequestData};

        let Some(w) = &self.window else { return };
        let desired = self.app.ime_state();
        // The input method is the keyboard on the screen there: left on for a
        // field that is gone, it stays up with nothing to type into.
        #[cfg(target_os = "ios")]
        let desired = if self.app.typing_field_is_gone() {
            crate::app::ImeState::default()
        } else {
            desired
        };
        if self.app.take_ime_restart() && self.ime_applied.enabled && desired.enabled {
            self.ime_applied.restart_to(desired);
            let _ = w.window.request_ime_update(ImeRequest::Disable);
        }

        // The caret's box is in CSS pixels; winit's logical units are the
        // display's, which the app's zoom makes larger.
        let zoom = crate::zoom::current();
        let to_area = |a: rinch_core::ElementBounds| {
            (
                winit::dpi::LogicalPosition::new(a.x as f64 * zoom, a.y as f64 * zoom),
                winit::dpi::LogicalSize::new(
                    a.width.max(1.0) as f64 * zoom,
                    a.height.max(1.0) as f64 * zoom,
                ),
            )
        };

        match self.ime_applied.change_to(desired) {
            Some(crate::app::ImeChange::Enable { cursor_area, .. }) => {
                let area = cursor_area.unwrap_or(rinch_core::ElementBounds {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 16.0,
                });
                let (pos, size) = to_area(area);
                let caps = ImeCapabilities::new().with_cursor_area();
                let data = ImeRequestData::default().with_cursor_area(pos.into(), size.into());
                if let Some(req) = ImeEnableRequest::new(caps, data) {
                    let _ = w.window.request_ime_update(ImeRequest::Enable(req));
                }
            }
            Some(crate::app::ImeChange::Update { cursor_area, .. }) => {
                let (pos, size) = to_area(cursor_area);
                let data = ImeRequestData::default().with_cursor_area(pos.into(), size.into());
                let _ = w.window.request_ime_update(ImeRequest::Update(data));
            }
            Some(crate::app::ImeChange::Disable) => {
                let _ = w.window.request_ime_update(ImeRequest::Disable);
            }
            None => {}
        }
    }

    /// Send the window's accessibility changes after layout: nothing while
    /// no assistive technology listens (`crate::a11y`). The bridge is made
    /// on the first turn the window has an OS window; DevTools (handle 0)
    /// has none.
    #[cfg(feature = "a11y")]
    pub(super) fn sync_a11y(&mut self) {
        if self.a11y.is_none() && self.window.is_some() && self.handle != 0 {
            let mut a11y = crate::a11y::WindowA11y::new(self.handle);
            // A `Focused` event that came before this turn reached no
            // adapter, and one starts out unfocused (no focus is read out
            // until the window says it has it), so seed it from the app's
            // own record of the window's focus.
            a11y.set_window_focused(self.app.window_focused);
            // Its screen bounds are not read here: the activation sends them
            // (`A11yActivate`), and only while an assistive technology
            // listens does a move send them again (#3706).
            self.a11y = Some(a11y);
        }
        let scale = self.scale_factor();
        if let Some(a11y) = self.a11y.as_mut() {
            a11y.sync(&self.app, &self.title, scale);
        }
    }

    /// Tell the window's bridge the OS moved or resized the window (#3677):
    /// it sends the new screen bounds while an assistive technology listens,
    /// and otherwise only notes them stale for its activation (#3706).
    /// Nothing before the bridge is made: its activation sends them then.
    #[cfg(feature = "a11y")]
    pub(super) fn note_a11y_bounds(&mut self) {
        if let (Some(a11y), Some(window)) = (self.a11y.as_mut(), self.window.as_ref()) {
            a11y.window_moved(window.raw());
        }
    }
}

#[cfg(all(test, feature = "gpu-renderer"))]
#[path = "frame_check_2781_tests.rs"]
mod frame_check_2781_tests;

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;

//! The winit `ApplicationHandler`: the event loop's entry points into the
//! runtime.

use super::*;

impl ApplicationHandler for RinchRuntime {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        // The system's colour scheme where winit reads it (macOS, Windows;
        // `None` on Linux, which reads the desktop portal), before the first
        // window is made, so it opens in it (#3277).
        if let Some(theme) = event_loop.system_theme() {
            crate::color_scheme::set_system_color_scheme_here(Some(
                crate::color_scheme::from_winit(theme),
            ));
        }
        #[cfg(target_os = "ios")]
        if let Some(scheme) = crate::color_scheme::ios_system() {
            crate::color_scheme::set_system_color_scheme_here(Some(scheme));
        }
        #[cfg(target_os = "ios")]
        crate::shell::event_host::platform::ios::watch_keyboard(|| {
            if let Some(proxy) = GLOBAL_PROXY.get() {
                proxy.wake_up();
            }
        });
        // The outputs, before the window's first render reads them (#2414).
        crate::shell::outputs::publish(event_loop);
        let on_wayland = crate::shell::overlay_window::Backend::of(event_loop)
            == crate::shell::overlay_window::Backend::Wayland;
        // Popup windows: on Wayland (#2552).
        crate::popup::set_supported(on_wayland);
        // Whether a tray click waits for its activation token (#3626).
        #[cfg(all(feature = "system-tray", freedesktop))]
        crate::tray::set_event_loop_on_wayland(on_wayland);
        // Whether the compositor paces Fifo itself (`wp_fifo_v1`), before
        // any window presents (#2669).
        #[cfg(feature = "gpu-renderer")]
        crate::shell::frame_pacing::note_compositor(event_loop);
        if self.start_surfaces(crate::shell::layer_shell::roles_to_publish(event_loop)) {
            return;
        }
        // Shown or hidden: a hidden one would be a layer surface at its first
        // show (#3893).
        let props = self.main.app.window_props.as_ref();
        if let Some(why) = props.and_then(|p| crate::shell::layer_shell::refusal(p, event_loop)) {
            self.refused = Some(crate::RunError::Unsupported(why));
            event_loop.exit();
            return;
        }
        // Mounted already means the window was hidden on purpose — started
        // hidden (#1520) or sent to the tray — and creating one here would
        // mount the root a second time; `show_window` is what brings it back.
        if creates_window_on_surfaces(self.main.window.is_some(), self.main.app.doc.is_some()) {
            self.create_window(event_loop);
        }
    }

    fn new_events(&mut self, _event_loop: &dyn ActiveEventLoop, _cause: winit::event::StartCause) {
        // When the turn began: what decides whether a missed release the OS
        // reported is confirmed by the end of it (#381, `release_watch`).
        self.note_turn_started();
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        // A lost GPU device is replaced before anything draws (#1788).
        #[cfg(feature = "gpu-renderer")]
        self.settle_gpu_device();
        // What the presenter threads answered: a window's next paint, its
        // old OS window, frames for the app's handlers (#3894).
        #[cfg(feature = "gpu-renderer")]
        self.service_presenters(event_loop);
        // Keep the pointer ahead of whatever the wake carries (an injected
        // press, a debug command that reads the hover state).
        for role in self.roles() {
            self.flush_pointer_move(role, event_loop);
        }
        let mut deferred_ran = Vec::new();
        drain_wake_queues(
            self,
            |rt| {
                // Drain main-thread callback queue.
                rinch_core::drain_main_callbacks();

                // Then the work other threads sent an app itself (issue #328):
                // a plain `<input>` paste whose clipboard read just answered.
                // Its wake is one of the callbacks drained above, so this is
                // the turn it asked for. It dirties the field it pastes into,
                // but a field with no layout change leaves
                // `has_pending_layout` false, so ask for the frame here.
                for role in rt.roles() {
                    if rt.w(role).app.run_deferred_work() > 0 {
                        deferred_ran.push(role);
                    }
                }
            },
            // Drain queued native events.
            |rt| rt.drain_native_events(event_loop),
        );

        // A frame for each window the drain left something to draw (#2608): a
        // cross-thread Signal::send()/update_send() drained above ran its
        // effects here, and what they changed on screen they changed in the
        // document (`RinchApp::wake_wants_frame`). A wake that changed nothing
        // there — window controls, debug commands, no-op callbacks, a signal
        // nothing draws — presents nothing.
        for role in self.roles() {
            let w = self.w(role);
            if w.app.wake_wants_frame(deferred_ran.contains(&role)) {
                // An app's frame, paced on the software renderer like the
                // ones its turns ask for (#3317): a timer or a thread
                // waking it faster than the display would draw unseen
                // frames, and step outside the refresh grid.
                w.request_frame();
            } else if let Some(renderer) = &mut w.soft_renderer {
                // A software window idle for its period gives its buffers
                // back (#2843); the timer that woke the loop for it is one of
                // the callbacks drained above. Not when a frame is coming:
                // it would only allocate them again.
                if renderer.service_idle_trim() {
                    crate::window_perf::trimmed(&w.app);
                }
            }
        }
        // Closed popups' renderers kept past their idle period go (#2552).
        #[cfg(feature = "gpu-renderer")]
        popups::trim_spare_renderers();
        self.settle_closes(event_loop);
    }

    fn monitors_changed(&mut self, event_loop: &dyn ActiveEventLoop) {
        // An output was added, removed or changed (#2414): publish the new
        // list, and draw what its readers changed.
        crate::shell::outputs::publish(event_loop);
        // A content-sized window's largest size follows its output (#2552).
        self.follow_outputs_in_every_window();
        for role in self.roles() {
            let w = self.w(role);
            if w.app.wake_wants_frame(false) {
                if let Some(w) = &w.window {
                    w.request_redraw();
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        // Found by its request's serial, not by `window_id`: winit sends it
        // even when the window that asked has been dropped, under that
        // window's id, which a newer window can have (#2501).
        if let WindowEvent::ActivationTokenDone { serial, token } = event {
            crate::shell::activation_tokens::done(serial, token.into_raw());
            return;
        }
        let Some(role) = self.role_of(window_id) else {
            return;
        };
        // What was typed before this touch belongs to the field as it was.
        #[cfg(target_os = "ios")]
        self.apply_typing(event_loop);
        // A precision touchpad's scrolls come through DirectManipulation
        // (#3658), set up on the window's first event. The event thread's relay
        // does this, and what `about_to_wait` does, when there is one (#3893).
        #[cfg(target_os = "windows")]
        if !crate::shell::interface_thread::is_here() {
            if let Some(w) = &self.w(role).window {
                super::windows_touchpad::ensure(&*w.window);
            }
        }
        self.window_event_for(role, event_loop, event);
        self.settle_closes(event_loop);
    }

    fn device_event(
        &mut self,
        _event_loop: &dyn ActiveEventLoop,
        _device_id: Option<winit::event::DeviceId>,
        event: DeviceEvent,
    ) {
        let role = self.motion_role();
        self.w(role).note_device_event(&event);
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        // The touchpad's scrolls DirectManipulation reported in this turn's
        // window procedures, as the winit events they stand for (#3658).
        #[cfg(target_os = "windows")]
        for (window_id, event) in super::windows_touchpad::take_events() {
            self.window_event(event_loop, window_id, event);
        }
        // A rebuild after a device loss tries again at its time (#1788): the
        // wake it armed lands here.
        #[cfg(feature = "gpu-renderer")]
        self.settle_gpu_device();
        // A closed window's thread that did not end is given up on (#3894).
        #[cfg(feature = "gpu-renderer")]
        self.service_presenters(event_loop);
        // The batch's raw motion and last pointer move, before anything is
        // laid out.
        self.flush_pointer_motion(event_loop);
        for role in self.roles() {
            self.w(role).restore_held_pointer_move();
            // A mouse press whose release the OS saw and the window was never
            // sent ends here, on the turn's last move (#381).
            self.judge_missed_release(role, event_loop);
            self.flush_pointer_move(role, event_loop);
        }
        #[cfg(target_os = "ios")]
        if let Some(scheme) = crate::color_scheme::ios_system() {
            crate::color_scheme::set_system_color_scheme_here(Some(scheme));
        }
        // Before layout, which brings the focused field clear of it.
        #[cfg(target_os = "ios")]
        for role in self.roles() {
            self.w(role).note_keyboard();
        }
        #[cfg(target_os = "ios")]
        self.apply_typing(event_loop);
        // Before layout, which the scroll of a fling needs.
        #[cfg(target_os = "ios")]
        self.tick_touches(event_loop);
        self.keep_prepared();
        self.about_to_wait_inner(event_loop);
        // A popup whose anchor moved is placed again (#2552).
        self.follow_popup_anchors();
        self.settle_closes(event_loop);
        // Popups that waited for the next iteration are asked for again.
        self.popups_end_of_turn(event_loop);
        // A closed window whose presenter thread does not end is given up on
        // in time (#3894), one closed just now too.
        #[cfg(feature = "gpu-renderer")]
        if let Some(at) = closing::deadline() {
            let at = match event_loop.control_flow() {
                ControlFlow::WaitUntil(sooner) => sooner.min(at),
                _ => at,
            };
            event_loop.set_control_flow(ControlFlow::WaitUntil(at));
        }
        #[cfg(target_os = "ios")]
        self.wait_for_touches(event_loop);
    }
}

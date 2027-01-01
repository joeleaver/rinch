//! A window event on its way in, for the surfaces with a raw input handler
//! (#3893): routed as winit delivers it, before the interface's own handling
//! ([`RinchRuntime::interface_window_event`]), which coalesces the moves and
//! sums the motion.
//!
//! The router refuses what the interface refuses: a press while a file dialog
//! holds the window's input, one inspect mode takes, one outside the input
//! region, a move that drags a layer surface.

use super::raw_translate::{PointerFacts, raw_keys, raw_modifiers, raw_pointer_event};
use super::*;
use crate::app::raw_host::RawEvent;
use crate::raw_input::RawButton;
use crate::shell::event_host::raw::{RawMark, RawTold, Refusals};

impl RinchRuntime {
    /// One window's event: the raw surfaces hear it, then the interface.
    pub(super) fn window_event_for(
        &mut self,
        role: WindowRole,
        event_loop: &dyn ActiveEventLoop,
        #[cfg_attr(not(target_os = "ios"), allow(unused_mut))] mut event: WindowEvent,
    ) {
        // Before anyone reads it: a raw surface hears the key too.
        #[cfg(target_os = "ios")]
        if let WindowEvent::KeyboardInput { event, .. } = &mut event {
            Self::soft_return_as_key(event);
        }
        if matches!(event, WindowEvent::RedrawRequested | WindowEvent::Destroyed) {
            return self.interface_window_event(role, event_loop, event);
        }
        if self.w(role).app.raw.remote.is_some() {
            return self.marked_window_event(role, event_loop, event);
        }
        if !crate::raw_input::in_use() {
            return self.interface_window_event(role, event_loop, event);
        }
        // A key may be another window's of the menu chain.
        let target = self.input_role(role, &event);
        if !self.route_raw_window_event(role, target, &event) {
            self.set_raw_routed(true);
            self.interface_window_event(role, event_loop, event);
            self.set_raw_routed(false);
        }
        for role in [role, target] {
            self.settle_raw_input(role);
        }
    }

    /// An event the event thread has routed: handled by its mark.
    fn marked_window_event(
        &mut self,
        role: WindowRole,
        event_loop: &dyn ActiveEventLoop,
        event: WindowEvent,
    ) {
        let mark = self.w(role).app.raw_mark().cloned().unwrap_or_default();
        let key = matches!(event, WindowEvent::KeyboardInput { .. });
        if !(key && mark.taken) {
            let judged = crate::pointer_lock::set_judged(Some(key && mark.lock_escape));
            self.set_raw_routed(true);
            self.interface_window_event(role, event_loop, event);
            self.set_raw_routed(false);
            crate::pointer_lock::set_judged(judged);
        }
        if self.roles().any(|r| r == role) {
            self.w(role).app.raw_mark_handled();
            self.settle_raw_input(role);
        }
    }

    /// The event thread's word on the events that come next.
    pub(in crate::shell) fn raw_told(&mut self, event_loop: &dyn ActiveEventLoop, told: RawTold) {
        match told {
            RawTold::Mark(id, mark) => {
                if let Some(role) = self.role_of(id) {
                    self.raw_mark(role, event_loop, mark);
                }
            }
            RawTold::Lock { serial, now } => {
                // What moved under the lock as it was.
                self.flush_pointer_motion(event_loop);
                crate::shell::pointer_lock::changed_by_event_thread(serial, now);
            }
        }
    }

    pub(super) fn raw_mark(
        &mut self,
        role: WindowRole,
        event_loop: &dyn ActiveEventLoop,
        mark: RawMark,
    ) {
        if self.w(role).app.raw_mark_changes_surfaces(&mark) {
            self.flush_pointer_motion(event_loop);
            self.flush_pointer_move(role, event_loop);
        }
        if self.roles().any(|r| r == role) {
            self.w(role).app.take_raw_mark(mark);
        }
    }

    /// The turn ends: publish what it changed for the raw surfaces.
    pub(in crate::shell) fn publish_raw_input(&mut self) {
        if crate::raw_input::in_use() {
            for role in self.roles() {
                self.settle_raw_input(role);
            }
        }
    }

    /// `role`'s window refuses input it did not refuse before: tell the event
    /// thread now. With one thread each event asks for itself.
    #[cfg(desktop_dialogs)]
    pub(super) fn raw_refuses_more(&mut self, role: WindowRole) {
        if self.w(role).app.raw.remote.is_some() {
            self.settle_raw_input(role);
        }
    }

    /// What the interface refuses, for the event thread to refuse as well.
    fn raw_refusals(&mut self, role: WindowRole) -> Refusals {
        #[cfg(desktop_dialogs)]
        let dialog = self.file_dialog_holds_input(role);
        #[cfg(not(desktop_dialogs))]
        let dialog = false;
        Refusals {
            dialog,
            inspecting: self.inspecting(role),
            region: self.w(role).input_region_rects(),
        }
    }

    /// Whether the next primary press of `role`'s window picks a node.
    fn inspecting(&self, role: WindowRole) -> bool {
        role == WindowRole::Main
            && self
                .devtools_store
                .as_ref()
                .is_some_and(|store| store.inspect_mode.get())
    }

    /// What the interface is handed until this is cleared has been routed.
    fn set_raw_routed(&mut self, routed: bool) {
        for role in self.roles() {
            self.w(role).app.raw.routed = routed;
        }
    }

    /// [`RinchApp::settle_raw`] for a window, if it is still open.
    fn settle_raw_input(&mut self, role: WindowRole) {
        if !self.roles().any(|r| r == role) {
            return;
        }
        let elsewhere = self.in_menu_chain(role);
        let refusals = self
            .w(role)
            .app
            .raw
            .remote
            .is_some()
            .then(|| self.raw_refusals(role));
        let w = self.w(role);
        let (size, scale) = (w.window_size(), w.scale_factor());
        w.app.raw.keys_elsewhere = elsewhere;
        if let (Some(remote), Some(refusals)) = (&mut w.app.raw.remote, refusals) {
            remote.refusals = refusals;
        }
        if w.app.settle_raw(size, scale)
            && let Some(window) = &w.window
        {
            window.request_redraw();
        }
    }

    /// Route `event` of `role`'s window, whose keys are `target`'s. Answers
    /// whether it was a key the interface must not see.
    fn route_raw_window_event(
        &mut self,
        role: WindowRole,
        target: WindowRole,
        event: &WindowEvent,
    ) -> bool {
        if let WindowEvent::ModifiersChanged(m) = event {
            for role in [role, target] {
                self.route_raw_to(role, RawEvent::Modifiers(raw_modifiers(m).into()));
            }
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            #[cfg(desktop_dialogs)]
            if event.state == ElementState::Pressed && self.file_dialog_holds_input(target) {
                return false;
            }
            let Some((key, release)) = raw_keys(event, self.w(target).translate_modifiers()) else {
                return false;
            };
            let taken = self.route_raw_to(target, RawEvent::Key(key));
            if let Some(release) = release {
                self.route_raw_to(target, RawEvent::Key(release));
            }
            return taken;
        }
        if let Some(raw) = self.raw_pointer_event(role, event) {
            self.route_raw_to(role, raw);
        }
        false
    }

    fn route_raw_to(&mut self, role: WindowRole, event: RawEvent) -> bool {
        let elsewhere = self.in_menu_chain(role);
        let w = self.w(role);
        let (size, scale) = (w.window_size(), w.scale_factor());
        w.app.raw.keys_elsewhere = elsewhere;
        w.app.route_raw(event, size, scale)
    }

    /// The raw event a pointer or focus event of `role`'s window is, unless
    /// something ahead of the content takes it.
    fn raw_pointer_event(&mut self, role: WindowRole, event: &WindowEvent) -> Option<RawEvent> {
        let cursor = self.raw_cursor(role, event);
        let w = self.w(role);
        if let WindowEvent::PointerMoved { source, .. } = event
            && let Some(layer) = &w.layer
            && layer.gesture_follows(pointer_id_of(source))
        {
            return None;
        }
        let raw = raw_pointer_event(
            event,
            &PointerFacts {
                scale: w.scale_factor(),
                cursor,
                is_down: &|id| w.pressed_pointers.is_down(id),
            },
        )?;
        match raw {
            RawEvent::Button {
                button,
                pressed: true,
                at,
                ..
            } if !self.press_reaches_content(role, button, at) => None,
            #[cfg(desktop_dialogs)]
            RawEvent::Wheel { .. } if self.file_dialog_holds_input(role) => None,
            raw => Some(raw),
        }
    }

    /// Where the interface will have the pointer when it handles `event`: a
    /// button of the mouse, or a wheel.
    fn raw_cursor(&mut self, role: WindowRole, event: &WindowEvent) -> (f32, f32) {
        let w = self.w(role);
        match event {
            WindowEvent::PointerButton { .. } => w.mouse_button_pos(),
            _ => w.last_pointer_pos(),
        }
        .unwrap_or((0.0, 0.0))
    }

    fn press_reaches_content(
        &mut self,
        role: WindowRole,
        button: RawButton,
        at: (f32, f32),
    ) -> bool {
        #[cfg(desktop_dialogs)]
        if self.file_dialog_holds_input(role) {
            return false;
        }
        // Inspect mode's click picks a node.
        let inspecting = button == RawButton::Left && self.inspecting(role);
        !inspecting && self.w(role).takes_press_at(at.0, at.1)
    }
}

impl ShellWindow {
    /// One device motion, to the surface that holds this window's pointer
    /// lock: each as it comes, none summed.
    pub(super) fn route_raw_motion(&mut self, dx: f64, dy: f64) {
        // The event thread has given it to the surface already.
        if crate::raw_input::in_use() && self.app.raw.remote.is_none() {
            let (size, scale) = (self.window_size(), self.scale_factor());
            self.app.route_raw(RawEvent::Motion(dx, dy), size, scale);
        }
    }
}

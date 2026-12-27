//! A window event on its way in, for the surfaces with a raw input handler
//! (#3893): routed as winit delivers it, before the interface's own handling
//! ([`RinchRuntime::interface_window_event`]), which coalesces the moves and
//! sums the motion.
//!
//! The router refuses what the interface refuses: a press while a file dialog
//! holds the window's input, one inspect mode takes, one outside the input
//! region, a move that drags a layer surface.

use super::*;
use crate::app::raw_host::{self, RawEvent};
use crate::raw_input::RawButton;
use crate::raw_input::route::KeyInput;

/// The raw spelling of the button winit names.
fn raw_button(button: &winit::event::ButtonSource) -> RawButton {
    match button.clone().mouse_button() {
        Some(MouseButton::Left) => RawButton::Left,
        Some(MouseButton::Right) => RawButton::Right,
        Some(MouseButton::Middle) => RawButton::Middle,
        Some(MouseButton::Back) => RawButton::Back,
        Some(MouseButton::Forward) => RawButton::Forward,
        Some(other) => RawButton::Other(other as u16),
        None => match button {
            winit::event::ButtonSource::Unknown(n) => RawButton::Other(*n),
            _ => RawButton::Other(u16::MAX),
        },
    }
}

/// A key with a place on the keyboard, as the router takes it. `None` for one
/// that only types text (an injected character), which has no release.
fn raw_key(event: &winit::event::KeyEvent, mods: Modifiers) -> Option<KeyInput> {
    use winit::keyboard::PhysicalKey;
    if RinchRuntime::is_text_only_key(event) {
        return None;
    }
    let PhysicalKey::Code(code) = event.physical_key else {
        return None;
    };
    let pressed = event.state == ElementState::Pressed;
    let logical = RinchRuntime::winit_logical_key_str(&event.logical_key);
    let unmodified = match &event.key_without_modifiers {
        winit::keyboard::Key::Character(s) => Some(s.as_str()),
        _ => None,
    };
    let text = event.text.as_deref().filter(|_| pressed);
    let text = rinch_platform::alt_graph_filtered_text(
        rinch_platform::alt_graph_is_ctrl_alt(),
        mods,
        text,
        unmodified,
    );
    Some(KeyInput {
        code: format!("{code:?}"),
        key: raw_host::key_str(RinchRuntime::translate_key(code), text, logical.as_deref()),
        text: raw_host::typed_text(text),
        pressed,
        repeat: Some(event.repeat),
        modifiers: mods.into(),
    })
}

impl RinchRuntime {
    /// One window's event: the raw surfaces hear it, then the interface.
    pub(super) fn window_event_for(
        &mut self,
        role: WindowRole,
        event_loop: &dyn ActiveEventLoop,
        event: WindowEvent,
    ) {
        if !crate::raw_input::in_use()
            || matches!(event, WindowEvent::RedrawRequested | WindowEvent::Destroyed)
        {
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
        let w = self.w(role);
        let (size, scale) = (w.window_size(), w.scale_factor());
        w.app.raw.keys_elsewhere = elsewhere;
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
            let mods = m.state();
            let mods = Modifiers {
                shift: mods.shift_key(),
                ctrl: mods.control_key(),
                alt: mods.alt_key(),
                meta: mods.meta_key(),
            };
            for role in [role, target] {
                self.route_raw_to(role, RawEvent::Modifiers(mods.into()));
            }
            return false;
        }
        if let WindowEvent::KeyboardInput { event, .. } = event {
            #[cfg(feature = "file-dialogs")]
            if event.state == ElementState::Pressed && self.file_dialog_holds_input(target) {
                return false;
            }
            let mods = self.w(target).translate_modifiers();
            if let Some(key) = raw_key(event, mods) {
                return self.route_raw_to(target, RawEvent::Key(key));
            }
            // Text without a key: pressed and released at once.
            let Some(PlatformEvent::KeyDown { text, .. }) = Self::text_only_key_down(event) else {
                return false;
            };
            let key = KeyInput {
                code: String::new(),
                key: text.clone().unwrap_or_default(),
                text,
                pressed: true,
                repeat: Some(false),
                modifiers: Modifiers::default().into(),
            };
            let up = KeyInput {
                text: None,
                pressed: false,
                ..key.clone()
            };
            let taken = self.route_raw_to(target, RawEvent::Key(key));
            self.route_raw_to(target, RawEvent::Key(up));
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
        let scale = self.w(role).scale_factor();
        let logical = |p: &winit::dpi::PhysicalPosition<f64>| {
            let (x, y) = to_logical_point((p.x, p.y), scale);
            (x as f32, y as f32)
        };
        Some(match event {
            WindowEvent::PointerMoved {
                position,
                primary,
                source,
                ..
            } => {
                let w = self.w(role);
                if w.layer.as_ref().is_some_and(|l| l.gesture.is_some()) {
                    return None;
                }
                let down = w.pressed_pointers.is_down(pointer_id_of(source));
                RawEvent::Moved(
                    surface_pointer_of(source, *primary, down),
                    logical(position),
                )
            }
            WindowEvent::PointerEntered {
                position,
                primary,
                kind: winit::event::PointerKind::Mouse,
                ..
            } => {
                let id = SurfacePointer::mouse(false).id;
                let pointer = SurfacePointer {
                    primary: *primary,
                    ..SurfacePointer::mouse(self.w(role).pressed_pointers.is_down(id))
                };
                RawEvent::Moved(pointer, logical(position))
            }
            WindowEvent::PointerLeft {
                kind: winit::event::PointerKind::Mouse,
                ..
            } => RawEvent::Left,
            WindowEvent::PointerLeft {
                kind: winit::event::PointerKind::Touch(finger),
                ..
            } => RawEvent::Cancelled(Some(SurfacePointer {
                id: TOUCH_POINTER_BASE + finger.into_raw() as u64,
                kind: SurfacePointerKind::Touch,
                pressure: 0.0,
                primary: false,
            })),
            WindowEvent::PointerButton {
                state,
                position,
                primary,
                button,
                ..
            } => {
                let pressed = *state == ElementState::Pressed;
                // Judged where the interface judges it: a mouse's where its
                // last move put it.
                let at = match button {
                    winit::event::ButtonSource::Mouse(_) => self.raw_cursor(role),
                    _ => logical(position),
                };
                let button_name = raw_button(button);
                if pressed && !self.press_reaches_content(role, button_name, at) {
                    return None;
                }
                RawEvent::Button {
                    pointer: surface_pointer_of_button(button, *primary, pressed),
                    button: button_name,
                    pressed,
                    at,
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                #[cfg(feature = "file-dialogs")]
                if self.file_dialog_holds_input(role) {
                    return None;
                }
                let at = self.raw_cursor(role);
                raw_host::raw_wheel_of(&wheel_platform_event(*delta, at, scale)?)?
            }
            WindowEvent::Focused(focused) => RawEvent::WindowFocus(*focused),
            _ => return None,
        })
    }

    /// Where the interface will have the pointer when it handles a press.
    fn raw_cursor(&mut self, role: WindowRole) -> (f32, f32) {
        let w = self.w(role);
        w.pending_pointer_move
            .map(|(x, y, _)| (x, y))
            .or(w.app.cursor_pos)
            .unwrap_or((0.0, 0.0))
    }

    fn press_reaches_content(
        &mut self,
        role: WindowRole,
        button: RawButton,
        at: (f32, f32),
    ) -> bool {
        #[cfg(feature = "file-dialogs")]
        if self.file_dialog_holds_input(role) {
            return false;
        }
        // Inspect mode's click picks a node.
        let inspecting = role == WindowRole::Main
            && button == RawButton::Left
            && self
                .devtools_store
                .as_ref()
                .is_some_and(|store| store.inspect_mode.get());
        !inspecting && self.w(role).takes_press_at(at.0, at.1)
    }
}

impl ShellWindow {
    /// One device motion, to the surface that holds this window's pointer
    /// lock: each as it comes, none summed.
    pub(super) fn route_raw_motion(&mut self, dx: f64, dy: f64) {
        if crate::raw_input::in_use() {
            let (size, scale) = (self.window_size(), self.scale_factor());
            self.app.route_raw(RawEvent::Motion(dx, dy), size, scale);
        }
    }
}

//! Fingers on iOS: winit's touch events through the recogniser the Android
//! shell uses ([`TouchGesture`]), so a drag scrolls and coasts, a still press
//! opens a context menu and a tap clicks.
//!
//! Without it a finger is a mouse with its button held, which selects text and
//! scrolls nothing. Other winit platforms keep that: their touch screens come
//! with a mouse, and apps there read the drag.
//!
//! One contact at a time, the first one down, as on Android. A contact is not
//! reported to a `RenderSurface` as a touch yet, so one that follows several
//! fingers sees only the pointer events the gesture becomes.

use std::time::{Duration, Instant};

use winit::event::{ButtonSource, ElementState, PointerKind, PointerSource, WindowEvent};
#[cfg(target_os = "ios")]
use {
    super::{RinchRuntime, WindowRole, ios_selection, to_logical_point},
    rinch_platform::{ImeEvent, PlatformEvent},
    winit::event_loop::{ActiveEventLoop, ControlFlow},
};

use crate::shell::touch_gesture::{TouchAction, TouchGesture};

/// How long the loop sleeps between two steps of a fling: a frame of the
/// fastest iPhone and iPad displays. The curve itself is a function of time.
const FLING_WAKE: Duration = Duration::from_micros(8_333);

/// What is touching the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Contact {
    Finger(usize),
    Pencil,
}

/// A window's touch state.
pub(super) struct TouchInput {
    pub(super) gesture: TouchGesture,
    /// The contact the gesture follows, while it is down.
    active: Option<Contact>,
}

impl Default for TouchInput {
    fn default() -> Self {
        Self {
            gesture: TouchGesture::new(),
            active: None,
        }
    }
}

/// `event`'s contact, what it did, and where (physical pixels); `None` for an
/// event that is not a touch.
pub(super) fn contact_event(event: &WindowEvent) -> Option<(Contact, TouchAction, (f64, f64))> {
    match event {
        WindowEvent::PointerButton {
            state,
            position,
            button,
            ..
        } => {
            let contact = match button {
                ButtonSource::Touch { finger_id, .. } => Contact::Finger(finger_id.into_raw()),
                ButtonSource::TabletTool { .. } => Contact::Pencil,
                _ => return None,
            };
            let action = match state {
                ElementState::Pressed => TouchAction::Down,
                ElementState::Released => TouchAction::Up,
            };
            Some((contact, action, (position.x, position.y)))
        }
        WindowEvent::PointerMoved {
            position, source, ..
        } => {
            let contact = match source {
                PointerSource::Touch { finger_id, .. } => Contact::Finger(finger_id.into_raw()),
                PointerSource::TabletTool { .. } => Contact::Pencil,
                _ => return None,
            };
            Some((contact, TouchAction::Move, (position.x, position.y)))
        }
        // After a lift nothing is active, and this is dropped; with no lift
        // before it, the system took the touch away.
        WindowEvent::PointerLeft { position, kind, .. } => {
            let contact = match kind {
                PointerKind::Touch(finger_id) => Contact::Finger(finger_id.into_raw()),
                PointerKind::TabletTool(_) => Contact::Pencil,
                _ => return None,
            };
            let at = position.map_or((0.0, 0.0), |p| (p.x, p.y));
            Some((contact, TouchAction::Cancel, at))
        }
        _ => None,
    }
}

impl TouchInput {
    /// Whether a finger is down.
    #[cfg(target_os = "ios")]
    pub(super) fn is_down(&self) -> bool {
        self.active.is_some()
    }

    /// Whether the gesture follows `contact` doing `action`: a press is taken
    /// when nothing else is down, anything later only from that contact.
    pub(super) fn follows(&mut self, contact: Contact, action: TouchAction) -> bool {
        if action == TouchAction::Down {
            if self.active.is_some() {
                return false;
            }
            self.active = Some(contact);
            return true;
        }
        if self.active != Some(contact) {
            return false;
        }
        if action != TouchAction::Move {
            self.active = None;
        }
        true
    }

    /// When the gesture next needs a turn of the loop with no event to bring
    /// one.
    pub(super) fn due(&self, now: Instant) -> Option<Instant> {
        if self.gesture.has_momentum() {
            return Some(now + FLING_WAKE);
        }
        self.gesture.long_press_due(now).map(|wait| now + wait)
    }
}

#[cfg(target_os = "ios")]
impl RinchRuntime {
    /// Take `event` if it is a touch: true when nothing else is to read it.
    pub(super) fn touch_event(
        &mut self,
        role: WindowRole,
        event: &WindowEvent,
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        let Some((contact, action, at)) = contact_event(event) else {
            return false;
        };
        let (x, y) = to_logical_point(at, self.w(role).scale_factor());
        let touch = &mut self.w(role).touch;
        if touch.follows(contact, action) {
            let mut events = Vec::new();
            touch
                .gesture
                .process(action, x as f32, y as f32, Instant::now(), &mut events);
            if action == TouchAction::Down {
                self.w(role).note_finger_down();
            }
            // A tap on selected text is a click as any other, and then the
            // selection is put back.
            let tap = ios_selection::tap_in(&events)
                .and_then(|(x, y)| self.w(role).app.before_text_tap(x, y));
            self.dispatch_touch_events(role, events, event_loop);
            if tap.is_some() && self.roles().any(|r| r == role) {
                self.w(role).finish_text_tap(tap);
            }
        }
        true
    }

    /// Turn the gestures' own clocks: a press held long enough, a fling.
    pub(super) fn tick_touches(&mut self, event_loop: &dyn ActiveEventLoop) {
        let now = Instant::now();
        for role in self.roles() {
            let mut events = Vec::new();
            let gesture = &mut self.w(role).touch.gesture;
            gesture.tick_long_press(now, &mut events);
            gesture.tick_momentum(now, &mut events);
            self.dispatch_touch_events(role, events, event_loop);
        }
    }

    /// Wake the loop for the next [`Self::tick_touches`], or sooner if
    /// something else already asked. Last in a turn, once the rest have.
    pub(super) fn wait_for_touches(&mut self, event_loop: &dyn ActiveEventLoop) {
        let now = Instant::now();
        for role in self.roles() {
            let Some(at) = self.w(role).touch.due(now) else {
                continue;
            };
            let at = match event_loop.control_flow() {
                ControlFlow::Poll => continue,
                ControlFlow::WaitUntil(sooner) => sooner.min(at),
                ControlFlow::Wait => at,
            };
            event_loop.set_control_flow(ControlFlow::WaitUntil(at));
        }
    }

    fn dispatch_touch_events(
        &mut self,
        role: WindowRole,
        events: Vec<PlatformEvent>,
        event_loop: &dyn ActiveEventLoop,
    ) {
        for event in events {
            // A handler may have closed the window.
            if !self.roles().any(|r| r == role) {
                return;
            }
            // Composed text goes in where it shows, so what is pressed does
            // not move.
            if matches!(event, PlatformEvent::MouseDown { .. })
                && let Some(text) = self.w(role).app.field_composition()
            {
                let commit = PlatformEvent::Ime(ImeEvent::Commit(text));
                self.dispatch_event(role, commit, event_loop);
            }
            self.dispatch_event(role, event, event_loop);
        }
    }
}

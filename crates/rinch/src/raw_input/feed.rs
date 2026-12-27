//! What a host hands the router: an input event ([`RawEvent`]) and the map of
//! its window ([`WindowMap`]). Plain data and one function, for whichever
//! thread routes: the interface's, or the event thread where the interface
//! has a thread of its own.

use peniko::kurbo::Rect;

use super::map::SurfaceMap;
use super::route::{KeyInput, Place, Router};
use super::{RawButton, RawModifiers, RawTouchPhase};
use crate::render_surface::{SurfacePointer, SurfacePointerKind};

/// An input event on its way to the router. Positions are logical window
/// pixels; a wheel's delta has the DOM's sign.
#[derive(Debug, Clone)]
pub(crate) enum RawEvent {
    /// A pointer moved: a finger too, here and below.
    Moved(SurfacePointer, (f32, f32)),
    /// The mouse left the window.
    Left,
    Button {
        pointer: SurfacePointer,
        button: RawButton,
        pressed: bool,
        at: (f32, f32),
    },
    /// The system took a pointer away; `None`, every one.
    Cancelled(Option<SurfacePointer>),
    Wheel {
        delta: (f32, f32),
        at: (f32, f32),
    },
    Motion(f64, f64),
    Key(KeyInput),
    Modifiers(RawModifiers),
    WindowFocus(bool),
}

/// The document's map, and what of the window is over the document.
#[derive(Default, Clone)]
pub(crate) struct WindowMap {
    pub(crate) surfaces: SurfaceMap,
    /// The text context menu is open and takes every press.
    pub(crate) menu_open: bool,
    /// The window less its resize edges, where a primary press resizes.
    pub(crate) resize_inside: Option<Rect>,
}

impl Place for WindowMap {
    fn surface_at(&self, at: (f32, f32)) -> Option<usize> {
        if self.menu_open {
            return None;
        }
        self.surfaces.surface_at(at)
    }

    fn local(&self, surface: usize, at: (f32, f32)) -> Option<(f32, f32)> {
        self.surfaces.local(surface, at)
    }
}

/// The map for a primary press: a resize edge takes it from what is there.
pub(crate) struct PrimaryPress<'a>(pub(crate) &'a WindowMap);

impl Place for PrimaryPress<'_> {
    fn surface_at(&self, at: (f32, f32)) -> Option<usize> {
        let (x, y) = (at.0 as f64, at.1 as f64);
        let on_edge = self
            .0
            .resize_inside
            .is_some_and(|r| x < r.x0 || x > r.x1 || y < r.y0 || y > r.y1);
        if on_edge {
            return None;
        }
        self.0.surface_at(at)
    }

    fn local(&self, surface: usize, at: (f32, f32)) -> Option<(f32, f32)> {
        self.0.local(surface, at)
    }
}

/// Hand `event` to `router`. Answers whether it was a key that is a surface's
/// alone, which must go no further.
pub(crate) fn feed(router: &mut Router, event: RawEvent, place: &WindowMap) -> bool {
    let mut taken = false;
    match event {
        RawEvent::Moved(p, at) if p.kind == SurfacePointerKind::Touch => {
            router.touch(p.id, RawTouchPhase::Moved, at, p.pressure, place);
        }
        RawEvent::Moved(p, at) => router.pointer_moved(p, at, place),
        RawEvent::Left => router.pointer_left(place),
        RawEvent::Button {
            pointer: p,
            pressed,
            at,
            ..
        } if p.kind == SurfacePointerKind::Touch => {
            let phase = if pressed {
                RawTouchPhase::Started
            } else {
                RawTouchPhase::Ended
            };
            router.touch(p.id, phase, at, p.pressure, &PrimaryPress(place));
        }
        RawEvent::Button {
            pointer,
            button,
            pressed,
            at,
        } => {
            if button == RawButton::Left {
                router.button(pointer, button, pressed, at, &PrimaryPress(place));
            } else {
                router.button(pointer, button, pressed, at, place);
            }
        }
        RawEvent::Cancelled(pointer) => router.cancelled(pointer.map(|p| p.id), place),
        RawEvent::Wheel { delta, at } => router.wheel(delta, at, place),
        RawEvent::Motion(dx, dy) => router.motion((dx, dy)),
        RawEvent::Key(key) => taken = router.key(key, place),
        RawEvent::Modifiers(m) => router.set_modifiers(m),
        RawEvent::WindowFocus(focused) => router.window_focus(focused, place),
    }
    taken
}

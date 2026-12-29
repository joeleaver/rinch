//! Dispatching events to surfaces: events, pointers, pinch zoom, keys and
//! the focused surface.

use super::*;

/// Dispatch a surface event to the handler of the surface with the given ID.
pub fn dispatch_surface_event(id: usize, event: SurfaceEvent) {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        if let Some(surface) = reg.iter().find(|s| s.id == id) {
            // A raw input handler heard it already (#3893).
            if surface.raw_carries(&event) {
                return;
            }
            if let Some(ref handler) = *surface.event_handler.borrow() {
                handler(event);
            }
        }
    });
}

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
thread_local! {
    /// The pointer the desktop runtime is handing the app an event for; see
    /// [`set_current_pointer`].
    static CURRENT_POINTER: Cell<Option<SurfacePointer>> = const { Cell::new(None) };
}

#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
thread_local! {
    /// Each surface's touches, for [`SurfaceEvent::Pinch`].
    pub(super) static PINCHES: RefCell<Vec<(usize, PinchTracker)>> = const { RefCell::new(Vec::new()) };
}

/// The desktop runtime says which pointer the mouse events it hands the app
/// next come from (winit reports a pen, a finger and the mouse on one
/// stream). `None`: the mouse, which is also what an event injected without
/// one (a test, the debug server) is.
#[cfg(feature = "windowing")]
pub(crate) fn set_current_pointer(pointer: Option<SurfacePointer>) {
    CURRENT_POINTER.with(|c| c.set(pointer));
}

/// The pointer the event being handled comes from: what the runtime said,
/// else the mouse, with `down` deciding the mouse's pressure.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) fn current_pointer(down: bool) -> SurfacePointer {
    CURRENT_POINTER
        .with(Cell::get)
        .unwrap_or(SurfacePointer::mouse(down))
}

/// The pointer the runtime named for the event being handled, if it named one:
/// `None` on a shell that does not tell pointers apart.
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) fn named_pointer() -> Option<SurfacePointer> {
    CURRENT_POINTER.with(Cell::get)
}

/// Whether surface `id` is registered (created and not yet unregistered —
/// an unmounted `RenderSurface` unregisters itself).
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) fn surface_is_registered(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(|s| s.id == id))
}

/// Whether surface `id` asked for pointer events
/// ([`RenderSurfaceHandle::set_pointer_events`]).
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
fn wants_pointer_events(id: usize) -> bool {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .any(|s| s.id == id && s.pointer_events.get())
    })
}

/// Deliver a press, move or release of `pointer` at `(x, y)` (surface-local)
/// to surface `id`: as `PointerDown`/`PointerMove`/`PointerUp` to a surface
/// that asked for pointer events, followed by a `Pinch` when it moved one
/// of two touches; as `MouseDown`/`MouseMove`/`MouseUp` to any other.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_surface_pointer(
    id: usize,
    phase: PointerPhase,
    x: f32,
    y: f32,
    pointer: SurfacePointer,
) {
    if surface_is_raw(id) {
        return;
    }
    if !wants_pointer_events(id) {
        let event = match phase {
            PointerPhase::Down(button) => SurfaceEvent::MouseDown { x, y, button },
            PointerPhase::Move => SurfaceEvent::MouseMove { x, y },
            PointerPhase::Up(button) => SurfaceEvent::MouseUp { x, y, button },
        };
        dispatch_surface_event(id, event);
        return;
    }
    let event = match phase {
        PointerPhase::Down(button) => SurfaceEvent::PointerDown {
            x,
            y,
            button,
            pointer,
        },
        PointerPhase::Move => SurfaceEvent::PointerMove { x, y, pointer },
        PointerPhase::Up(button) => SurfaceEvent::PointerUp {
            x,
            y,
            button,
            pointer,
        },
    };
    dispatch_surface_event(id, event);
    if pointer.kind != SurfacePointerKind::Touch {
        return;
    }
    let pinch = with_pinch(id, |t| match phase {
        PointerPhase::Down(_) => {
            t.down(pointer.id, x, y);
            None
        }
        PointerPhase::Move => t.moved(pointer.id, x, y),
        PointerPhase::Up(_) => {
            t.up(pointer.id);
            None
        }
    });
    if let Some((x, y, scale)) = pinch {
        dispatch_surface_event(id, SurfaceEvent::Pinch { x, y, scale });
    }
}

/// The platform took `pointer` away mid-press (a touch the system
/// cancelled), or its release went missing: `PointerCancel` to a surface that
/// asked for pointer events; to any other a `MouseUp` at `(x, y)` for each of
/// `buttons`, the ones it heard pressed, so it is not left mid-drag.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_surface_pointer_cancel(
    id: usize,
    x: f32,
    y: f32,
    pointer: SurfacePointer,
    buttons: &[SurfaceMouseButton],
) {
    if surface_is_raw(id) {
        return;
    }
    if !wants_pointer_events(id) {
        for &button in buttons {
            dispatch_surface_event(id, SurfaceEvent::MouseUp { x, y, button });
        }
        return;
    }
    dispatch_surface_event(id, SurfaceEvent::PointerCancel { pointer });
    with_pinch(id, |t| t.up(pointer.id));
}

/// A zoom gesture over surface `id` at `(x, y)`: a trackpad pinch, or
/// Ctrl+wheel (what a browser turns a trackpad pinch into). Delivered as a
/// `Pinch` to a surface that asked for pointer events; answers whether it
/// was, so the caller delivers a wheel event as it always has otherwise.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_surface_zoom(id: usize, x: f32, y: f32, scale: f32) -> bool {
    if !wants_pointer_events(id) || !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    dispatch_surface_event(id, SurfaceEvent::Pinch { x, y, scale });
    true
}

/// The scale a wheel turn of `delta_y` logical pixels zooms by: 100 px of
/// wheel is a factor of e, the curve browsers and most canvas apps use.
/// `delta_y` has the DOM's sign (`WheelEvent.deltaY`: positive is the wheel
/// turned towards the user, which zooms out); desktop negates winit's.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn wheel_zoom_scale(delta_y: f32) -> f32 {
    (-delta_y / 100.0).exp()
}

#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
fn with_pinch<R>(id: usize, f: impl FnOnce(&mut PinchTracker) -> R) -> R {
    PINCHES.with(|p| {
        let mut p = p.borrow_mut();
        let i = match p.iter().position(|(s, _)| *s == id) {
            Some(i) => i,
            None => {
                p.push((id, PinchTracker::default()));
                p.len() - 1
            }
        };
        f(&mut p[i].1)
    })
}

/// Asks the surface's [`RenderSurfaceHandle::set_key_handler`] whether `key`
/// is claimed (issue #482). This is independent of, and runs in addition to,
/// the normal [`dispatch_surface_event`] delivery of `KeyDown`/`KeyUp` — call
/// both, not one instead of the other.
///
/// Answers `false` — the fail-safe "not claimed" default — when the surface
/// has no key handler registered, or no surface with this id exists, so an
/// unclaimed key is never swallowed by a surface that never opted in.
pub fn dispatch_surface_key_event(id: usize, key: &SurfaceKeyData) -> bool {
    SURFACE_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        reg.iter()
            .find(|s| s.id == id)
            .and_then(|s| s.key_handler.borrow().as_ref().map(|handler| handler(key)))
            .unwrap_or(false)
    })
}

/// Set the currently focused render surface.
pub fn set_focused_surface(id: Option<usize>) {
    let doc = rinch_core::current_dispatching_doc();
    let old = FOCUSED_SURFACE.with(|f| {
        let mut f = f.borrow_mut();
        let old = f.iter().find(|&&(d, _)| d == doc).map(|&(_, id)| id);
        f.retain(|&(d, _)| d != doc);
        if let Some(id) = id {
            f.push((doc, id));
        }
        old
    });
    // Dispatch focus events
    if old != id {
        if let Some(old_id) = old {
            dispatch_surface_event(old_id, SurfaceEvent::FocusLost);
        }
        if let Some(new_id) = id {
            dispatch_surface_event(new_id, SurfaceEvent::FocusGained);
        }
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    crate::raw_input::web::sync();
}

/// Get the currently focused render surface ID: the one the current
/// document's code focused (each desktop window keeps its own, #2416), else
/// one focused from outside any document.
pub fn focused_surface_id() -> Option<usize> {
    let doc = rinch_core::current_dispatching_doc();
    FOCUSED_SURFACE.with(|f| {
        let f = f.borrow();
        let of = |d: Option<u64>| f.iter().find(|&&(k, _)| k == d).map(|&(_, id)| id);
        of(doc).or_else(|| doc.and(of(None)))
    })
}

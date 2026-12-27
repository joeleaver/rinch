//! Raw pointer motion: delivering it and subscribing to it.

use std::cell::RefCell;
use std::rc::Rc;

use super::{HANDLERS, MotionHandler, NEXT_HANDLER, PointerMotion};

/// Deliver one step of raw pointer motion: to the `RenderSurface` holding a
/// granted lock (as `SurfaceEvent::PointerMotion`), then to every
/// [`on_pointer_motion`] handler, in one batch and untracked. Non-finite and
/// zero motion is dropped.
///
/// The desktop shell, `RinchApp` (for `PlatformEvent::PointerMotion`, which a
/// native embed host forwards) and `rinch-web` call this; a host with motion
/// of its own may too.
pub fn dispatch_pointer_motion(dx: f64, dy: f64) {
    if crate::raw_input::in_use() {
        crate::render_surface::route_raw_motion(dx, dy);
    }
    dispatch_routed_motion(dx, dy);
}

/// [`dispatch_pointer_motion`] of motion the raw surfaces have heard already
/// (`app/raw_host.rs`).
pub(crate) fn dispatch_routed_motion(dx: f64, dy: f64) {
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return;
    }
    let surface = super::locked_surface();
    let handlers: Vec<MotionHandler> =
        HANDLERS.with(|h| h.borrow().iter().map(|(_, f)| f.clone()).collect());
    if surface.is_none() && handlers.is_empty() {
        return;
    }
    let motion = PointerMotion { dx, dy };
    rinch_core::batch(|| {
        rinch_core::untracked_handler(|| {
            if let Some(id) = surface {
                crate::render_surface::dispatch_locked_surface_event(
                    id,
                    crate::render_surface::SurfaceEvent::PointerMotion {
                        dx: dx as f32,
                        dy: dy as f32,
                    },
                );
            }
            for handler in handlers {
                // A handler that (somehow) dispatches motion from inside
                // itself is not run a second time.
                if let Ok(mut handler) = handler.try_borrow_mut() {
                    handler(motion);
                }
            }
        });
    });
}

/// A registration made by [`on_pointer_motion`].
///
/// Made while a component renders, the component owns the handler: it goes
/// when the component unmounts, and dropping this does nothing. Made where
/// nothing owns it (an event handler, a timer), **this value is the
/// handler's lifetime**: dropping it removes the handler, so keep it as long
/// as the motion is wanted. (Dropping does not cancel in a component because
/// `let _ = on_pointer_motion(..)` there is the ordinary spelling.)
#[derive(Debug)]
#[must_use = "outside a component, dropping the subscription removes the handler at once"]
pub struct PointerMotionSubscription {
    id: u64,
    /// A component's scope removes the handler: dropping this does not.
    owned: bool,
}

impl PointerMotionSubscription {
    /// Stop delivering motion to the handler now, before its component goes.
    pub fn cancel(self) {
        remove_handler(self.id);
    }
}

impl Drop for PointerMotionSubscription {
    fn drop(&mut self) {
        if !self.owned {
            remove_handler(self.id);
        }
    }
}

fn remove_handler(id: u64) {
    let _ = HANDLERS.try_with(|h| h.borrow_mut().retain(|(i, _)| *i != id));
}

/// Hear the mouse's raw relative motion: `handler` gets each step's
/// [`PointerMotion`] (`dx`, `dy`).
///
/// - **Units.** The platform's own, not logical pixels: unaccelerated device
///   counts on X11 and Windows, unaccelerated surface units on Wayland,
///   points on macOS, `movementX`/`Y` in the browser (CSS pixels in Firefox;
///   Chrome's have been physical pixels on some platforms). Multiply by a
///   sensitivity the app chooses.
/// - **When.** While a pointer lock is held, every motion. Without one, on the
///   desktop, every motion while the window has focus (wherever the cursor
///   is, and unclamped at the screen's edge) — enough for a drag-to-orbit
///   camera; in the browser, while the pointer moves over the page. A burst
///   of motion within one turn of the desktop event loop is summed into one
///   step, as a browser sends one `mousemove` per frame.
/// - **Lifetime.** Registered with the component being rendered: the handler
///   is removed when that component unmounts. Outside a component (an event
///   handler) it lives as long as the returned [`PointerMotionSubscription`]:
///   dropping it, or [`cancel`](PointerMotionSubscription::cancel), removes
///   it.
///
/// The handler runs untracked and in a batch, like an event handler.
pub fn on_pointer_motion(
    handler: impl FnMut(PointerMotion) + 'static,
) -> PointerMotionSubscription {
    let id = NEXT_HANDLER.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    let handler: MotionHandler = Rc::new(RefCell::new(handler));
    HANDLERS.with(|h| h.borrow_mut().push((id, handler)));
    let owned = rinch_core::reactive::on_cleanup(move || remove_handler(id));
    PointerMotionSubscription { id, owned }
}

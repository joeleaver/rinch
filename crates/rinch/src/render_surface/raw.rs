//! A surface's raw input slot, as the rest of the surface code sees it: what
//! its ordinary handler must not hear, and what the slot's control asked for.
//! The feature is [`crate::raw_input`].

use std::sync::Arc;

use super::*;
use crate::raw_input::state::RawSlot;
#[cfg(raw_host)]
use crate::raw_input::{route::Member, state::LockWish};

impl RenderSurfaceHandle {
    /// The raw slot in charge of this surface's input: one is set, and a
    /// `RenderSurface` component shows the surface. A surface only bound to
    /// an element has nothing that routes to it, so keeps its own events.
    fn raw_in_charge(&self) -> Option<Arc<RawSlot>> {
        if !crate::raw_input::in_use() || self.element.mounted.borrow().is_none() {
            return None;
        }
        self.raw.borrow().clone()
    }

    /// Whether the raw stream carries `event`, so the ordinary handler must
    /// not hear it as well.
    pub(super) fn raw_carries(&self, event: &SurfaceEvent) -> bool {
        self.raw_in_charge().is_some_and(|slot| slot.carries(event))
    }
}

fn surface(id: usize) -> Option<RenderSurfaceHandle> {
    SURFACE_REGISTRY.with(|reg| reg.borrow().iter().find(|s| s.id == id).cloned())
}

/// Whether surface `id`'s pointer events are raw. Its wheel with Ctrl is then
/// a wheel, not a `Pinch`, and its touches are not tracked for one.
#[cfg(raw_host)]
pub(crate) fn surface_is_raw(id: usize) -> bool {
    crate::raw_input::in_use()
        && SURFACE_REGISTRY.with(|reg| {
            reg.borrow()
                .iter()
                .any(|s| s.id == id && s.raw_in_charge().is_some())
        })
}

/// Whether surface `s` is a canvas of the page's own, not one in a document
/// rinch lays out.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn on_the_page(s: &RenderSurfaceHandle) -> bool {
    s.canvas.borrow().is_some()
}

/// The raw surfaces shown in document `doc` (`None`: in the page, a browser's
/// own document), each with its size and `scale`.
#[cfg(raw_host)]
pub(crate) fn raw_members(doc: Option<u64>, scale: f64) -> Vec<Member> {
    SURFACE_REGISTRY.with(|reg| {
        reg.borrow()
            .iter()
            .filter_map(|s| {
                let slot = s.raw_in_charge()?;
                let shown = s.element.mounted.borrow().as_ref().is_some_and(|e| {
                    e.is_connected()
                        && (doc.is_none() || rinch_core::doc_identity(e.doc_key()) == doc)
                });
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                let shown = shown && on_the_page(s) == doc.is_none();
                shown.then(|| Member {
                    slot,
                    size: *s.layout_size.lock().unwrap(),
                    scale,
                })
            })
            .collect()
    })
}

/// Act on what `members`' controls asked for since the last time: the lock,
/// and handlers taken off that `holds` (the router) has nothing down for.
#[cfg(raw_host)]
pub(crate) fn apply_raw_wishes(members: &[Member], holds: impl Fn(usize) -> bool) {
    for Member { slot, .. } in members {
        let id = slot.surface;
        if slot.is_removed() {
            if !holds(id)
                && let Some(surface) = surface(id)
            {
                surface
                    .raw
                    .borrow_mut()
                    .take_if(|now| Arc::ptr_eq(now, slot));
            }
            continue;
        }
        match slot.take_wish() {
            Some(LockWish::Request) => {
                if let Some(surface) = surface(id)
                    && let Err(why) = surface.request_pointer_lock()
                {
                    tracing::warn!(surface = id, "raw input: no pointer lock: {why}");
                }
            }
            Some(LockWish::Release) if crate::pointer_lock::held_by_surface(id) => {
                crate::pointer_lock::release();
            }
            _ => {}
        }
    }
}

/// Motion from a host that hands it straight to
/// [`crate::window::dispatch_pointer_motion`] (a browser, an embed host): to
/// the raw surface that holds the lock.
pub(crate) fn route_raw_motion(dx: f64, dy: f64) {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    crate::raw_input::web::motion(dx, dy);
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
            return;
        }
        if let Some(slot) = crate::pointer_lock::locked_surface()
            .and_then(surface)
            .and_then(|s| s.raw_in_charge())
        {
            crate::raw_input::state::deliver(vec![(
                slot,
                crate::raw_input::RawInput::Motion { delta: (dx, dy) },
            )]);
        }
    }
}

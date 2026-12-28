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

    /// Whether this surface's events are raw, and whether its keys are too:
    /// for the event in hand where the event thread routes them, which can be
    /// before the handler set now was, or after it was taken off.
    fn raw_now(&self) -> Option<bool> {
        #[cfg(feature = "windowing")]
        if crate::raw_input::in_use()
            && let Some(raw) = self.routed_elsewhere()
        {
            return raw.iter().find(|(id, _)| *id == self.id).map(|r| r.1);
        }
        self.raw_in_charge().map(|slot| slot.hears_keys())
    }

    /// What the event thread last said of the document this surface is in, if
    /// it routes that document's raw input.
    #[cfg(feature = "windowing")]
    fn routed_elsewhere(&self) -> Option<RawList> {
        let mounted = self.element.mounted.borrow();
        let doc = rinch_core::doc_identity(mounted.as_ref()?.doc_key())?;
        ROUTED.with(|r| {
            let routed = r.borrow();
            routed
                .iter()
                .find(|(d, _)| *d == doc)
                .map(|(_, raw)| raw.clone())
        })
    }

    /// Whether the raw stream carries `event`, so the ordinary handler must
    /// not hear it as well.
    pub(super) fn raw_carries(&self, event: &SurfaceEvent) -> bool {
        let raw = |hears_keys: bool| RawSlot::carries(hears_keys, event);
        // A focus change is in no event's order: the stream tells it to the
        // handler set now too.
        let focus = matches!(event, SurfaceEvent::FocusGained | SurfaceEvent::FocusLost);
        self.raw_now().is_some_and(raw)
            || (focus && self.raw_in_charge().is_some_and(|s| raw(s.hears_keys())))
    }
}

#[cfg(feature = "windowing")]
type RawList = Arc<[(usize, bool)]>;

#[cfg(feature = "windowing")]
thread_local! {
    /// The documents whose raw input the event thread routes, each with the
    /// surfaces that are raw for the event in hand.
    static ROUTED: RefCell<Vec<(u64, RawList)>> = const { RefCell::new(Vec::new()) };
}

/// The event thread routes document `doc`'s raw input: `raw` are the surfaces
/// whose events are raw from here on (`None`: it does so no more). Answers
/// what was so before.
#[cfg(feature = "windowing")]
pub(crate) fn set_routed_raw(doc: u64, raw: Option<RawList>) -> Option<RawList> {
    ROUTED.with(|r| {
        let mut routed = r.borrow_mut();
        let at = routed.iter().position(|(d, _)| *d == doc);
        let before = at.map(|i| routed.swap_remove(i).1);
        routed.extend(raw.map(|raw| (doc, raw)));
        before
    })
}

/// The event thread has let go of the handlers taken off `doc`'s surfaces
/// that are not in `raw`.
#[cfg(feature = "windowing")]
pub(crate) fn forget_removed_raw(doc: u64, raw: &[(usize, bool)]) {
    for Member { slot, .. } in raw_members(Some(doc), 1.0) {
        if slot.is_removed() && !raw.iter().any(|(id, _)| *id == slot.surface) {
            forget_removed(&slot);
        }
    }
}

/// Take `slot` off its surface, unless another handler has been set since.
#[cfg(raw_host)]
fn forget_removed(slot: &Arc<RawSlot>) {
    if let Some(surface) = surface(slot.surface) {
        surface
            .raw
            .borrow_mut()
            .take_if(|now| Arc::ptr_eq(now, slot));
    }
}

/// The event thread gave surface `id` the pointer lock: record it here.
/// Answers whether the surface is still shown.
#[cfg(feature = "windowing")]
pub(crate) fn adopt_pointer_lock(id: usize, mode: crate::window::PointerLockMode) -> bool {
    let Some(element) = surface(id)
        .and_then(|s| s.element())
        .filter(|e| e.is_connected())
    else {
        return false;
    };
    crate::pointer_lock::adopt(element, id, mode);
    true
}

/// Whether surface `id` gets the keyboard from a raw press on it.
#[cfg(feature = "windowing")]
pub(crate) fn raw_focus_on_press(id: usize) -> bool {
    surface(id)
        .and_then(|s| s.raw_in_charge())
        .is_some_and(|slot| slot.options.focus_on_press)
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
                .any(|s| s.id == id && s.raw_now().is_some())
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
                    size: slot.size(&s.layout_size),
                    slot,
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
            if !holds(id) {
                forget_removed(slot);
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
        let holder = crate::pointer_lock::locked_surface().and_then(surface);
        #[cfg(feature = "windowing")]
        if holder
            .as_ref()
            .is_some_and(|s| s.routed_elsewhere().is_some())
        {
            return crate::shell::event_host::raw::motion(dx, dy);
        }
        if let Some(slot) = holder.and_then(|s| s.raw_in_charge()) {
            crate::raw_input::state::deliver(vec![(
                slot,
                crate::raw_input::RawInput::Motion { delta: (dx, dy) },
            )]);
        }
    }
}

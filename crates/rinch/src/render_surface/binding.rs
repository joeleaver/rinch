//! Bound elements (#2219): a surface bound to an element the app built.

use super::*;

// ── Bound elements (#2219) ───────────────────────────────────────────────────

/// A handle's element slot, shared by its clones (see the `element` field).
pub(crate) struct SurfaceElement {
    pub(super) id: usize,
    /// The element the mounted `RenderSurface` component made.
    pub(crate) mounted: RefCell<Option<NodeHandle>>,
}

impl Drop for SurfaceElement {
    /// The handle's last clone is gone: nothing can ask for its surface's lock
    /// or bind it again, so its binding and a lock it holds end.
    fn drop(&mut self) {
        let id = self.id;
        let _ = BINDINGS.try_with(|b| {
            if let Ok(mut b) = b.try_borrow_mut() {
                b.retain(|binding| binding.surface != id);
            }
        });
        crate::pointer_lock::surface_dropped(id);
    }
}

type SurfaceEventSlot = RefCell<Option<Box<dyn Fn(SurfaceEvent)>>>;
type SurfaceEventHandler = std::rc::Rc<SurfaceEventSlot>;

/// One [`RenderSurfaceHandle::bind_element`].
struct Binding {
    surface: usize,
    element: NodeHandle,
    /// Tells this binding from a later one of the same surface, for the
    /// unmount of the component that made it.
    serial: u64,
    /// A component's scope undoes this binding (its cleanup is registered).
    owned: bool,
    /// The surface's event handler, for the motion of a lock it holds while
    /// it is not registered (a handle the `RenderSurface` component never
    /// mounted). Weak: the binding keeps no handle alive.
    handler: std::rc::Weak<SurfaceEventSlot>,
}

thread_local! {
    static BINDINGS: RefCell<Vec<Binding>> = const { RefCell::new(Vec::new()) };
    static NEXT_BINDING: Cell<u64> = const { Cell::new(1) };
}

#[cfg(test)]
thread_local! {
    /// How many scope cleanups `bind` registered, for the fixture that pins
    /// one per binding.
    pub(crate) static CLEANUPS_REGISTERED: Cell<usize> = const { Cell::new(0) };
}

/// What [`RenderSurfaceHandle::bind_element_with`] does with an element
/// already bound to another surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum IfBoundElsewhere {
    /// Take it: the other surface is unbound, and a lock it held on the
    /// element ends (or, under [`LockOnRebind::Move`], is asked for again as
    /// this surface's). The default.
    #[default]
    Take,
    /// Refuse: [`BindElementError::BoundElsewhere`], and nothing changes.
    Refuse,
}

/// What [`RenderSurfaceHandle::bind_element_with`] does with a pointer lock
/// the surface (or, when it takes the element, the surface it takes it from)
/// holds on an element other than the new one's holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LockOnRebind {
    /// The lock ends, as when the surface unmounts. The default.
    #[default]
    Release,
    /// The lock is asked for again on the new element, held by this surface,
    /// without being released first. The desktop grants it at once. A browser
    /// moves a granted lock to the new element (without a new user gesture,
    /// as the Pointer Lock API moves one between elements of a locked
    /// document); if it refuses, the old lock is given back and none is held.
    /// A request refused outright ends the old lock.
    Move,
}

/// Options for [`RenderSurfaceHandle::bind_element_with`]; the defaults are
/// [`bind_element`](RenderSurfaceHandle::bind_element)'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BindElementOptions {
    /// An element bound to another surface: [`IfBoundElsewhere`].
    pub if_bound_elsewhere: IfBoundElsewhere,
    /// A lock held while the binding changes: [`LockOnRebind`].
    pub lock_on_rebind: LockOnRebind,
    /// Whether a binding made inside a component (while it renders, or in
    /// its event handlers or effects) is undone when that component unmounts
    /// (`true`, the default). `false`: it lasts until unbound, re-bound, or
    /// the handle's last clone drops, wherever it was made.
    pub scoped: bool,
}

impl Default for BindElementOptions {
    fn default() -> Self {
        Self {
            if_bound_elsewhere: IfBoundElsewhere::Take,
            lock_on_rebind: LockOnRebind::Release,
            scoped: true,
        }
    }
}

impl BindElementOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set [`if_bound_elsewhere`](Self::if_bound_elsewhere).
    pub fn if_bound_elsewhere(mut self, choice: IfBoundElsewhere) -> Self {
        self.if_bound_elsewhere = choice;
        self
    }

    /// Set [`lock_on_rebind`](Self::lock_on_rebind).
    pub fn lock_on_rebind(mut self, choice: LockOnRebind) -> Self {
        self.lock_on_rebind = choice;
        self
    }

    /// Set [`scoped`](Self::scoped).
    pub fn scoped(mut self, scoped: bool) -> Self {
        self.scoped = scoped;
        self
    }
}

/// Why [`RenderSurfaceHandle::bind_element_with`] refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BindElementError {
    /// The element is bound to another surface (its [`id`](RenderSurfaceHandle::id)),
    /// and the options said [`IfBoundElsewhere::Refuse`].
    BoundElsewhere {
        /// The surface it is bound to.
        surface: usize,
    },
}

impl std::fmt::Display for BindElementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindElementError::BoundElsewhere { surface } => {
                write!(f, "the element is bound to render surface {surface}")
            }
        }
    }
}

impl std::error::Error for BindElementError {}

fn same_node(a: &NodeHandle, b: &NodeHandle) -> bool {
    a.node_id() == b.node_id() && a.doc_key() == b.doc_key()
}

pub(super) fn bound_element(id: usize) -> Option<NodeHandle> {
    BINDINGS.with(|b| {
        b.borrow()
            .iter()
            .find(|binding| binding.surface == id)
            .map(|binding| binding.element.clone())
    })
}

/// Whether `surface`'s lock is held by an element other than `keep`: what a
/// binding change ends (or moves).
fn lock_elsewhere(surface: usize, keep: &NodeHandle) -> bool {
    crate::pointer_lock::held_element(surface).is_some_and(|held| !same_node(&held, keep))
}

pub(super) fn bind(
    handle: &RenderSurfaceHandle,
    element: &NodeHandle,
    options: BindElementOptions,
) -> Result<(), BindElementError> {
    let id = handle.id;
    let other = BINDINGS.with(|b| {
        b.borrow()
            .iter()
            .find(|binding| binding.surface != id && same_node(&binding.element, element))
            .map(|binding| binding.surface)
    });
    if let Some(other) = other
        && options.if_bound_elsewhere == IfBoundElsewhere::Refuse
    {
        return Err(BindElementError::BoundElsewhere { surface: other });
    }
    // The same element again, already owned by a scope: nothing to change,
    // and no second cleanup piled on the owner (a handler or an effect that
    // binds on every run).
    let owned_already = BINDINGS.with(|b| {
        b.borrow().iter().any(|binding| {
            binding.surface == id && binding.owned && same_node(&binding.element, element)
        })
    });
    if options.scoped && owned_already {
        return Ok(());
    }
    // A lock that the change takes from its element (this surface's, held by
    // its old element) or from its surface (the other's, on this element).
    let ours = lock_elsewhere(id, element)
        || other.is_some_and(|other| {
            crate::pointer_lock::held_element(other).is_some_and(|held| same_node(&held, element))
        });
    let serial = NEXT_BINDING.with(|n| {
        let serial = n.get();
        n.set(serial + 1);
        serial
    });
    BINDINGS.with(|b| {
        let mut b = b.borrow_mut();
        b.retain(|binding| binding.surface != id && Some(binding.surface) != other);
        b.push(Binding {
            surface: id,
            element: element.clone(),
            serial,
            owned: false,
            handler: std::rc::Rc::downgrade(&handle.event_handler),
        });
    });
    if ours {
        let moved = options.lock_on_rebind == LockOnRebind::Move
            && crate::pointer_lock::request(
                crate::window::PointerLockTarget::Element(element.clone()),
                Some(id),
            )
            .is_ok();
        if !moved {
            crate::pointer_lock::release();
        }
    }
    if options.scoped && rinch_core::reactive::on_cleanup(move || unbind(id, Some(serial))) {
        #[cfg(test)]
        CLEANUPS_REGISTERED.with(|n| n.set(n.get() + 1));
        BINDINGS.with(|b| {
            if let Some(binding) = b
                .borrow_mut()
                .iter_mut()
                .find(|binding| binding.serial == serial)
            {
                binding.owned = true;
            }
        });
    }
    Ok(())
}

/// Undo `surface`'s binding (only binding `serial`, if given); a lock its
/// element holds for it ends.
pub(super) fn unbind(surface: usize, serial: Option<u64>) {
    let removed = BINDINGS.with(|b| {
        let mut b = b.borrow_mut();
        let at = b.iter().position(|binding| {
            binding.surface == surface && serial.is_none_or(|s| s == binding.serial)
        })?;
        Some(b.remove(at).element)
    });
    if let Some(element) = removed
        && crate::pointer_lock::held_element(surface).is_some_and(|held| same_node(&held, &element))
    {
        crate::pointer_lock::release();
    }
}

/// Deliver `event` (a locked surface's motion) to surface `id`: through the
/// registry like any surface event, or, for a surface that is not registered
/// but has an element bound, to its handler directly.
pub(crate) fn dispatch_locked_surface_event(id: usize, event: SurfaceEvent) {
    let registered = SURFACE_REGISTRY.with(|reg| reg.borrow().iter().any(|s| s.id == id));
    if registered {
        dispatch_surface_event(id, event);
        return;
    }
    let handler: Option<SurfaceEventHandler> = BINDINGS.with(|b| {
        b.borrow()
            .iter()
            .find(|binding| binding.surface == id)
            .and_then(|binding| binding.handler.upgrade())
    });
    if let Some(handler) = handler
        && let Some(ref handler) = *handler.borrow()
    {
        handler(event);
    }
}

impl std::fmt::Debug for RenderSurfaceHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderSurfaceHandle")
            .field("id", &self.id)
            .field("viewport_name", &self.viewport_name)
            .field("is_video", &self.is_video)
            .finish()
    }
}

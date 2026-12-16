//! Handlers for an element's scrolling: `onscroll`, `onwheel`, and the
//! scroll snap events `onscrollsnapchange` / `onscrollsnapchanging`
//! (css-scroll-snap-2, #3694).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::{EventHandlerId, next_handler_id};

/// Where a scroll container sits after it scrolled — the payload handed to a
/// [`ScrollCallback`].
///
/// `onscroll` means "this element scrolled", not "this element scrolled
/// vertically": one gesture can move a container on both axes, and a container
/// can be horizontal-only. Both offsets therefore travel together, so a
/// listener never has to go back to the DOM to learn what the other axis did
/// (issue #177).
///
/// `#[non_exhaustive]`: a field can be added in a minor release without that
/// being a breaking change for downstream code. Construct one with
/// [`ScrollEvent::new`] rather than a struct literal, and read fields by name.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollEvent {
    /// Distance the content is scrolled down, in logical pixels (`scrollTop`).
    pub scroll_top: f64,
    /// Distance the content is scrolled right, in logical pixels
    /// (`scrollLeft`).
    pub scroll_left: f64,
}

impl ScrollEvent {
    /// A scroll event at the given offsets.
    pub fn new(scroll_top: f64, scroll_left: f64) -> Self {
        Self {
            scroll_top,
            scroll_left,
        }
    }
}

/// Cloneable callback for scroll events.
///
/// Receives a [`ScrollEvent`] carrying the container's offset on **both** axes.
#[derive(Clone)]
pub struct ScrollCallback(pub Rc<dyn Fn(ScrollEvent)>);

impl ScrollCallback {
    /// Create a new scroll callback from a function.
    ///
    /// Bound to the ambient owner, as [`Callback`](crate::element::Callback)
    /// is (issue #3027).
    pub fn new<F: Fn(ScrollEvent) + 'static>(f: F) -> Self {
        let owner = crate::reactive::CreatorOwner::capture();
        Self(Rc::new(move |event| owner.run(|| f(event))))
    }

    /// Invoke the callback with the container's current scroll offsets.
    ///
    /// Runs untracked (issue #285): called from inside an effect, the
    /// handler's signal reads do not subscribe that effect.
    pub fn invoke(&self, event: ScrollEvent) {
        crate::reactive::untracked_handler(|| (self.0)(event))
    }
}

impl<F: Fn(ScrollEvent) + 'static> From<F> for ScrollCallback {
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

impl std::fmt::Debug for ScrollCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScrollCallback(...)")
    }
}

impl crate::element::IntoEventHandler<ScrollCallback> for ScrollCallback {
    fn into_event_handler(self) -> ScrollCallback {
        self
    }
}

impl<F: Fn(ScrollEvent) + 'static> crate::element::IntoEventHandler<ScrollCallback> for F {
    fn into_event_handler(self) -> ScrollCallback {
        ScrollCallback::from(self)
    }
}

/// A wheel turn (or trackpad scroll, or pinch) over an element — the payload
/// handed to an element's `onwheel` handler.
///
/// The deltas have the DOM's sign and unit on every backend
/// (`WheelEvent.deltaX/deltaY`): **logical pixels**, positive `delta_y` when
/// the content would move up (the wheel turned towards the user, a two-finger
/// swipe up), positive `delta_x` when it would move left. A notched wheel's
/// lines are 40 px each, as the desktop scrolls them; a page is the window's
/// height.
///
/// A trackpad **pinch** arrives as a wheel with `modifiers.ctrl` set, as a
/// browser reports it: spreading the fingers is a negative `delta_y`, and
/// [`zoom_factor`](Self::zoom_factor) turns either a pinch or a Ctrl+wheel
/// into the same scale.
///
/// `#[non_exhaustive]`: build one with [`WheelEvent::new`].
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WheelEvent {
    /// Horizontal distance in logical pixels; positive scrolls right.
    pub delta_x: f32,
    /// Vertical distance in logical pixels; positive scrolls down.
    pub delta_y: f32,
    /// The pointer, in logical window pixels (the frame of
    /// [`ClickContext::mouse_x`](super::ClickContext::mouse_x)).
    pub x: f32,
    /// The pointer, in logical window pixels.
    pub y: f32,
    /// Shift / Ctrl / Alt / Meta at the time of the wheel. Ctrl is set for a
    /// trackpad pinch.
    pub modifiers: super::ModifierState,
    /// The element under the pointer, the DOM's `event.target`: the deepest
    /// element the wheel is over (over text, the element holding it), which
    /// is the handler's own element or one inside it. On the web, under an
    /// element rinch did not create (raw HTML), the nearest one it did. `None`
    /// for an event built by hand.
    ///
    /// Turn it into a handle with [`NodeHandle::handle_for`] on any handle
    /// of the same document (the handler's own element, typically) to walk
    /// up from it — for instance to ask which scroll container inside the
    /// handler's element a plain wheel would move
    /// ([`NodeHandle::can_scroll_toward`]) before taking the wheel for
    /// itself.
    ///
    /// [`NodeHandle::handle_for`]: crate::dom::NodeHandle::handle_for
    /// [`NodeHandle::can_scroll_toward`]: crate::dom::NodeHandle::can_scroll_toward
    pub target: Option<crate::dom::NodeId>,
}

impl WheelEvent {
    /// A wheel event with these deltas at `(x, y)`, no modifiers held.
    pub fn new(delta_x: f32, delta_y: f32, x: f32, y: f32) -> Self {
        Self {
            delta_x,
            delta_y,
            x,
            y,
            modifiers: super::ModifierState::default(),
            target: None,
        }
    }

    /// The same event with these modifiers.
    pub fn with_modifiers(mut self, modifiers: super::ModifierState) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// The same event over this element ([`target`](Self::target)).
    pub fn with_target(mut self, target: crate::dom::NodeId) -> Self {
        self.target = Some(target);
        self
    }

    /// The deltas the default scroll moves by: these deltas, except that with
    /// Shift held a wheel with no sideways part scrolls sideways by its
    /// vertical one where the platform does that ([`shift_wheel_turns_sideways`]:
    /// Linux and Windows, as Chrome and Firefox scroll there; not macOS, whose
    /// mouse wheel already arrives sideways under Shift and whose trackpad
    /// with Shift held stays vertical). A handler that wants to know where
    /// the default scroll would go — or to scroll the way it does — reads this.
    pub fn scroll_deltas(&self) -> (f32, f32) {
        if self.modifiers.shift && self.delta_x == 0.0 && shift_wheel_turns_sideways() {
            (self.delta_y, 0.0)
        } else {
            (self.delta_x, self.delta_y)
        }
    }

    /// The scale this wheel zooms by when it is read as a zoom (a pinch, or
    /// Ctrl/Cmd+wheel): 100 px of `delta_y` is a factor of *e*, the curve
    /// browsers and most canvas apps use. Above 1 zooms in.
    pub fn zoom_factor(&self) -> f32 {
        (-self.delta_y / 100.0).exp()
    }
}

thread_local! {
    static SHIFT_WHEEL_SIDEWAYS: std::cell::Cell<bool> =
        const { std::cell::Cell::new(!cfg!(target_os = "macos")) };
}

/// Whether Shift turns a vertical-only wheel sideways for the default scroll
/// on this platform ([`WheelEvent::scroll_deltas`]): yes on Linux and Windows
/// (Chrome's and Firefox's behaviour there), no on macOS, where the system
/// does it for a mouse wheel itself. Native builds answer by the target OS;
/// rinch-web sets it from `navigator.platform` when it installs its wheel
/// listener.
pub fn shift_wheel_turns_sideways() -> bool {
    SHIFT_WHEEL_SIDEWAYS.with(std::cell::Cell::get)
}

/// Set [`shift_wheel_turns_sideways`] for this thread: the web backend's
/// platform answer, and tests of the macOS half. Not app API.
#[doc(hidden)]
pub fn set_shift_wheel_turns_sideways(on: bool) {
    SHIFT_WHEEL_SIDEWAYS.with(|c| c.set(on));
}

/// Cloneable callback for an element's `onwheel`.
///
/// Receives the [`WheelEvent`] and answers whether it **consumed** it: `true`
/// stops the wheel — no ancestor's `onwheel` is offered it and no scroll
/// container scrolls (the browser's `preventDefault()`). `false` lets it go on
/// as if the handler were not there.
#[derive(Clone)]
pub struct WheelCallback(pub Rc<dyn Fn(&WheelEvent) -> bool>);

impl WheelCallback {
    /// Create a new wheel callback from a function.
    pub fn new<F: Fn(&WheelEvent) -> bool + 'static>(f: F) -> Self {
        Self(Rc::new(f))
    }

    /// Invoke the callback; answers whether it consumed the wheel.
    ///
    /// Runs untracked (issue #285), like every other app callback.
    pub fn invoke(&self, event: &WheelEvent) -> bool {
        crate::reactive::untracked_handler(|| (self.0)(event))
    }
}

impl std::fmt::Debug for WheelCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WheelCallback(...)")
    }
}

/// Registry that maps event handler IDs to scroll callbacks.
pub struct ScrollRegistry {
    handlers: HashMap<EventHandlerId, ScrollCallback>,
}

impl ScrollRegistry {
    fn new() -> Self {
        Self {
            handlers: HashMap::new(),
        }
    }
}

/// Register a scroll event handler and return its ID.
///
/// The handler will be called when an element with the corresponding
/// `data-onscroll` attribute is scrolled, passing a [`ScrollEvent`] with the
/// container's offset on both axes.
#[doc(hidden)]
pub fn register_scroll_handler(callback: ScrollCallback) -> EventHandlerId {
    let id = next_handler_id();
    // Re-enter the registration-time context root and owner on dispatch
    // (issues #136, #141).
    let root = crate::context::current_context_root();
    crate::reactive::record_handler(id);
    let owner = crate::reactive::Owner::current();
    let callback = ScrollCallback::new(move |event| {
        let _root = crate::context::push_context_root(root);
        let _owner = owner.push();
        callback.invoke(event);
    });
    SCROLL_REGISTRY.with(|registry| {
        registry.borrow_mut().handlers.insert(id, callback);
    });
    id
}

/// Dispatch a scroll event to the handler with the given ID.
///
/// Returns `true` if a handler was found and called.
pub fn dispatch_scroll_event(id: EventHandlerId, event: ScrollEvent) -> bool {
    let handler: Option<ScrollCallback> =
        SCROLL_REGISTRY.with(|registry| registry.borrow().handlers.get(&id).cloned());
    if let Some(h) = handler {
        crate::reactive::batch(|| h.invoke(event));
        true
    } else {
        false
    }
}

/// Register an element wheel handler (`onwheel`) and return its ID, to be
/// written to the element's `data-onwheel` attribute.
///
/// Owned by the scope registering it, and re-enters that scope and context
/// root on dispatch (issues #136, #141), like every other handler.
#[doc(hidden)]
pub fn register_wheel_handler(callback: WheelCallback) -> EventHandlerId {
    let id = next_handler_id();
    let root = crate::context::current_context_root();
    crate::reactive::record_handler(id);
    let owner = crate::reactive::Owner::current();
    let callback = WheelCallback::new(move |event| {
        let _root = crate::context::push_context_root(root);
        let _owner = owner.push();
        callback.invoke(event)
    });
    WHEEL_REGISTRY.with(|registry| {
        registry.borrow_mut().insert(id, callback);
    });
    id
}

/// Whether a wheel handler is still registered under this id. See
/// [`has_click_handler`](super::has_click_handler).
pub fn has_wheel_handler(id: EventHandlerId) -> bool {
    WHEEL_REGISTRY.with(|registry| registry.borrow().contains_key(&id))
}

/// Offer a wheel to the `onwheel` handler with the given ID, as one
/// transaction (`batch`). Answers whether it **consumed** the wheel; a missing
/// handler (freed with its scope, #141) consumed nothing.
pub fn dispatch_wheel_handler(id: EventHandlerId, event: &WheelEvent) -> bool {
    let handler: Option<WheelCallback> =
        WHEEL_REGISTRY.with(|registry| registry.borrow().get(&id).cloned());
    match handler {
        Some(h) => crate::reactive::batch(|| h.invoke(event)),
        None => false,
    }
}

/// Offer a wheel to a chain of `onwheel` handlers, nearest first — the ids a
/// backend read off the element under the pointer and its ancestors **before**
/// calling any of them (a handler may change the tree; the path is the one the
/// wheel turned over). Stops at the first handler that consumes it and answers
/// whether one did; a consumed wheel scrolls nothing.
pub fn dispatch_wheel_handler_chain(
    ids: impl IntoIterator<Item = EventHandlerId>,
    event: &WheelEvent,
) -> bool {
    ids.into_iter().any(|id| dispatch_wheel_handler(id, event))
}

/// The snap targets a scroll container rests on, or is headed for — the
/// payload of `onscrollsnapchange` and `onscrollsnapchanging`, the DOM's
/// `SnapEvent` (css-scroll-snap-2 §3).
///
/// `snap_target_block` is the element the container snaps to on its block
/// axis (vertically, in rinch's only writing mode) and `snap_target_inline`
/// the one on its inline axis (horizontally); `None` on an axis where it
/// snaps to nothing (it does not snap that axis, a `proximity` container
/// out of reach of every area, or the container stopped snapping). Turn an id
/// into a handle with [`NodeHandle::handle_for`] on any handle of the same
/// document.
///
/// When each fires is Chrome's rule (the guide's `rsx-syntax.md`, "Scroll
/// snapping"; `docs/design/scroll-snap.md` §5):
/// `onscrollsnapchanging` as soon as the target a scroll is headed for
/// changes, during a gesture as well as at its start; `onscrollsnapchange`
/// once a scroll has come to rest on targets other than the last ones it
/// reported. A scroll that ends on the targets it started from fires neither.
///
/// `#[non_exhaustive]`: build one with [`SnapEvent::new`].
///
/// [`NodeHandle::handle_for`]: crate::dom::NodeHandle::handle_for
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnapEvent {
    /// The element snapped to on the block (vertical) axis, `snapTargetBlock`.
    pub snap_target_block: Option<crate::dom::NodeId>,
    /// The element snapped to on the inline (horizontal) axis,
    /// `snapTargetInline`.
    pub snap_target_inline: Option<crate::dom::NodeId>,
}

impl SnapEvent {
    /// An event naming these targets, block (vertical) first.
    pub fn new(
        snap_target_block: Option<crate::dom::NodeId>,
        snap_target_inline: Option<crate::dom::NodeId>,
    ) -> Self {
        Self {
            snap_target_block,
            snap_target_inline,
        }
    }
}

/// Cloneable callback for an element's `onscrollsnapchange` or
/// `onscrollsnapchanging`, handed the [`SnapEvent`].
#[derive(Clone)]
pub struct SnapCallback(pub Rc<dyn Fn(SnapEvent)>);

impl SnapCallback {
    /// Create a new snap callback from a function.
    ///
    /// Bound to the ambient owner, as [`ScrollCallback`] is (issue #3027).
    pub fn new<F: Fn(SnapEvent) + 'static>(f: F) -> Self {
        let owner = crate::reactive::CreatorOwner::capture();
        Self(Rc::new(move |event| owner.run(|| f(event))))
    }

    /// Invoke the callback. Runs untracked (issue #285), like every other app
    /// callback.
    pub fn invoke(&self, event: SnapEvent) {
        crate::reactive::untracked_handler(|| (self.0)(event))
    }
}

impl<F: Fn(SnapEvent) + 'static> From<F> for SnapCallback {
    fn from(f: F) -> Self {
        Self::new(f)
    }
}

impl std::fmt::Debug for SnapCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SnapCallback(...)")
    }
}

impl crate::element::IntoEventHandler<SnapCallback> for SnapCallback {
    fn into_event_handler(self) -> SnapCallback {
        self
    }
}

impl<F: Fn(SnapEvent) + 'static> crate::element::IntoEventHandler<SnapCallback> for F {
    fn into_event_handler(self) -> SnapCallback {
        SnapCallback::from(self)
    }
}

/// Register an `onscrollsnapchange` or `onscrollsnapchanging` handler and
/// return its id, to be written to the element's `data-onscrollsnapchange`
/// or `data-onscrollsnapchanging` attribute.
///
/// Owned by the scope registering it, and re-enters that scope and context
/// root on dispatch (issues #136, #141), like every other handler.
#[doc(hidden)]
pub fn register_snap_handler(callback: SnapCallback) -> EventHandlerId {
    let id = next_handler_id();
    let root = crate::context::current_context_root();
    crate::reactive::record_handler(id);
    let owner = crate::reactive::Owner::current();
    let callback = SnapCallback::new(move |event| {
        let _root = crate::context::push_context_root(root);
        let _owner = owner.push();
        callback.invoke(event);
    });
    SNAP_REGISTRY.with(|registry| {
        registry.borrow_mut().insert(id, callback);
    });
    id
}

/// Dispatch a scroll snap event to the handler with the given id, in one
/// batch. Returns `true` if a handler was found and called.
pub fn dispatch_snap_event(id: EventHandlerId, event: SnapEvent) -> bool {
    let handler = SNAP_REGISTRY.with(|registry| registry.borrow().get(&id).cloned());
    if let Some(h) = handler {
        crate::reactive::batch(|| h.invoke(event));
        true
    } else {
        false
    }
}

thread_local! {
    static SCROLL_REGISTRY: RefCell<ScrollRegistry> = RefCell::new(ScrollRegistry::new());
    /// `onwheel` handlers.
    static WHEEL_REGISTRY: RefCell<HashMap<EventHandlerId, WheelCallback>> =
        RefCell::new(HashMap::new());
    /// `onscrollsnapchange` / `onscrollsnapchanging` handlers (#3694).
    static SNAP_REGISTRY: RefCell<HashMap<EventHandlerId, SnapCallback>> =
        RefCell::new(HashMap::new());
}

/// Remove handler `id` from these registries
/// ([`unregister_handler`](super::unregister_handler)): each callback is
/// dropped after its registry's borrow is released.
pub(super) fn unregister(id: EventHandlerId) {
    let scroll = SCROLL_REGISTRY.with(|r| r.borrow_mut().handlers.remove(&id));
    drop(scroll);
    let wheel = WHEEL_REGISTRY.with(|r| r.borrow_mut().remove(&id));
    drop(wheel);
    let snap = SNAP_REGISTRY.with(|r| r.borrow_mut().remove(&id));
    drop(snap);
}

/// Empty these registries ([`clear_handlers`](super::clear_handlers)).
pub(super) fn clear() {
    SCROLL_REGISTRY.with(|r| r.borrow_mut().handlers.clear());
    WHEEL_REGISTRY.with(|r| r.borrow_mut().clear());
    SNAP_REGISTRY.with(|r| r.borrow_mut().clear());
}

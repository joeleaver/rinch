//! Pointer lock and raw pointer motion (issue #2092), re-exported through
//! [`crate::window`].
//!
//! A game's mouse look or an editor's fly camera needs two things a window
//! does not give by default: the pointer kept in the window and out of sight,
//! and the mouse's motion as deltas that do not stop where the cursor would
//! meet the edge of the screen. `request_pointer_lock` (the window) and
//! `request_pointer_lock_on` (an element; a `RenderSurface` has
//! [`RenderSurfaceHandle::request_pointer_lock`](crate::render_surface::RenderSurfaceHandle::request_pointer_lock))
//! ask for the first, `on_pointer_motion` and
//! [`SurfaceEvent::PointerMotion`](crate::render_surface::SurfaceEvent::PointerMotion)
//! deliver the second, and [`pointer_lock`] says, reactively, what was granted.
//!
//! # Who does the grabbing
//!
//! The state here is per thread (the UI thread); the grab itself is a
//! `PointerLockHost`'s, installed with `set_pointer_lock_host`:
//!
//! - **Desktop**: the shell installs one for the main window when it creates
//!   it (winit's `set_cursor_grab`, `Locked` and else `Confined`, and
//!   `set_cursor_visible(false)`), and removes it when the window is hidden.
//! - **Web**: `rinch-web` installs one at mount (`requestPointerLock`,
//!   `exitPointerLock`, `pointerlockchange`), and forwards `movementX`/`Y`.
//! - **Native embed** (`RinchContext`) and anything else: none, so a request
//!   is `PointerLockError::Unsupported` until the host installs its own.
//!
//! # Release
//!
//! A lock ends — and the host is told to give the pointer back — on
//! `exit_pointer_lock`; when the window loses focus; on Escape, which is
//! consumed (it closes no modal and reaches no handler: the browser's rule);
//! when the element that holds it leaves the document or the `RenderSurface`
//! that holds it unmounts (or its element is unbound or re-bound, or its last
//! handle is dropped: `RenderSurfaceHandle::bind_element`); and when the
//! desktop window is hidden.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::Signal;
use rinch_core::dom::NodeHandle;

mod motion;

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) use motion::dispatch_routed_motion;
pub use motion::{PointerMotionSubscription, dispatch_pointer_motion, on_pointer_motion};

/// What [`request_pointer_lock`] got: read it with [`pointer_lock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerLockMode {
    /// The pointer is held where it was, and hidden. Motion arrives only as
    /// deltas ([`on_pointer_motion`]); the cursor position the document sees
    /// does not move. Wayland, Windows, macOS and the browser.
    Locked,
    /// The pointer is kept inside the window, and hidden, but it still moves
    /// there; the platform could not hold it still. X11, whose winit backend
    /// has no lock. Raw motion still arrives unclamped at the window's edge,
    /// and the document's cursor position is held where it was while the
    /// lock lasts, as under `Locked`.
    Confined,
}

/// Why a pointer-lock request was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PointerLockError {
    /// Nothing on this thread can grab the pointer: no window (before the
    /// event loop made one, or while it is hidden), Android, a native embed
    /// host that installed no [`PointerLockHost`], a WASI guest, or a call
    /// made off the UI thread.
    Unsupported,
    /// The element is not in a document (not mounted yet, or removed).
    NotConnected,
    /// The window does not have the keyboard focus. Desktop: a lock is
    /// granted only to the focused window, as a browser grants one only to
    /// the focused page; ask again once [`window_focused`](crate::window::window_focused)
    /// is `true` (a click in the window gives it focus and is the usual
    /// moment to ask).
    NotFocused,
    /// The platform refused both the lock and the confinement; the text says
    /// why.
    Refused(String),
}

impl std::fmt::Display for PointerLockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PointerLockError::Unsupported => f.write_str("pointer lock is not available here"),
            PointerLockError::NotConnected => f.write_str("the element is not in a document"),
            PointerLockError::NotFocused => f.write_str("the window does not have the focus"),
            PointerLockError::Refused(why) => write!(f, "the platform refused the lock: {why}"),
        }
    }
}

impl std::error::Error for PointerLockError {}

/// One step of relative pointer motion: see [`on_pointer_motion`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PointerMotion {
    /// Horizontal motion, positive to the right.
    pub dx: f64,
    /// Vertical motion, positive downwards.
    pub dy: f64,
}

/// What a [`PointerLockHost`] is asked to lock the pointer to.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum PointerLockTarget {
    /// The window ([`request_pointer_lock`]). A browser host locks the page's
    /// root element.
    Window,
    /// An element ([`request_pointer_lock_on`], or a `RenderSurface`'s own).
    /// A desktop host grabs for the whole window either way; a browser host
    /// calls the element's `requestPointerLock`.
    Element(NodeHandle),
}

/// What grabs and releases the pointer for this thread's window: see the
/// `module docs`. The desktop shell and `rinch-web` install their own;
/// a native embed host that wants pointer lock installs one with
/// `set_pointer_lock_host`.
pub trait PointerLockHost {
    /// Grab the pointer for `target` and hide the cursor.
    ///
    /// `Ok(Some(mode))`: granted now, as `mode` (prefer
    /// [`Locked`](PointerLockMode::Locked); fall back to
    /// [`Confined`](PointerLockMode::Confined) where the platform cannot hold
    /// the pointer still). `Ok(None)`: asked for, and the platform will answer
    /// later (the browser) — report it with [`pointer_lock_changed`].
    /// `Err`: refused.
    fn lock(
        &mut self,
        target: &PointerLockTarget,
    ) -> Result<Option<PointerLockMode>, PointerLockError>;

    /// Give the pointer back and show the cursor. Called only while a lock is
    /// held or pending.
    fn unlock(&mut self);
}

/// A lock that is held, or asked for and pending.
struct Held {
    target: PointerLockTarget,
    /// The `RenderSurface` that asked, which hears the motion as
    /// `SurfaceEvent::PointerMotion`.
    surface: Option<usize>,
    /// The document of the app that asked (`doc_key`): only that app's
    /// focus loss and Escape end the lock, when several `RinchApp`s share
    /// the thread (embedded contexts). `None`: asked from outside any app's
    /// dispatch (a timer), so any app's ends it.
    doc: Option<u64>,
}

type MotionHandler = Rc<RefCell<dyn FnMut(PointerMotion)>>;

/// A window's host: the window (`None` the thread's, `Some(doc)` a desktop
/// window of its own, #2416) and the host that grabs its pointer.
type WindowHost = (Option<u64>, Box<dyn PointerLockHost>);

thread_local! {
    /// The hosts, by the window they grab (#2416): `None` the thread's (the
    /// desktop's main window, the browser, an embed host's), `Some(doc)` a
    /// desktop window of its own, by its document's key.
    static HOST: RefCell<Vec<WindowHost>> = const { RefCell::new(Vec::new()) };
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    /// The granted mode; [`MODE_SIGNAL`] follows it once something reads it.
    static MODE: Cell<Option<PointerLockMode>> = const { Cell::new(None) };
    static MODE_SIGNAL: Cell<Option<Signal<Option<PointerLockMode>>>> = const { Cell::new(None) };
    static HANDLERS: RefCell<Vec<(u64, MotionHandler)>> = const { RefCell::new(Vec::new()) };
    static NEXT_HANDLER: Cell<u64> = const { Cell::new(1) };
    /// The app whose fresh Escape just ended a lock, while that Escape is
    /// held: its auto-repeats are the lock's too.
    static ESCAPE_HELD: Cell<Option<u64>> = const { Cell::new(None) };
    /// While an event is handled that the event thread has judged already
    /// (#3893): whether it is the Escape that ended a lock. The lock's end
    /// itself was told before it, and one held now is newer than the event.
    static JUDGED: Cell<Option<bool>> = const { Cell::new(None) };
    /// The `RenderSurface` of the request a host is being asked, which its
    /// trait does not say.
    static ASKING: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The event about to be handled was judged by the event thread: `Some(true)`
/// for the Escape that ended a lock. Answers what was so before.
#[cfg(feature = "windowing")]
pub(crate) fn set_judged(judged: Option<bool>) -> Option<bool> {
    JUDGED.with(|j| j.replace(judged))
}

/// For a host inside [`PointerLockHost::lock`]: the surface that asks.
#[cfg(feature = "windowing")]
pub(crate) fn asking_surface() -> Option<usize> {
    ASKING.with(Cell::get)
}

/// The event thread locked the pointer to `RenderSurface` `surface`, shown by
/// `element`: the host has nothing left to do.
#[cfg(feature = "windowing")]
pub(crate) fn adopt(element: NodeHandle, surface: usize, mode: PointerLockMode) {
    HELD.with(|h| {
        *h.borrow_mut() = Some(Held {
            doc: rinch_core::doc_identity(element.doc_key()),
            target: PointerLockTarget::Element(element),
            surface: Some(surface),
        })
    });
    set_mode(Some(mode));
}

/// Install (or, with `None`, remove) this thread's [`PointerLockHost`].
///
/// A lock held through the old host is released through it first: the new
/// one knows nothing of it.
pub fn set_pointer_lock_host(host: Option<Box<dyn PointerLockHost>>) {
    set_pointer_lock_host_for(None, host);
}

/// Install (or remove) the host of one desktop window (#2416): `None` the
/// thread's, `Some(doc)` the window whose document is `doc`. A lock held
/// through the old host is released through it first.
pub(crate) fn set_pointer_lock_host_for(
    window: Option<u64>,
    host: Option<Box<dyn PointerLockHost>>,
) {
    let held_here = HELD
        .with(|h| h.borrow().as_ref().map(|held| held.doc))
        .is_some_and(|doc| host_key(doc) == window);
    if held_here {
        release();
    }
    HOST.with(|h| {
        let mut hosts = h.borrow_mut();
        hosts.retain(|(w, _)| *w != window);
        if let Some(host) = host {
            hosts.push((window, host));
        }
    });
}

/// The host a lock asked by document `doc`'s code goes through: that
/// document's window's, when it has one of its own, else the thread's.
fn host_key(doc: Option<u64>) -> Option<u64> {
    HOST.with(|h| doc.filter(|&d| h.borrow().iter().any(|(w, _)| *w == Some(d))))
}

/// Run `f` on the host for document `doc`'s code ([`host_key`]), out of its
/// cell so the host may call back into this module.
fn with_host<R>(doc: Option<u64>, f: impl FnOnce(&mut dyn PointerLockHost) -> R) -> Option<R> {
    let key = host_key(doc);
    let (window, mut host) = HOST.with(|h| {
        let mut hosts = h.borrow_mut();
        let i = hosts.iter().position(|(w, _)| *w == key)?;
        Some(hosts.remove(i))
    })?;
    let out = f(&mut *host);
    HOST.with(|h| {
        let mut hosts = h.borrow_mut();
        // A host installed while this one ran (from inside it) wins.
        if !hosts.iter().any(|(w, _)| *w == window) {
            hosts.push((window, host));
        }
    });
    Some(out)
}

fn set_mode(mode: Option<PointerLockMode>) {
    MODE.with(|m| m.set(mode));
    if let Some(signal) = MODE_SIGNAL.with(Cell::get) {
        signal.set_if_changed(mode);
    }
}

/// Lock the pointer to the window: hide it, keep it from leaving, and deliver
/// the mouse's motion as deltas ([`on_pointer_motion`]).
///
/// - **Desktop**: asks winit for `CursorGrabMode::Locked`, and for `Confined`
///   where that is refused (X11), and hides the cursor. The answer is
///   immediate: after `Ok`, [`pointer_lock`] already says which was granted.
///   While the lock lasts the document's pointer position does not move —
///   hover stays where it was, and a press lands where the pointer was when
///   the lock began.
/// - **Web**: calls `requestPointerLock` on the page's root element. The
///   browser grants it only during a user gesture (a click or key handler;
///   Firefox also asks for an engagement gesture on some pages) and answers
///   later: after `Ok`, [`pointer_lock`] turns `Some` when the browser has
///   locked, and stays `None` if it refused.
/// - **Android, WASI, native embed** without a [`PointerLockHost`]:
///   [`PointerLockError::Unsupported`].
///
/// The lock ends on [`exit_pointer_lock`], when the window loses focus, and
/// on Escape (see the `module docs`). A second request moves the lock to
/// the new target.
pub fn request_pointer_lock() -> Result<(), PointerLockError> {
    request(PointerLockTarget::Window, None)
}

/// Lock the pointer as [`request_pointer_lock`] does, held by `element`: the
/// lock ends when the element leaves the document (unmounted, removed), as
/// well as on everything that ends a window's lock. In the browser the
/// element itself is locked (`element.requestPointerLock()`), so its own
/// pointer listeners keep hearing the motion; on the desktop the whole window
/// is grabbed either way.
pub fn request_pointer_lock_on(element: &NodeHandle) -> Result<(), PointerLockError> {
    request(PointerLockTarget::Element(element.clone()), None)
}

/// The shared request: `surface` is the `RenderSurface` asking, if one is.
pub(crate) fn request(
    target: PointerLockTarget,
    surface: Option<usize>,
) -> Result<(), PointerLockError> {
    if let PointerLockTarget::Element(element) = &target
        && !element.is_connected()
    {
        return Err(PointerLockError::NotConnected);
    }
    let doc = match &target {
        PointerLockTarget::Element(element) => rinch_core::doc_identity(element.doc_key()),
        _ => rinch_core::current_dispatching_doc(),
    };
    // A lock held through another window's host ends there first: the lock
    // moves to this window.
    let held_elsewhere = HELD
        .with(|h| h.borrow().as_ref().map(|held| held.doc))
        .is_some_and(|held| host_key(held) != host_key(doc));
    if held_elsewhere {
        release();
    }
    let before = ASKING.with(|a| a.replace(surface));
    let answer = with_host(doc, |host| host.lock(&target));
    ASKING.with(|a| a.set(before));
    let granted = answer.ok_or(PointerLockError::Unsupported)??;
    HELD.with(|h| {
        *h.borrow_mut() = Some(Held {
            target,
            surface,
            doc,
        })
    });
    if let Some(mode) = granted {
        set_mode(Some(mode));
    }
    Ok(())
}

/// Release the pointer lock, if one is held or pending: the cursor shows
/// again and is free to leave the window. Nothing happens without one.
pub fn exit_pointer_lock() {
    release();
}

/// Release the lock through the host. Answers whether one was held or
/// pending.
pub(crate) fn release() -> bool {
    let Some(held) = HELD.with(|h| h.borrow_mut().take()) else {
        return false;
    };
    with_host(held.doc, |host| host.unlock());
    set_mode(None);
    true
}

/// What the pointer lock is: `Some(mode)` while it is held, `None` otherwise
/// (and while a browser's answer is pending). Reactive: a `{|| …}`, a memo or
/// an effect that reads it runs again when the lock is granted or lost, which
/// is how an app hears that Escape or a focus loss ended it.
pub fn pointer_lock() -> Option<PointerLockMode> {
    let signal = match MODE_SIGNAL.with(Cell::get) {
        Some(signal) => signal,
        None => {
            let signal = rinch_core::unowned(|| Signal::new(MODE.with(Cell::get)));
            MODE_SIGNAL.with(|s| s.set(Some(signal)));
            signal
        }
    };
    signal.get()
}

/// For a [`PointerLockHost`] whose platform granted or ended a lock on its
/// own: the browser's `pointerlockchange` (a granted request, Escape, a tab
/// switch), or an embed host's window losing its grab. `None` ends the lock
/// without asking the host to unlock; `Some` marks a requested lock granted.
///
/// A grant with no request on record changes nothing and answers `false`:
/// the request was withdrawn ([`exit_pointer_lock`] before the platform
/// answered) or never made here, and the host should give that grab back.
pub fn pointer_lock_changed(mode: Option<PointerLockMode>) -> bool {
    let known = lock_changed(mode);
    // The page's raw surfaces hear it between the events around it (#3893).
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    crate::raw_input::web::sync();
    known
}

fn lock_changed(mode: Option<PointerLockMode>) -> bool {
    match mode {
        None => {
            HELD.with(|h| h.borrow_mut().take());
            set_mode(None);
            true
        }
        Some(mode) => {
            if HELD.with(|h| h.borrow().is_none()) {
                return false;
            }
            set_mode(Some(mode));
            true
        }
    }
}

/// Whether the lock on record is `doc_key`'s app's to end (or nobody's in
/// particular). `false` without one.
fn held_for(doc_key: u64) -> bool {
    HELD.with(|h| {
        h.borrow()
            .as_ref()
            .is_some_and(|held| held.doc.is_none_or(|d| d == doc_key))
    })
}

/// The granted lock of app `doc_key`'s window: `None` without one, else the
/// `RenderSurface` that holds it, if one does.
#[cfg_attr(
    not(any(feature = "windowing", feature = "android", feature = "embed")),
    allow(dead_code)
)]
pub(crate) fn lock_for(doc_key: u64) -> Option<Option<usize>> {
    (is_locked() && held_for(doc_key)).then(locked_surface)
}

/// The `RenderSurface` that holds the granted lock, if one does.
pub(crate) fn locked_surface() -> Option<usize> {
    is_locked()
        .then(|| HELD.with(|h| h.borrow().as_ref().and_then(|held| held.surface)))
        .flatten()
}

/// App `doc_key`'s window lost focus: a lock it asked for ends.
#[cfg_attr(
    not(any(feature = "windowing", feature = "android", feature = "embed")),
    allow(dead_code)
)]
pub(crate) fn window_blurred(doc_key: u64) {
    if ESCAPE_HELD.with(Cell::get) == Some(doc_key) {
        ESCAPE_HELD.with(|e| e.set(None));
    }
    if JUDGED.with(Cell::get).is_none() && held_for(doc_key) {
        release();
    }
}

/// Whether a lock is held (granted, not pending). Not reactive: for the shell.
// Unused in a build with no runtime to read it.
#[cfg_attr(
    not(any(feature = "windowing", feature = "android", feature = "embed")),
    allow(dead_code)
)]
pub(crate) fn is_locked() -> bool {
    MODE.with(Cell::get).is_some()
}

/// Whether a lock is granted through window `window`'s host (`None` the
/// thread's, `Some(doc)` a desktop window of its own, #2416): what decides
/// which desktop window's pointer the lock holds.
#[cfg_attr(not(feature = "windowing"), allow(dead_code))]
pub(crate) fn is_locked_in(window: Option<u64>) -> bool {
    is_locked()
        && HELD
            .with(|h| h.borrow().as_ref().map(|held| held.doc))
            .is_some_and(|doc| host_key(doc) == window)
}

/// Whether raw motion has anywhere to go: a lock is held, or an
/// [`on_pointer_motion`] handler is registered. The desktop shell skips the
/// device's motion events otherwise.
#[cfg_attr(not(feature = "windowing"), allow(dead_code))]
pub(crate) fn wants_motion() -> bool {
    is_locked() || HANDLERS.with(|h| !h.borrow().is_empty())
}

/// An Escape was pressed in app `doc_key`: a granted lock it asked for ends,
/// and the key is consumed (the answer is `true`), as a browser consumes the
/// Escape that exits its pointer lock. So are that Escape's auto-repeats
/// (`fresh == false`: a repeat, or a press the backend cannot tell from one)
/// until it is released ([`escape_released`]), the window loses focus, or a
/// press the backend calls fresh comes. Without a lock the key goes on as usual.
#[cfg_attr(
    not(any(feature = "windowing", feature = "android", feature = "embed")),
    allow(dead_code)
)]
pub(crate) fn escape(doc_key: u64, fresh: bool) -> bool {
    let held_escape = ESCAPE_HELD.with(Cell::get) == Some(doc_key);
    if held_escape && !fresh {
        return true;
    }
    if held_escape {
        ESCAPE_HELD.with(|e| e.set(None));
    }
    let ends = JUDGED
        .with(Cell::get)
        .unwrap_or_else(|| is_locked() && held_for(doc_key) && release());
    if ends {
        ESCAPE_HELD.with(|e| e.set(Some(doc_key)));
        return true;
    }
    false
}

/// App `doc_key`'s Escape was released: its next press is the app's.
#[cfg_attr(
    not(any(feature = "windowing", feature = "android", feature = "embed")),
    allow(dead_code)
)]
pub(crate) fn escape_released(doc_key: u64) {
    if ESCAPE_HELD.with(Cell::get) == Some(doc_key) {
        ESCAPE_HELD.with(|e| e.set(None));
    }
}

/// End a lock whose element left the document. Called on every event the
/// app handles (`AboutToWait` included), so a lock does not outlive its
/// element by more than one turn of the event loop.
#[cfg_attr(
    not(any(feature = "windowing", feature = "android", feature = "embed")),
    allow(dead_code)
)]
pub(crate) fn prune() {
    let element = HELD.with(|h| match h.borrow().as_ref() {
        Some(Held {
            target: PointerLockTarget::Element(element),
            ..
        }) => Some(element.clone()),
        _ => None,
    });
    if element.is_some_and(|e| !e.is_connected()) {
        release();
    }
}

/// `RenderSurface` `id` unmounted: a lock it holds ends with it.
pub(crate) fn surface_gone(id: usize) {
    let holds = HELD.with(|h| {
        h.borrow()
            .as_ref()
            .is_some_and(|held| held.surface == Some(id))
    });
    if holds {
        release();
    }
}

/// The element `RenderSurface` `id`'s lock (granted or pending) is held by,
/// if it holds one on an element.
pub(crate) fn held_element(id: usize) -> Option<NodeHandle> {
    HELD.with(|h| match h.borrow().as_ref() {
        Some(Held {
            target: PointerLockTarget::Element(element),
            surface: Some(s),
            ..
        }) if *s == id => Some(element.clone()),
        _ => None,
    })
}

/// The last clone of `RenderSurface` `id`'s handle dropped: a lock it holds
/// ends (#2219). Safe while the thread's storage is being torn down, where it
/// does nothing.
pub(crate) fn surface_dropped(id: usize) {
    let holds = HELD
        .try_with(|h| {
            h.try_borrow()
                .is_ok_and(|held| held.as_ref().is_some_and(|held| held.surface == Some(id)))
        })
        .unwrap_or(false);
    let alive = HOST.try_with(|_| ()).is_ok()
        && MODE.try_with(|_| ()).is_ok()
        && MODE_SIGNAL.try_with(|_| ()).is_ok();
    if holds && alive {
        release();
    }
}

/// Whether `RenderSurface` `id` holds the lock (granted or pending).
pub(crate) fn held_by_surface(id: usize) -> bool {
    HELD.with(|h| {
        h.borrow()
            .as_ref()
            .is_some_and(|held| held.surface == Some(id))
    })
}

#[cfg(test)]
pub(crate) mod test_host;
#[cfg(test)]
mod tests;

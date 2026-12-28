//! A GPU surface's raw input: one ordered stream of keys, buttons, wheel,
//! pointer motion, focus and pointer-lock changes, delivered to a `Send`
//! handler before the interface's own dispatch (#3893, stage E1 of
//! `docs/design/interface-threads.md`).
//!
//! An ordinary [`SurfaceEvent`](crate::render_surface::SurfaceEvent) handler
//! is the interface's: it runs where the document does, hears pointer moves
//! once a frame, and learns of a lost focus after the events around it. A
//! game wants the opposite, and asks for it with
//! [`RenderSurfaceHandle::set_raw_input_handler`]:
//!
//! ```ignore
//! let (tx, rx) = std::sync::mpsc::channel();
//! let control = surface.set_raw_input_handler(RawInputOptions::default(), move |input| {
//!     // Plain data, in the order it happened. Pass it on; do not block.
//!     let _ = tx.send(input.clone());
//! });
//! // From any thread:
//! control.request_lock();
//! ```
//!
//! **One stream, one order.** [`RawInput::KeyboardLost`] and
//! [`RawInput::LockLost`] arrive between the events they separate, and rinch
//! first sends the releases of what the surface held (keys for the keyboard,
//! buttons for the lock), so a handler never has a stuck key.
//!
//! **The pieces.** `route` holds the router: which surface each event is for,
//! from plain data the interface publishes (`Facts`, and on the desktop the
//! `map` of what is where). It knows no document, signal or thread-local, so
//! it runs on the event thread where the interface has one of its own. `state` holds the handler's
//! slot, which is `Send`. The hosts feed it: `app/raw_host.rs` with the
//! desktop shell's `rinch_runtime/raw_events.rs`, and `web.rs` in the browser.

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) mod feed;
#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
pub(crate) mod map;
#[cfg_attr(not(raw_host), allow(dead_code))]
pub(crate) mod route;
#[cfg_attr(not(raw_host), allow(dead_code))]
pub(crate) mod state;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[doc(hidden)]
pub mod web;

use std::sync::Arc;

use crate::render_surface::{RenderSurfaceHandle, SurfaceMouseButton, SurfacePointer};
pub(crate) use state::in_use;
use state::{LockWish, RawSlot};

/// What a raw input handler asks for; see
/// [`RenderSurfaceHandle::set_raw_input_handler`]. The default is
/// [`RawKeys::Shared`] with `focus_on_press` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawInputOptions {
    /// Which keys the handler hears, and whether the interface acts on them
    /// too.
    pub keys: RawKeys,
    /// A press on the surface gives it the keyboard at once, before the press
    /// itself is delivered. When off, the interface's own focus rules decide,
    /// after it has handled the press.
    pub focus_on_press: bool,
}

impl Default for RawInputOptions {
    fn default() -> Self {
        Self {
            keys: RawKeys::Shared,
            focus_on_press: true,
        }
    }
}

/// Which keys a raw input handler hears while its surface has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RawKeys {
    /// None: no [`RawInput::Key`], `KeyboardGained` or `KeyboardLost`. Keys
    /// and focus changes go to the surface's ordinary event handler, as
    /// without a raw handler.
    None,
    /// Every key, and the interface acts on it as well: menu shortcuts, the
    /// surface's `set_key_handler`, the app-wide key listeners.
    #[default]
    Shared,
    /// Every key, and the interface does not act on them: no menu shortcut,
    /// no key listener, no default action, for the press, its repeats and its
    /// release. The Escape that ends a pointer lock is still the lock's.
    Exclusive,
}

/// A button of a pointer, as [`RawInput::Button`] reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RawButton {
    /// The primary button, or a pen's tip.
    Left,
    /// The secondary button, or a pen's barrel button.
    Right,
    /// The wheel button.
    Middle,
    /// The fourth button, "back" on most mice.
    Back,
    /// The fifth button, "forward" on most mice.
    Forward,
    /// Any other, by the platform's number.
    Other(u16),
}

impl From<SurfaceMouseButton> for RawButton {
    fn from(button: SurfaceMouseButton) -> Self {
        match button {
            SurfaceMouseButton::Left => RawButton::Left,
            SurfaceMouseButton::Right => RawButton::Right,
            SurfaceMouseButton::Middle => RawButton::Middle,
        }
    }
}

/// The modifier keys down when an event happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RawModifiers {
    /// Shift.
    pub shift: bool,
    /// Control, on every platform (never the Command key).
    pub ctrl: bool,
    /// Alt, or Option.
    pub alt: bool,
    /// The Windows, Command or Super key.
    pub meta: bool,
}

/// Where a finger is in its touch: see [`RawInput::Touch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawTouchPhase {
    /// It came down, on the surface.
    Started,
    /// It moved, wherever it is now.
    Moved,
    /// It was lifted.
    Ended,
    /// The system took it away, or the window lost the focus: undo rather
    /// than commit.
    Cancelled,
}

/// One raw input event. Every value is plain data, so an event can be sent
/// to any thread.
///
/// Positions (`at`) are in logical pixels from the surface's top-left corner,
/// in the surface's own space (a `transform` above it is undone). While the
/// surface holds a press they can lie outside it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RawInput {
    /// The mouse or a pen is at `at`. Every move the platform reported, not
    /// one a frame. None while the pointer is locked.
    #[non_exhaustive]
    PointerMoved {
        /// Where it is.
        at: (f32, f32),
        /// Which pointer, and a pen's pressure.
        pointer: SurfacePointer,
    },
    /// The mouse moved by `delta` while this surface holds the pointer lock:
    /// the device's own motion where the platform has it, unaccelerated and
    /// not stopped by the window's edge. Positive is right and down.
    #[non_exhaustive]
    Motion {
        /// The motion, in the platform's units.
        delta: (f64, f64),
    },
    /// A button went down or up. From a press to its release the pointer is
    /// the surface's wherever it goes.
    #[non_exhaustive]
    Button {
        /// Which button.
        button: RawButton,
        /// Down, or up.
        pressed: bool,
        /// Where the pointer was. Under a pointer lock, where the lock found
        /// it.
        at: (f32, f32),
        /// Which pointer.
        pointer: SurfacePointer,
        /// The modifier keys down.
        modifiers: RawModifiers,
    },
    /// The wheel turned, or two fingers scrolled, over the surface.
    #[non_exhaustive]
    Wheel {
        /// How far, in logical pixels, with the DOM's signs on every
        /// platform: positive `y` is the wheel turned towards the user.
        /// (`SurfaceEvent::MouseWheel` has winit's opposite sign on the
        /// desktop.)
        delta: (f32, f32),
        /// Where the pointer was.
        at: (f32, f32),
        /// The modifier keys down. A browser reports a trackpad pinch as a
        /// wheel with `ctrl`.
        modifiers: RawModifiers,
    },
    /// A finger on a touch screen. Fingers make no pointer or button events.
    #[non_exhaustive]
    Touch {
        /// Which finger: stable from `Started` to `Ended` or `Cancelled`.
        id: u64,
        /// Where it is in its touch.
        phase: RawTouchPhase,
        /// Where it is.
        at: (f32, f32),
        /// How hard it presses, `0.0..=1.0`; `0.5` where the screen cannot
        /// tell, `0.0` once lifted.
        pressure: f32,
    },
    /// A key went down, repeated or came up while the surface has the
    /// keyboard.
    #[non_exhaustive]
    Key {
        /// The physical key, as a browser spells `KeyboardEvent.code`
        /// (`"KeyW"`): what a game binds.
        code: String,
        /// What the key means in the user's layout, as a browser spells
        /// `KeyboardEvent.key` (`"w"`, `"ArrowLeft"`).
        key: String,
        /// The text the press types, if any. Composed text (an input method)
        /// goes to the interface only.
        text: Option<String>,
        /// The press is the platform's auto-repeat of a held key.
        repeat: bool,
        /// Down, or up.
        pressed: bool,
        /// The modifier keys down.
        modifiers: RawModifiers,
    },
    /// The surface has the keyboard.
    KeyboardGained,
    /// The surface no longer has the keyboard: a press elsewhere, the focus
    /// moved, or the window lost the focus. The keys it held were released
    /// just before.
    KeyboardLost,
    /// The surface holds the pointer lock.
    LockGained,
    /// The surface's pointer lock ended: Escape, the window's focus loss, or
    /// a release. The buttons it held were released just before.
    LockLost,
    /// The mouse or pen is over the surface.
    Entered,
    /// The mouse or pen is no longer over the surface.
    Left,
    /// The surface's size, first and at every change.
    #[non_exhaustive]
    Resized {
        /// Width in physical pixels.
        width: u32,
        /// Height in physical pixels.
        height: u32,
        /// Physical pixels to a logical one: what the other events' positions
        /// are multiplied by to be in this size's pixels.
        scale: f64,
    },
}

/// What the app keeps of its raw input handler: it asks for the pointer lock
/// and takes the handler off, from any thread. Clones are the same control.
/// Dropping it changes nothing: the handler stays.
#[derive(Clone)]
pub struct RawInputControl {
    slot: Arc<RawSlot>,
}

impl std::fmt::Debug for RawInputControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawInputControl")
            .field("surface", &self.slot.surface)
            .field("removed", &self.slot.is_removed())
            .finish()
    }
}

impl RawInputControl {
    /// Lock the pointer to the surface: the cursor is hidden and held, and
    /// the mouse arrives as [`RawInput::Motion`]. Returns at once; the answer
    /// is [`RawInput::LockGained`]. A refusal is logged and sends nothing (the
    /// window is not focused, or the platform has no lock).
    ///
    /// In a browser the page may lock only during a user gesture, so call it
    /// from the handler, on a button or key press.
    pub fn request_lock(&self) {
        self.slot.wish(LockWish::Request);
    }

    /// Give the pointer back, if this surface holds the lock. The answer is
    /// [`RawInput::LockLost`].
    pub fn release_lock(&self) {
        self.slot.wish(LockWish::Release);
    }

    /// Take the handler off. It is not called again once this returns, unless
    /// it is running on another thread now. The surface's ordinary event
    /// handler hears its events again from the next press or key.
    pub fn remove(&self) {
        self.slot.remove();
    }
}

impl RenderSurfaceHandle {
    /// Deliver this surface's raw input to `handler`: keys, buttons, wheel,
    /// every pointer move, touches, focus and pointer-lock changes, in one
    /// ordered stream, before the interface acts on them.
    ///
    /// - The handler returns nothing and must not block: one that takes over
    ///   4 ms is logged, once. It runs on the thread that hears the window's
    ///   events: the interface's own, or the process's main thread with
    ///   `run_on_interface_thread`. So it must be `Send`; hand the events
    ///   to the game through a channel or an atomic.
    /// - What the raw stream carries the surface's ordinary
    ///   [`set_event_handler`](Self::set_event_handler) handler no longer
    ///   hears. The interface itself still sees the events (hover, focus,
    ///   menu shortcuts), but for [`RawKeys::Exclusive`] keys. A trackpad
    ///   pinch still arrives as `SurfaceEvent::Pinch` on the desktop.
    /// - The surface must be shown by a
    ///   [`RenderSurface`](crate::render_surface::RenderSurface) component. One
    ///   only bound to an element (`bind_element`) keeps its ordinary events.
    ///   The handler outlives an unmount and hears the surface again when it
    ///   is shown again.
    /// - A second call replaces the handler; the first one's control then
    ///   does nothing.
    pub fn set_raw_input_handler(
        &self,
        options: RawInputOptions,
        handler: impl FnMut(&RawInput) + Send + 'static,
    ) -> RawInputControl {
        let slot = Arc::new(RawSlot::new(self.id(), options, Box::new(handler)));
        let old = self.raw.replace(Some(slot.clone()));
        if let Some(old) = old {
            old.detach();
        }
        state::set_in_use();
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        web::handler_installed();
        // The first events it hears (`Resized`, `KeyboardGained`) wait for no
        // input of the user's.
        slot.wake();
        RawInputControl { slot }
    }
}

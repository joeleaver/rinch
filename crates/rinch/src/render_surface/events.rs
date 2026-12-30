//! The events a surface receives: [`SurfaceEvent`], pointers, pinch tracking
//! and key data.

// ── SurfaceEvent ─────────────────────────────────────────────────────────────

/// Events dispatched to a render surface's event handler.
///
/// Coordinates are in logical pixels relative to the surface's top-left corner.
///
/// **A press keeps the pointer.** From a press on the surface until the
/// release of the button that started it, that pointer's moves and that
/// release go to the surface, wherever it is (coordinates then fall outside
/// `0..width`, `0..height`), and the surface hears no `MouseLeave` /
/// `MouseEnter` until then. A press of another button on it meanwhile (a
/// chord) is the surface's too, with its own release, and ends nothing; on
/// the web a chord is not reported. That is the browser's
/// pointer capture, which the web backend takes on every press. The desktop
/// runtime routes the surface's events the same way, but the document's DOM
/// hover (`:hover`, `onmouseenter`/`onmouseleave`) and the cursor still
/// follow the element under the pointer meanwhile.
///
/// **Every press ends once,** with its release or without, and a surface hears
/// no release of a press it did not hear: not one that started elsewhere,
/// even while the surface has the keyboard, nor another finger's.
///
/// A press whose release never arrives ends without one: the surface hears
/// one `PointerCancel` for the pointer (with pointer events) or a `MouseUp`
/// for each button it held, where that pointer was last (without). On desktop
/// that happens when the window loses focus, when the same pointer presses the
/// left button again (or another button it holds), when the surface moves to
/// another place in the document, and on a platform `PointerCancel`; on the
/// web, on the browser's `pointercancel` and when the surface's canvas is
/// renewed after its WebGPU device is lost for good. A surface that unmounts
/// just stops holding it. The exception is a canvas an app takes out of the
/// page during a press while its surface stays mounted: the browser sends it no
/// release, and the press ends only when that pointer presses the surface again.
///
/// **Pointer events are opt-in.** A surface that calls
/// [`RenderSurfaceHandle::set_pointer_events`](super::RenderSurfaceHandle::set_pointer_events)
/// hears presses, moves and
/// releases as [`PointerDown`](Self::PointerDown) /
/// [`PointerMove`](Self::PointerMove) / [`PointerUp`](Self::PointerUp) /
/// [`PointerCancel`](Self::PointerCancel), which say which device and how
/// hard ([`SurfacePointer`]), **instead of** `MouseDown` / `MouseMove` /
/// `MouseUp`, plus [`Pinch`](Self::Pinch). Every other surface hears exactly
/// what it always did, whatever the device.
#[derive(Debug, Clone)]
pub enum SurfaceEvent {
    /// Mouse button pressed inside the surface.
    MouseDown {
        x: f32,
        y: f32,
        button: SurfaceMouseButton,
    },
    /// Mouse moved over the surface.
    MouseMove { x: f32, y: f32 },
    /// Mouse button released, after its [`MouseDown`](Self::MouseDown) here.
    MouseUp {
        x: f32,
        y: f32,
        button: SurfaceMouseButton,
    },
    /// Mouse wheel scrolled over the surface.
    MouseWheel {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
    },
    /// Key pressed while the surface is focused.
    KeyDown(SurfaceKeyData),
    /// Key released while the surface is focused.
    KeyUp(SurfaceKeyData),
    /// Text input while the surface is focused.
    TextInput(String),
    /// Mouse cursor entered the surface bounds.
    MouseEnter { x: f32, y: f32 },
    /// Mouse cursor left the surface bounds.
    MouseLeave,
    /// The surface gained keyboard focus.
    FocusGained,
    /// The surface lost keyboard focus.
    FocusLost,

    // ── Drag-and-drop events ─────────────────────────────────────────
    // Fired when a DOM drag (from a `draggable="true"` element) interacts
    // with this surface. Access the dragged data via your `DragContext<T>`.
    /// A drag entered the surface bounds.
    DragEnter { x: f32, y: f32 },
    /// A drag is moving over the surface (fires every mouse move).
    DragOver { x: f32, y: f32 },
    /// A drag left the surface bounds.
    DragLeave,
    /// A drag was dropped on the surface.
    Drop { x: f32, y: f32 },

    // ── Pointer events (opt-in: `RenderSurfaceHandle::set_pointer_events`) ──
    /// A mouse button, pen tip or finger went down on the surface.
    PointerDown {
        x: f32,
        y: f32,
        /// The button; a pen tip or a finger is `Left`, a pen's barrel
        /// button `Right`.
        button: SurfaceMouseButton,
        pointer: SurfacePointer,
    },
    /// A pointer moved over the surface, or anywhere while it holds a press
    /// that started on it (see the capture note above). Also sent when only
    /// the pressure changed.
    PointerMove {
        x: f32,
        y: f32,
        pointer: SurfacePointer,
    },
    /// A press that started on the surface ended.
    PointerUp {
        x: f32,
        y: f32,
        button: SurfaceMouseButton,
        pointer: SurfacePointer,
    },
    /// The platform took a pressed pointer away (a touch the system
    /// cancelled, a palm rejected): end what the press was doing, as if it
    /// had not happened if that is possible. No `PointerUp` follows.
    PointerCancel { pointer: SurfacePointer },
    /// A zoom gesture, about `(x, y)`: two touches spreading or closing, a
    /// trackpad pinch, or Ctrl+wheel (what a browser turns a trackpad pinch
    /// into). `scale` multiplies the zoom: above 1 is in, below 1 is out, one
    /// event's factor relative to the last. A two-touch pinch still sends
    /// each touch's `PointerMove`; an app that pinches ignores them while
    /// two touches are down.
    Pinch { x: f32, y: f32, scale: f32 },
    /// Raw relative pointer motion while this surface holds the pointer lock
    /// ([`RenderSurfaceHandle::request_pointer_lock`](super::RenderSurfaceHandle::request_pointer_lock)):
    /// one step of the
    /// mouse's motion, unclamped at the window's or the screen's edge, in the
    /// platform's units — see [`on_pointer_motion`](crate::window::on_pointer_motion).
    /// Only the surface holding a granted lock hears it.
    PointerMotion { dx: f32, dy: f32 },
}

/// Mouse button identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceMouseButton {
    Left,
    Right,
    Middle,
}

#[cfg(any(feature = "windowing", feature = "android", feature = "embed"))]
impl SurfaceMouseButton {
    /// Convert from platform MouseButton.
    pub fn from_platform(button: rinch_platform::MouseButton) -> Self {
        match button {
            rinch_platform::MouseButton::Left => Self::Left,
            rinch_platform::MouseButton::Right => Self::Right,
            rinch_platform::MouseButton::Middle => Self::Middle,
        }
    }
}

// ── Pointer events (opt-in) ──────────────────────────────────────────────────

/// What kind of device a pointer event came from — see
/// [`RenderSurfaceHandle::set_pointer_events`](super::RenderSurfaceHandle::set_pointer_events).
///
/// `#[non_exhaustive]`: a kind can be added without breaking an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SurfacePointerKind {
    /// A mouse, or a touchpad driving the cursor.
    Mouse,
    /// A pen or stylus tip (a tablet tool on desktop, `pointerType == "pen"`
    /// in the browser).
    Pen,
    /// A pen held the other way round (the eraser end), where the platform
    /// says so: a tablet tool of kind eraser on desktop, a pen whose
    /// `buttons` has the eraser bit (32) in the browser.
    Eraser,
    /// A finger on a touch screen.
    Touch,
    /// A pointer the platform did not describe.
    Unknown,
}

/// The pointer a [`SurfaceEvent::PointerDown`] / `PointerMove` / `PointerUp`
/// / `PointerCancel` came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacePointer {
    /// Which pointer: stable from its down to its up, unique among the
    /// pointers down at once (two fingers are two ids). Compare for equality
    /// only. On desktop (and Android and embed, where every pointer is the
    /// mouse) the mouse is `1`; in the browser it is the event's
    /// `pointerId`, whose value for a mouse differs between engines.
    pub id: u64,
    /// The device.
    pub kind: SurfacePointerKind,
    /// How hard it presses, `0.0..=1.0`. A device that cannot tell reports
    /// `0.5` while a button or contact is down and `0.0` otherwise, the
    /// Pointer Events rule (a mouse always, a touch screen without force
    /// sensing).
    pub pressure: f32,
    /// The pointer a single-pointer app follows: the mouse, the first finger
    /// down, a pen.
    pub primary: bool,
}

impl SurfacePointer {
    /// The mouse, with `pressure` per the Pointer Events rule for a button
    /// down (`0.5`) or up (`0.0`).
    pub const fn mouse(down: bool) -> Self {
        Self {
            id: 1,
            kind: SurfacePointerKind::Mouse,
            pressure: if down { 0.5 } else { 0.0 },
            primary: true,
        }
    }
}

/// Where a pointer is in its press, for
/// [`dispatch_surface_pointer`](super::dispatch_surface_pointer).
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerPhase {
    Down(SurfaceMouseButton),
    Move,
    Up(SurfaceMouseButton),
}

/// Two touches on one surface turned into a scale factor: the distance
/// between them now over the distance at the last report.
#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Debug, Default)]
pub(crate) struct PinchTracker {
    /// The touches down, `(pointer id, x, y)`, in the order they came down.
    touches: Vec<(u64, f32, f32)>,
    /// The distance between the first two at the last report (or when the
    /// second came down).
    last: Option<f32>,
}

#[cfg(any(
    feature = "windowing",
    feature = "android",
    feature = "embed",
    all(target_arch = "wasm32", target_os = "unknown")
))]
impl PinchTracker {
    fn spread(&self) -> Option<(f32, f32, f32)> {
        let [(_, ax, ay), (_, bx, by), ..] = self.touches[..] else {
            return None;
        };
        let d = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        Some(((ax + bx) / 2.0, (ay + by) / 2.0, d))
    }

    /// A touch came down at `(x, y)`.
    pub(crate) fn down(&mut self, id: u64, x: f32, y: f32) {
        self.touches.retain(|t| t.0 != id);
        self.touches.push((id, x, y));
        self.last = self.spread().map(|s| s.2);
    }

    /// A touch was lifted or cancelled.
    pub(crate) fn up(&mut self, id: u64) {
        self.touches.retain(|t| t.0 != id);
        self.last = self.spread().map(|s| s.2);
    }

    /// A touch moved: the pinch it makes, as `(centre x, centre y, scale)`,
    /// when the distance between the first two touches down changed. A third
    /// touch is in no pinch: moving it leaves that distance as it was (`last`
    /// is always the current spread between moves, which every `down`, `up`
    /// and `moved` keeps true), so it reports nothing without a check of its
    /// own.
    pub(crate) fn moved(&mut self, id: u64, x: f32, y: f32) -> Option<(f32, f32, f32)> {
        let i = self.touches.iter().position(|t| t.0 == id)?;
        self.touches[i] = (id, x, y);
        let (cx, cy, d) = self.spread()?;
        let last = self.last.replace(d)?;
        (last > 0.0 && d > 0.0 && d != last).then(|| (cx, cy, d / last))
    }
}

/// Keyboard event data for render surfaces.
#[derive(Debug, Clone)]
pub struct SurfaceKeyData {
    /// The logical key value, spelled like `KeyboardEvent.key` on both
    /// backends (e.g., "a", "Enter", "Backspace", and `" "` for the space bar).
    pub key: String,
    /// The physical key code, spelled like `KeyboardEvent.code` on both
    /// backends (e.g., "KeyA", "Comma", "NumpadEnter", "Space"), and the same
    /// on a press and its release: track held keys by it. `""` for text no key
    /// typed and for a key the platform cannot identify.
    pub code: String,
    /// Whether Ctrl/Cmd is pressed.
    pub ctrl: bool,
    /// Whether Shift is pressed.
    pub shift: bool,
    /// Whether Alt is pressed.
    pub alt: bool,
    /// Whether Meta/Super is pressed.
    pub meta: bool,
}

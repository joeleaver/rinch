//! Pointer-drag state: a render surface holding a press, a pending or
//! active DOM drag, and an OS file drag over the window.

use super::*;

/// A press a render surface heard and is owed the end of — see
/// [`RinchApp::surface_captures`] and [`RinchApp::surface_chords`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SurfaceCapture {
    /// The pointer (`SurfacePointer::id`).
    pub pointer: u64,
    /// The pointer as its press reported it (device kind, primary), for the
    /// `PointerCancel` that ends it without a release.
    pub device: crate::render_surface::SurfacePointer,
    /// The button pressed: only its release ends it (#1087).
    pub button: MouseButton,
    /// The surface's id.
    pub surface: usize,
    /// The surface's DOM node, for local coordinates.
    pub node: u64,
    /// Where the pointer was last, in the window.
    pub at: (f32, f32),
}

impl SurfaceCapture {
    /// The pointer as it is once the press is over.
    pub(super) fn lifted(&self) -> crate::render_surface::SurfacePointer {
        crate::render_surface::SurfacePointer {
            pressure: 0.0,
            ..self.device
        }
    }
}

/// Pending drag: mousedown happened on a draggable element but the movement
/// threshold has not yet been crossed, or was with nothing left to drag.
///
/// It names no element: the page may be rebuilt before the drag starts, so
/// what is dragged is what is at `mousedown_pos` then
/// ([`RinchApp::start_dom_drag`]).
pub(crate) struct PendingDrag {
    /// Mouse position at mousedown, in **logical** (CSS) pixels — the space
    /// every `PlatformEvent` pointer coordinate arrives in (#299).
    pub mousedown_pos: (f32, f32),
    /// A finger's press: its focus is settled as it lifts (`click_target.rs`).
    pub focus_waits: bool,
    /// Cleared once the pointer moved far enough and nothing draggable was at
    /// `mousedown_pos`: the press is then a click's alone, as in Chrome.
    pub may_drag: bool,
    /// The press's click ran with it, and its release makes none: a press on
    /// no draggable, whose `onmousedown` rebuilt what it was on (#3994).
    pub clicked: bool,
}

/// An OS file drag over the window (#1649), from its first
/// `FileHoverEnter`/`FileDragMoved` to its drop, its `FileHoverCancelled`, or
/// the first event that proves it is over without either
/// ([`RinchApp::end_file_drag`]).
#[cfg(feature = "windowing")]
pub(crate) struct FileDrag {
    /// The pointer, logical px.
    pub(crate) cursor: (f32, f32),
    /// Whether a hovered path is named like a picture
    /// ([`editor_file_drop::path_looks_like_an_image`]). The bytes cannot be read
    /// until the drop.
    pub(crate) picture: bool,
    /// Whether the hovered paths have been named (a `FileHoverEnter` per
    /// path). The shell reads a drag's `text/uri-list` asynchronously
    /// (`shell::os_file_drag`, #1962), so a drag hovers path-less until it
    /// arrives, and for good when it cannot be read: such a drag is claimed
    /// on the editor's say alone, and a drop of no picture inserts nothing.
    pub(crate) paths_known: bool,
    /// Set by a pointer move heard while the drag was live: the caret is
    /// hidden and the edge-band scroll stopped, but the shown position and
    /// the `data-onfiledragenter` target are kept for the drop. On X11 the
    /// release's crossing Enter reaches the window (as a move) before the
    /// drop does ([`RinchApp::suspend_file_drag`]). A hover after it starts
    /// a new drag.
    pub(crate) suspended: bool,
    /// The drop caret shown for it, while the pointer is over an editor that
    /// would take the drop.
    pub(crate) caret: Option<DropCaret>,
}

/// Where an OS file drag over an editor would land, as its drop caret shows
/// it (#1649).
#[cfg(feature = "windowing")]
pub(crate) struct DropCaret {
    pub(crate) container: u64,
    pub(crate) handle: crate::editor::EditorHandle,
    pub(crate) pos: rinch_editor_core::Pos,
    /// The document `pos` is a position in: a drop after it changed resolves
    /// its point again.
    pub(crate) doc: rinch_editor_core::Node,
}

/// Active drag: movement threshold was crossed, snapshot captured.
pub(crate) struct ActiveDrag {
    /// The draggable source element.
    pub node_id: u64,
    /// Captured painting of the source element's subtree (at origin).
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub snapshot: VelloPainter,
    /// The software renderer's ghost, a pixmap of the source element's
    /// subtree: `snapshot_bounds` out to whole pixels, within a surface's
    /// width and height of the grab point. Owed, not painted, where the GPU
    /// presents the window (#3065; `drag_ghost_software`).
    #[cfg(software_shell)]
    pub(crate) snapshot_software: drag_ghost_software::SoftwareSnapshot,
    /// Where the snapshot paints, in physical pixels around its origin,
    /// measured once when the drag starts
    /// (`rinch_dom::paint::paint_subtree_bounds`): the box, and whatever its
    /// subtree draws past it. A subtree that cannot be bounded (a `fixed` or
    /// `sticky` descendant) is drawn clipped to its box through its own
    /// transform (the bounding box of the box as drawn), and this is that
    /// box (#3065).
    #[cfg(damage_frames)]
    pub snapshot_bounds: peniko::kurbo::Rect,
    /// Offset within the element where the grab happened, relative to its
    /// top-left, in **logical** pixels: it is `mousedown_pos` minus the node's
    /// layout origin, and `mousedown_pos` is a logical pointer position (#299).
    /// The snapshot beside it is *not* logical — see [`Self::ghost_translate`].
    pub anchor: (f32, f32),
    /// Current cursor position, in **logical** pixels (#299).
    pub cursor: (f32, f32),
    /// Node ID of the current drop target (if hovering over one).
    pub over_target: Option<u64>,
}

#[cfg(any(
    feature = "gpu-renderer",
    feature = "android-gpu",
    feature = "embed",
    software_shell
))]
impl ActiveDrag {
    /// Where to put the ghost so the grabbed point stays under the pointer, in
    /// **device** pixels.
    ///
    /// The one place in the pointer path where the two spaces meet, and the
    /// reason it is a named function rather than two copies of an expression:
    /// `cursor` and `anchor` are both *logical* (#299), while `snapshot` was
    /// rasterised by `paint_subtree` at `scale` and is blitted into a
    /// *physical*-pixel framebuffer. Dropping the `* scale` puts the ghost at
    /// `1/scale` of the distance it should travel and `scale` times too close
    /// to the window origin — visible at 2x, invisible at 1x, and invisible to
    /// any test that recomputes the expression instead of calling this.
    pub(crate) fn ghost_translate(&self, scale: f64) -> (f64, f64) {
        (
            (self.cursor.0 - self.anchor.0) as f64 * scale,
            (self.cursor.1 - self.anchor.1) as f64 * scale,
        )
    }
}

/// Movement threshold in physical pixels before a drag activates.
pub(super) const DRAG_THRESHOLD: f32 = 5.0;

//! Which pointer the document's press gestures belong to.
//!
//! The desktop shell names the pointer of each event (the mouse, a pen, each
//! finger: `render_surface::set_current_pointer`). A left press takes the
//! document's gestures for its pointer: the element drag, the scrollbar and
//! range drags, the text, field and editor drag-selects, a click waiting for
//! its release and `:active`. Until that pointer is up, another one's move,
//! release or cancel neither drives, completes nor ends them; all it reaches
//! is the render surface it holds itself. A pointer-capture `Drag` follows the
//! press that armed it the same way, whichever button that was
//! (`rinch_core::drag_follows_pointer`).
//!
//! There is one set of gestures, not one per finger: another pointer's left
//! press still ends them ([`RinchApp::heal_missed_release`]) and takes over.
//!
//! An event with no pointer named (Android, an embed host, the debug server)
//! may be any pointer's, and so may a gesture whose press named none.

use super::*;

/// The pointer of the last left press while it is down, and where it is.
#[derive(Default)]
pub(crate) struct PressPointer {
    /// `None`: up, or not named by the shell.
    id: Option<u64>,
    /// Where that press, or its pointer's last move, was: `cursor_pos` is the
    /// last of *any* pointer's.
    at: Option<(f32, f32)>,
}

/// The pointer the event being handled names, if it names one.
fn event_pointer() -> Option<u64> {
    crate::render_surface::named_pointer().map(|p| p.id)
}

impl RinchApp {
    /// A press of `button` at `at`, before it is dispatched.
    pub(super) fn note_press_pointer(&mut self, button: MouseButton, at: (f32, f32)) {
        let id = event_pointer();
        rinch_core::note_press_pointer(id);
        if button == MouseButton::Left {
            self.press_pointer = PressPointer { id, at: Some(at) };
        }
    }

    /// A move to `at`: where the press's pointer is now, if it is its move.
    pub(super) fn note_press_pointer_move(&mut self, at: (f32, f32)) {
        if self.event_is_the_press_pointers() {
            self.press_pointer.at = Some(at);
        }
    }

    /// The pointer holding the press gestures, while it is down and the shell
    /// named it.
    #[cfg(feature = "windowing")]
    pub(crate) fn press_pointer_id(&self) -> Option<u64> {
        self.press_pointer.id
    }

    /// Where the pointer holding the press gestures is.
    pub(crate) fn press_pointer_pos(&self) -> Option<(f32, f32)> {
        self.press_pointer.at.or(self.cursor_pos)
    }

    /// Whether the event being handled comes from the pointer the press
    /// gestures belong to, as far as the shell tells pointers apart.
    pub(super) fn event_is_the_press_pointers(&self) -> bool {
        match (self.press_pointer.id, event_pointer()) {
            (Some(press), Some(event)) => press == event,
            _ => true,
        }
    }

    /// Whether the event being handled may drive or end the live
    /// pointer-capture `Drag`.
    pub(super) fn event_is_the_drag_pointers() -> bool {
        rinch_core::drag_follows_pointer(event_pointer())
    }

    /// The event's pointer is coming up, not dispatched yet. A `Drag` that
    /// what follows starts (a click's handler) is no longer that pointer's.
    pub(super) fn begin_release() {
        rinch_core::forget_press_pointer(event_pointer());
    }

    /// `button` of the event's pointer came up (or was cancelled), and that
    /// was handled.
    pub(super) fn forget_released_pointer(&mut self, button: MouseButton) {
        if button == MouseButton::Left && self.event_is_the_press_pointers() {
            self.press_pointer.id = None;
        }
    }

    /// Every press is over (a blur, a cancel that names no pointer).
    pub(super) fn forget_press_pointers(&mut self) {
        rinch_core::forget_press_pointer(None);
        self.press_pointer.id = None;
    }

    /// End what pointer `id`, named by this event, was holding: its render
    /// surface's press, and the document's gestures if they are that
    /// pointer's. Nothing is committed. Answers whether anything was ended.
    pub(super) fn end_press_of_pointer(&mut self, id: u64, vp_w: f32, vp_h: f32) -> bool {
        let mut ended = if self.event_is_the_press_pointers() {
            #[cfg(feature = "windowing")]
            crate::editor::end_drag(self.input_doc());
            self.release_press_gestures(vp_w, vp_h, Some(id))
        } else {
            self.release_surface_captures(Some(id))
        };
        if Self::event_is_the_drag_pointers() {
            ended |= rinch_core::heal_missed_release();
        }
        ended
    }

    /// The platform took pointer `id` away mid-press, and said which it was (a
    /// touch the system cancelled): [`Self::cancel_pointer_interaction`] for
    /// that pointer. A surface or a gesture of this document that another
    /// pointer holds, and a drag in another document, stay as they are.
    /// Answers whether anything was ended.
    pub(super) fn cancel_named_pointer(&mut self, id: u64, vp_w: f32, vp_h: f32) -> bool {
        Self::begin_release();
        let ended = self.end_press_of_pointer(id, vp_w, vp_h);
        if self.event_is_the_press_pointers()
            && let Some(doc) = &self.doc
        {
            // As on a release, no reason to redraw: `AboutToWait` batches it.
            doc.borrow_mut().update_active(None);
        }
        self.forget_released_pointer(MouseButton::Left);
        ended
    }

    /// A move of a pointer while another one's gesture has the document: only
    /// the render surface this pointer pressed, if any, hears it.
    pub(super) fn move_beside_a_gesture(&self, x: f32, y: f32) {
        let pointer = crate::render_surface::current_pointer(true);
        if let Some(capture) = self
            .surface_captures
            .iter()
            .find(|c| c.pointer == pointer.id)
            && let Some(doc) = &self.doc
        {
            self.move_captured_surface(doc, capture.surface, capture.node, (x, y));
        }
    }

    /// A move at `(x, y)` of the pointer that holds `surface`, in the
    /// surface's coordinates.
    pub(super) fn move_captured_surface(
        &self,
        doc: &Rc<RefCell<RinchDocument>>,
        surface: usize,
        node: u64,
        (x, y): (f32, f32),
    ) {
        let (local_x, local_y) = Self::surface_local_coords(&doc.borrow().tree, node, x, y);
        crate::render_surface::dispatch_surface_pointer(
            surface,
            crate::render_surface::PointerPhase::Move,
            local_x,
            local_y,
            crate::render_surface::current_pointer(true),
        );
    }
}

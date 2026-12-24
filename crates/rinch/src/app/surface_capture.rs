//! Render surfaces holding the pointer: healing a missed release, cancelling
//! and releasing captures, and a surface's pinch gesture.

use super::*;

impl RinchApp {
    /// End every gesture of this document that is waiting on a release which
    /// was probably missed — a primary press (proof), or the window losing
    /// focus (a trade-off; see the `WindowFocus` arm) (issues #381, #1028).
    ///
    /// The pointer-capture drag ends through `on_cancel`, never `on_end`
    /// ([`rinch_core::heal_missed_release`], scoped to this document, #139 —
    /// not the unscoped `Drag::cancel` a `PointerCancel` uses); the editor's
    /// drag-select is released; and the gestures `RinchApp` holds itself —
    /// a pending or active element drag, a scrollbar-thumb drag, a text
    /// selection drag — go through [`Self::release_press_gestures`], so a
    /// stranded element drag is cancelled (`data-ondragend`, no `data-ondrop`)
    /// rather than dropped by the next unrelated release. `:active` is not
    /// cleared: a press sets its own, but after a blur it stays where the
    /// stranded press put it until the next release (pre-existing). A render
    /// surface holding a press is told it was cancelled
    /// ([`Self::release_surface_captures`]) — for a press, only the pressing
    /// pointer's capture (`pressing`), since another finger's press proves
    /// nothing about this one; for a blur (`None`), every capture. Returns
    /// whether anything was ended.
    pub(super) fn heal_missed_release(
        &mut self,
        vp_w: f32,
        vp_h: f32,
        pressing: Option<u64>,
    ) -> bool {
        #[cfg(feature = "windowing")]
        crate::editor::end_drag(self.input_doc());
        let released = self.release_press_gestures(vp_w, vp_h, pressing);
        // Every build: `handle_event` calls this with or without `windowing`
        // (embed, Android), and the pointer-capture drag lives in rinch-core.
        rinch_core::heal_missed_release() | released
    }

    /// The platform took pointer `id` away mid-press, and said which it was (a
    /// touch the system cancelled): [`Self::cancel_pointer_interaction`] for
    /// that pointer, leaving a surface another finger holds, and a drag in
    /// another document, as they are. What it ends in this document is what
    /// that finger's release would have, committing nothing. Returns whether
    /// anything was ended.
    pub(super) fn cancel_named_pointer(&mut self, id: u64, vp_w: f32, vp_h: f32) -> bool {
        let ended = self.heal_missed_release(vp_w, vp_h, Some(id));
        // As on a release, no reason to redraw: `AboutToWait` batches it.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().update_active(None);
        }
        ended
    }

    /// The platform took `pointer` away mid-press (a touch the system
    /// cancelled): the surface holding its press hears a `PointerCancel` (a
    /// `MouseUp` where the cursor is, without pointer events) and lets it go.
    /// Nothing happens for a pointer that holds no surface's press. Desktop
    /// only: no other shell names the pointer a touch belongs to.
    #[cfg(feature = "windowing")]
    pub(crate) fn cancel_surface_pointer(
        &mut self,
        pointer: crate::render_surface::SurfacePointer,
    ) {
        let Some(i) = self
            .surface_captures
            .iter()
            .position(|c| c.pointer == pointer.id)
        else {
            return;
        };
        let capture = self.surface_captures.remove(i);
        self.dispatch_surface_capture_cancel(capture, pointer);
    }

    /// Tell the surface holding `capture` that its press is over without a
    /// release: `PointerCancel` with pointer events, a `MouseUp` where the
    /// cursor is without.
    pub(super) fn dispatch_surface_capture_cancel(
        &self,
        capture: super::SurfaceCapture,
        pointer: crate::render_surface::SurfacePointer,
    ) {
        let (x, y) = self.cursor_pos.unwrap_or((0.0, 0.0));
        let (local_x, local_y) = match &self.doc {
            Some(doc) => Self::surface_local_coords(&doc.borrow().tree, capture.node, x, y),
            None => (x, y),
        };
        crate::render_surface::dispatch_surface_pointer_cancel(
            capture.surface,
            local_x,
            local_y,
            pointer,
        );
    }

    /// End the surface captures whose release went missing, as
    /// [`Self::release_press_gestures`] ends every other press gesture: each
    /// surface hears its press cancelled (`PointerCancel`, or a `MouseUp`
    /// without pointer events). `only`: just that pointer's (a press proves
    /// only its own pointer's release was missed — another finger's press
    /// proves nothing, and two fingers each holding a surface is a pinch);
    /// `None`: every one (a window blur, a platform `PointerCancel`).
    /// Answers whether any was ended.
    pub(crate) fn release_surface_captures(&mut self, only: Option<u64>) -> bool {
        let mut ended = Vec::new();
        self.surface_captures.retain(|c| {
            let end = only.is_none_or(|id| c.pointer == id);
            if end {
                ended.push(*c);
            }
            !end
        });
        for capture in &ended {
            let pointer = crate::render_surface::SurfacePointer {
                pressure: 0.0,
                ..capture.device
            };
            self.dispatch_surface_capture_cancel(*capture, pointer);
        }
        !ended.is_empty()
    }

    /// Drop the captures of surfaces that went away (unregistered — an
    /// unmounted `RenderSurface` unregisters itself — or whose node left the
    /// document): nothing is left to tell, and a stale capture would keep
    /// every other surface from hearing an enter, a move or a leave.
    pub(crate) fn prune_surface_captures(&mut self) {
        if self.surface_captures.is_empty() {
            return;
        }
        let doc = self.doc.clone();
        self.surface_captures.retain(|c| {
            crate::render_surface::surface_is_registered(c.surface)
                && doc
                    .as_ref()
                    .is_some_and(|d| d.borrow().is_connected(rinch_core::dom::NodeId(c.node)))
        });
    }

    /// A trackpad pinch (winit's `PinchGesture`) of `delta` (positive is
    /// magnification): a `Pinch` with scale `1 + delta` to the surface under
    /// the cursor, if it has pointer events. Answers whether one heard it.
    #[cfg(feature = "windowing")]
    pub(crate) fn surface_pinch_gesture(&mut self, delta: f32) -> bool {
        let Some((x, y)) = self.cursor_pos else {
            return false;
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let surface_hit = {
            let d = doc.borrow();
            self.shared_hit(&d, x, y)
                .and_then(|hit| Self::find_render_surface_at(&d.tree, hit, x, y))
        };
        surface_hit.is_some_and(|(surface_id, local_x, local_y)| {
            crate::render_surface::dispatch_surface_zoom(surface_id, local_x, local_y, 1.0 + delta)
        })
    }
}

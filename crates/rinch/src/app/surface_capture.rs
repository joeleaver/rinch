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
    /// pointer's (`pressing`), since another finger's press proves nothing
    /// about this one; for a blur (`None`), every one. Returns
    /// whether anything was ended.
    pub(super) fn heal_missed_release(
        &mut self,
        vp_w: f32,
        vp_h: f32,
        pressing: Option<u64>,
    ) -> bool {
        #[cfg(feature = "windowing")]
        crate::editor::end_drag(self.input_doc());
        // A chord that outlived the press it joined (left down, right down,
        // left up) is no part of what the left press ends: the right button
        // may well be held through any number of left clicks.
        let outlives =
            pressing.is_some_and(|id| self.surface_captures.iter().all(|c| c.pointer != id));
        let held = Self::take_presses(&mut self.surface_chords, |c| {
            outlives && Some(c.pointer) == pressing
        });
        let released = self.release_press_gestures(vp_w, vp_h, pressing);
        self.surface_chords.extend(held);
        if pressing.is_none() {
            self.forget_press_pointers();
        }
        // Every build: `handle_event` calls this with or without `windowing`
        // (embed, Android), and the pointer-capture drag lives in rinch-core.
        rinch_core::heal_missed_release() | released
    }

    /// The surface press that a release of `button` by the event's pointer
    /// ends, taken: a surface hears a release only for a press it heard, from
    /// the pointer that made it (#3951). It is that surface's wherever the
    /// release at `(x, y)` is, in the surface's coordinates.
    ///
    /// The release of the button whose press took the pointer frees it, and
    /// the pointer then leaves the surface if it is no longer over it. A
    /// chord's release (#1087) frees nothing.
    pub(super) fn release_surface_press(&mut self, x: f32, y: f32, button: MouseButton) {
        let pointer = crate::render_surface::current_pointer(false);
        let is_its = |c: &SurfaceCapture| c.pointer == pointer.id && c.button == button;
        let (press, freed) = if let Some(i) = self.surface_captures.iter().position(is_its) {
            (self.surface_captures.remove(i), true)
        } else if let Some(i) = self.surface_chords.iter().position(is_its) {
            (self.surface_chords.remove(i), false)
        } else {
            return;
        };
        self.dispatch_surface_release(&press, (x, y), pointer);
        if !freed || !self.surface_captures.is_empty() {
            return;
        }
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let now_over = {
            let d = doc.borrow();
            self.shared_hit(&d, x, y)
                .and_then(|hit| Self::find_render_surface_at_full(&d.tree, hit, x, y))
                .map(|(sid, nid, lx, ly)| ((sid, nid), lx, ly))
        };
        let entry = now_over.map(|(entry, _, _)| entry);
        if self.hovered_surface == entry {
            return;
        }
        if let Some((old_id, _)) = self.hovered_surface {
            crate::render_surface::dispatch_surface_event(
                old_id,
                crate::render_surface::SurfaceEvent::MouseLeave,
            );
        }
        if let Some(((sid, _), x, y)) = now_over {
            crate::render_surface::dispatch_surface_event(
                sid,
                crate::render_surface::SurfaceEvent::MouseEnter { x, y },
            );
        }
        self.hovered_surface = entry;
    }

    /// Tell the surface of `press` that its button came up at `(x, y)`.
    fn dispatch_surface_release(
        &self,
        press: &SurfaceCapture,
        at: (f32, f32),
        pointer: crate::render_surface::SurfacePointer,
    ) {
        let (local_x, local_y) = self.in_surface(press, at);
        crate::render_surface::dispatch_surface_pointer(
            press.surface,
            crate::render_surface::PointerPhase::Up(
                crate::render_surface::SurfaceMouseButton::from_platform(press.button),
            ),
            local_x,
            local_y,
            pointer,
        );
    }

    /// `(x, y)` in the coordinates of the surface of `press`.
    fn in_surface(&self, press: &SurfaceCapture, (x, y): (f32, f32)) -> (f32, f32) {
        match &self.doc {
            Some(doc) => Self::surface_local_coords(&doc.borrow().tree, press.node, x, y),
            None => (x, y),
        }
    }

    /// The event's pointer is at `at`: where a press of its that ends without
    /// a release will have ended.
    pub(super) fn note_surface_press_move(&mut self, at: (f32, f32)) {
        if self.surface_captures.is_empty() && self.surface_chords.is_empty() {
            return;
        }
        let id = crate::render_surface::current_pointer(true).id;
        for press in self
            .surface_captures
            .iter_mut()
            .chain(&mut self.surface_chords)
            .filter(|c| c.pointer == id)
        {
            press.at = at;
        }
    }

    /// The event's pointer presses `button`, which a surface still holds a
    /// press of: that press's release was missed, and it ends now, before the
    /// new one is dispatched. The pointer's other buttons stay as they are,
    /// so a surface that holds one of them hears a release of this button
    /// alone; otherwise it hears a cancel.
    ///
    /// Not asked of a left press, whose heal ends the surface press that holds
    /// its pointer, chords and all ([`Self::heal_missed_release`]).
    pub(super) fn end_repeated_surface_press(&mut self, button: MouseButton) {
        let id = crate::render_surface::current_pointer(true).id;
        let is_its = |c: &SurfaceCapture| c.pointer == id && c.button == button;
        let ended = Self::take_presses(&mut self.surface_captures, is_its)
            .into_iter()
            .chain(Self::take_presses(&mut self.surface_chords, is_its));
        for press in ended.collect::<Vec<_>>() {
            let holds_another = self
                .surface_captures
                .iter()
                .chain(&self.surface_chords)
                .any(|c| c.pointer == id && c.surface == press.surface);
            if holds_another {
                self.dispatch_surface_release(&press, press.at, press.lifted());
            } else {
                self.cancel_surface_presses(vec![press]);
            }
        }
    }

    /// The presses `ends` accepts, taken out of `presses`.
    fn take_presses(
        presses: &mut Vec<SurfaceCapture>,
        mut ends: impl FnMut(&SurfaceCapture) -> bool,
    ) -> Vec<SurfaceCapture> {
        let mut ended = Vec::new();
        presses.retain(|c| {
            let end = ends(c);
            if end {
                ended.push(*c);
            }
            !end
        });
        ended
    }

    /// Tell the surfaces of `ended`, taken out of the lists already, that
    /// these presses are over without a release: one `PointerCancel` for a
    /// pointer with pointer events, a `MouseUp` for each button without,
    /// where that pointer was last.
    fn cancel_surface_presses(&self, mut ended: Vec<SurfaceCapture>) {
        while let Some(first) = ended.first().copied() {
            let buttons: Vec<_> = Self::take_presses(&mut ended, |c| {
                (c.pointer, c.surface) == (first.pointer, first.surface)
            })
            .iter()
            .map(|c| crate::render_surface::SurfaceMouseButton::from_platform(c.button))
            .collect();
            let (local_x, local_y) = self.in_surface(&first, first.at);
            crate::render_surface::dispatch_surface_pointer_cancel(
                first.surface,
                local_x,
                local_y,
                first.lifted(),
                &buttons,
            );
        }
    }

    /// End the surface presses whose release went missing, as
    /// [`Self::release_press_gestures`] ends every other press gesture: each
    /// surface hears its press cancelled (`PointerCancel`, or a `MouseUp`
    /// without pointer events). `only`: just that pointer's (a press proves
    /// only its own pointer's release was missed — another finger's press
    /// proves nothing, and two fingers each holding a surface is a pinch);
    /// `None`: every one (a window blur, a platform `PointerCancel`).
    /// Answers whether any was ended.
    pub(crate) fn release_surface_captures(&mut self, only: Option<u64>) -> bool {
        let is_its = |c: &SurfaceCapture| only.is_none_or(|id| c.pointer == id);
        let mut ended = Self::take_presses(&mut self.surface_captures, is_its);
        ended.extend(Self::take_presses(&mut self.surface_chords, is_its));
        let any = !ended.is_empty();
        self.cancel_surface_presses(ended);
        any
    }

    /// End the presses of surfaces that went away. One whose node left the
    /// document while the surface is still registered (mounted again on
    /// another node, or a viewport's) hears its press cancelled; one that is
    /// unregistered (an unmounted `RenderSurface` unregisters itself) can
    /// hear nothing. A stale capture would keep every other surface from
    /// hearing an enter, a move or a leave.
    pub(crate) fn prune_surface_captures(&mut self) {
        if self.surface_captures.is_empty() && self.surface_chords.is_empty() {
            return;
        }
        let doc = self.doc.clone();
        let gone = |c: &SurfaceCapture| {
            !crate::render_surface::surface_is_registered(c.surface)
                || !doc
                    .as_ref()
                    .is_some_and(|d| d.borrow().is_connected(rinch_core::dom::NodeId(c.node)))
        };
        let mut ended = Self::take_presses(&mut self.surface_captures, gone);
        ended.extend(Self::take_presses(&mut self.surface_chords, gone));
        // To an unregistered surface this delivers nothing.
        self.cancel_surface_presses(ended);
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

//! A pointer release: ends what the press began. Routed here from
//! `handle_event_inner`.

use super::click_target::ClickAt;
use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// A pointer release (`PlatformEvent::MouseUp`): `data-onmouseup`, then the
    /// drag, selection, surface capture or click that the press began.
    pub(super) fn on_mouse_up(
        &mut self,
        x: f32,
        y: f32,
        button: MouseButton,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) {
        let EventCx { vp_w, vp_h, .. } = cx;
        self.dispatch_mouse_attr(
            "data-onmouseup",
            x,
            y,
            Self::core_button(button),
            vp_w,
            vp_h,
        );

        // A gesture ends on the release of the button that started it
        // (issue #1087). Every gesture ended below except the
        // pointer-capture `Drag` — the element drag, the scrollbar
        // thumb, the text-selection and editor drag-selects, `:active`
        // — is armed only by a left press, so a right or middle release
        // while the left button is still held is a chord, not their
        // end: it used to drop a live element drag wherever the pointer
        // was. `Drag` records the button that armed it and checks it
        // itself (`finish_drag_for_button`). The release still reaches
        // `data-onmouseup` above and a focused render surface below,
        // which are told which button it was.
        // Likewise another finger's lift is not the end of a gesture this
        // one's press began, nor of a `Drag` it armed (`press_pointer`).
        let primary = button == MouseButton::Left && self.event_is_the_press_pointers();
        let ends_drag = Self::event_is_the_drag_pointers();
        // A double click's second release (#3341), read before the
        // drags below end: a press that became a drag is no click.
        let dblclick_press = if primary {
            self.take_dblclick_press()
        } else {
            None
        };

        // New editor (M5): end any drag-select.
        #[cfg(feature = "windowing")]
        if primary {
            crate::editor::end_drag(self.input_doc());
        }

        // ── Drag-and-drop: complete or cancel ─────────────────────
        if !primary {
            // A chord, or another pointer's release: the element drag,
            // pending or active, stays live.
        } else if let Some(pending) = self.pending_drag.take() {
            // Threshold was never crossed: the click of this release, and
            // what the press put off, at the press point. A finger's whole
            // press is here, where it lifts, if that is a tap.
            let press = pending.mousedown_pos;
            let mut target = self.release_click_target(press, (x, y));
            let settles_focus = pending.focus_waits;
            let point = if settles_focus { (x, y) } else { press };
            if settles_focus && target.is_some() {
                self.claim_press_focus(x, y, false);
                // The handlers of the focus it moved may have taken the
                // target out: that is no click on what is behind it.
                target = target.filter(|_| self.release_click_target(press, (x, y)) == target);
            }
            if !settles_focus || target.is_some() {
                let at = ClickAt::Release {
                    target,
                    settles_focus,
                };
                actions.extend(self.handle_click(point, MouseButton::Left, (vp_w, vp_h), at));
            }
        } else if let Some(drag) = self.active_dnd.take() {
            // Check if dropping on a surface
            if let Some((surface_sid, surface_nid)) = self.drag_over_surface.take() {
                // Dispatch Drop to the surface
                if let Some(doc) = &self.doc {
                    let d = doc.borrow();
                    let (lx, ly) = Self::surface_local_coords(&d.tree, surface_nid, x, y);
                    drop(d);
                    crate::render_surface::dispatch_surface_event(
                        surface_sid,
                        crate::render_surface::SurfaceEvent::Drop { x: lx, y: ly },
                    );
                    // Also send DragLeave after Drop (cleanup)
                    crate::render_surface::dispatch_surface_event(
                        surface_sid,
                        crate::render_surface::SurfaceEvent::DragLeave,
                    );
                }
            } else if let Some(target_id) = drag.over_target {
                // Dropping on a DOM element
                if let Some(doc) = &self.doc {
                    Self::dispatch_drag_attr(doc, target_id, "data-ondrop");
                    Self::dispatch_drag_attr(doc, target_id, "data-ondragleave");
                }
            }
            self.end_active_dnd(&drag, vp_w, vp_h);
            actions.push(AppAction::RequestRedraw);
        }

        // After the press's click, which a draggable's pending drag
        // ran just above: `click`, then `dblclick`, as in a browser.
        if let Some(pressed) = dblclick_press {
            self.dispatch_dblclick(pressed, (x, y), (vp_w, vp_h));
            actions.push(AppAction::RequestRedraw);
        }

        // The release of a press that started on a surface is that
        // surface's, wherever it happens. The release of the button
        // that started it frees the pointer, which then leaves the
        // surface if it is no longer over it; a release of another
        // button meanwhile is a chord (#1087): the surface hears it,
        // and keeps the pointer.
        let pointer = crate::render_surface::current_pointer(false);
        let captured = self
            .surface_captures
            .iter()
            .position(|c| c.pointer == pointer.id)
            .map(|i| {
                let capture = self.surface_captures[i];
                if capture.button == button {
                    self.surface_captures.remove(i);
                }
                capture
            });
        if let Some(capture) = captured {
            let (surface_id, surface_node) = (capture.surface, capture.node);
            let ended = capture.button == button;
            if let Some(doc) = self.doc.clone() {
                let (local_x, local_y, now_over) = {
                    let d = doc.borrow();
                    let (lx, ly) = Self::surface_local_coords(&d.tree, surface_node, x, y);
                    let over = self
                        .shared_hit(&d, x, y)
                        .and_then(|hit| Self::find_render_surface_at_full(&d.tree, hit, x, y));
                    (lx, ly, over)
                };
                crate::render_surface::dispatch_surface_pointer(
                    surface_id,
                    crate::render_surface::PointerPhase::Up(
                        crate::render_surface::SurfaceMouseButton::from_platform(button),
                    ),
                    local_x,
                    local_y,
                    pointer,
                );
                let now_over = now_over.map(|(sid, nid, lx, ly)| ((sid, nid), lx, ly));
                if ended
                    && self.surface_captures.is_empty()
                    && self.hovered_surface != now_over.map(|(entry, _, _)| entry)
                {
                    if let Some((old_id, _)) = self.hovered_surface {
                        crate::render_surface::dispatch_surface_event(
                            old_id,
                            crate::render_surface::SurfaceEvent::MouseLeave,
                        );
                    }
                    if let Some(((sid, _), lx, ly)) = now_over {
                        crate::render_surface::dispatch_surface_event(
                            sid,
                            crate::render_surface::SurfaceEvent::MouseEnter { x: lx, y: ly },
                        );
                    }
                    self.hovered_surface = now_over.map(|(entry, _, _)| entry);
                }
            }
        } else if let Some(surface_id) = crate::render_surface::focused_surface_id() {
            // A release with no press on a surface behind it goes to
            // the focused surface, as it always has.
            if let Some(doc) = &self.doc {
                let surface_hit = {
                    let d = doc.borrow();
                    if let Some(hit_id) = self.shared_hit(&d, x, y) {
                        Self::find_render_surface_at(&d.tree, hit_id, x, y)
                    } else {
                        None
                    }
                };
                let (local_x, local_y) = surface_hit
                    .filter(|(sid, _, _)| *sid == surface_id)
                    .map(|(_, lx, ly)| (lx, ly))
                    .unwrap_or((x, y));
                crate::render_surface::dispatch_surface_event(
                    surface_id,
                    crate::render_surface::SurfaceEvent::MouseUp {
                        x: local_x,
                        y: local_y,
                        button: crate::render_surface::SurfaceMouseButton::from_platform(button),
                    },
                );
            }
        }

        if ends_drag {
            rinch_core::finish_drag_for_button(x, y, Self::core_button(button));
        }
        if primary {
            self.scrollbar_drag = None;
            self.release_range_drag();
            self.text_selecting = false;
            self.release_field_select();
            self.release_held_link_click((x, y));
            self.forget_press_target();

            // Clear :active pseudo-class state on mouse release.
            // Don't request redraw — AboutToWait batches dirty state.
            if let Some(doc) = &self.doc {
                doc.borrow_mut().update_active(None);
            }
        }
    }
}

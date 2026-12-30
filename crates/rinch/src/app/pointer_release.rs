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
        // A gesture ends on the release of the button that started it
        // (issue #1087). Every gesture ended below except the
        // pointer-capture `Drag` — the element drag, the scrollbar
        // thumb, the text-selection and editor drag-selects, `:active`
        // — is armed only by a left press, so a right or middle release
        // while the left button is still held is a chord, not their
        // end: it used to drop a live element drag wherever the pointer
        // was. `Drag` records the button that armed it and checks it
        // itself (`finish_drag_for_button`). The release still reaches
        // `data-onmouseup` below and the render surface that heard its
        // press below, which are told which button it was.
        // Likewise another finger's lift is not the end of a gesture this
        // one's press began, nor of a `Drag` it armed (`press_pointer`).
        let primary = button == MouseButton::Left && self.event_is_the_press_pointers();
        let ends_drag = Self::event_is_the_drag_pointers();

        // The release of a scrollbar's thumb is its scroller's wherever the
        // pointer is by then, while that scroller is still where it was
        // pressed; any other release over a scrollbar is that bar's scroller's
        // (Chrome 159, #3996).
        let held = self
            .scrollbar_drag
            .as_ref()
            .map(|drag| drag.node_id)
            .filter(|&id| primary && self.press_target() == Some(id));
        // A bar's scroller is around what the bar covers: with no handler
        // there, the scroller has none and is not looked for.
        let attr = "data-onmouseup";
        let bar = held.or_else(|| {
            self.mouse_attr_handler(attr, self.move_target(x, y))?;
            self.scrollbar_at(x, y).map(|hit| hit.node_id)
        });
        self.dispatch_mouse_attr(attr, bar, (x, y), Self::core_button(button), (vp_w, vp_h));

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
        } else if let Some(pending) = self.pending_drag.take_if(|p| !p.clicked) {
            // Threshold was never crossed: the click of this release, and
            // what the press put off, at the press point. A finger's whole
            // press is here, where it lifts, if that is a tap.
            let press = pending.mousedown_pos;
            let mut target = self.release_click_target(press, (x, y));
            let settles_focus = pending.focus_waits;
            let point = if settles_focus { (x, y) } else { press };
            if settles_focus && target.is_some() {
                // On no scrollbar: a press on one arms no drag.
                self.claim_press_focus(x, y, false, None);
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

        // The release of a press on a surface is that surface's, wherever it
        // happens; any other release is no surface's (#3951).
        self.release_surface_press(x, y, button);

        if ends_drag {
            rinch_core::finish_drag_for_button(x, y, Self::core_button(button));
        }
        if primary {
            self.scrollbar_drag = None;
            // One whose click ran at the press is still here.
            self.pending_drag = None;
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

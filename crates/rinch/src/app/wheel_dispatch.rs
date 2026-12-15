//! A wheel turn: who hears it and which container scrolls. Routed here from
//! `handle_event_inner`.

use super::*;

impl RinchApp {
    /// A wheel turn in pixels (`PlatformEvent::MouseWheel`; a line wheel comes
    /// here too, with `smooth_wheel.line_wheel` set): `onwheel`, surfaces, the
    /// menus and tooltips a wheel closes, then the container that scrolls.
    pub(super) fn on_mouse_wheel(
        &mut self,
        x: f32,
        y: f32,
        delta_x: f64,
        delta_y: f64,
        actions: &mut Vec<AppAction>,
    ) {
        self.cursor_pos = Some((x, y));
        // A line wheel's default scroll glides (#2287) unless the app
        // turned that off. Taken, so nothing this wheel dispatches
        // reads it as its own.
        let glide = std::mem::take(&mut self.smooth_wheel.line_wheel) && self.smooth_wheel.enabled;

        // One hit test serves both questions below — is the wheel
        // over a render surface, and which container does it scroll —
        // since nothing between them touches the document (#911).
        let hit = self
            .doc
            .as_ref()
            .and_then(|doc| self.shared_hit(&doc.borrow(), x, y));

        // Check if scrolling over a render surface — dispatch and skip normal scroll
        let surface_consumed = if let Some(doc) = &self.doc {
            let surface_hit = {
                let d = doc.borrow();
                if let Some(hit_id) = hit {
                    Self::find_render_surface_at(&d.tree, hit_id, x, y)
                } else {
                    None
                }
            };
            if let Some((surface_id, local_x, local_y)) = surface_hit {
                // Ctrl+wheel zooms a surface with pointer events (a
                // `Pinch`, as the browser backend reports it); every
                // other wheel is a wheel.
                let zoomed = self.modifiers.ctrl
                    && crate::render_surface::dispatch_surface_zoom(
                        surface_id,
                        local_x,
                        local_y,
                        // Desktop's `delta_y` is winit's sign, the
                        // opposite of the DOM's `deltaY` (a positive
                        // one scrolls content up: the wheel turned
                        // away from the user, which zooms in).
                        crate::render_surface::wheel_zoom_scale(-(delta_y as f32)),
                    );
                if !zoomed {
                    crate::render_surface::dispatch_surface_event(
                        surface_id,
                        crate::render_surface::SurfaceEvent::MouseWheel {
                            x: local_x,
                            y: local_y,
                            delta_x: delta_x as f32,
                            delta_y: delta_y as f32,
                        },
                    );
                }
                true
            } else {
                false
            }
        } else {
            false
        };

        // The element's own `onwheel`, then its ancestors', nearest
        // first; one that consumes the wheel scrolls nothing. The
        // handlers get the DOM's sign, the opposite of winit's.
        // From the element under the pointer, an inline one in a
        // paragraph's text included (#2648).
        let wheel_consumed = !surface_consumed
            && self.move_target(x, y).is_some_and(|hit| {
                let event = events::WheelEvent::new(-delta_x as f32, -delta_y as f32, x, y)
                    .with_modifiers(self.modifier_state());
                self.offer_element_wheel(hit, &event)
            });
        if wheel_consumed {
            actions.push(AppAction::RequestRedraw);
        }

        // Shift turns a plain vertical wheel sideways where the
        // platform does (`WheelEvent::scroll_deltas`: Linux and
        // Windows, as Chrome and Firefox scroll there; not macOS,
        // which sends a Shift mouse wheel sideways itself and keeps a
        // trackpad with Shift held vertical). Only the default scroll:
        // the `onwheel` payload above keeps the deltas as they came.
        let (delta_x, delta_y) =
            if self.modifiers.shift && delta_x == 0.0 && events::shift_wheel_turns_sideways() {
                (delta_y, 0.0)
            } else {
                (delta_x, delta_y)
            };

        if !surface_consumed
            && !wheel_consumed
            && let Some(doc) = &self.doc
        {
            if let Some(hit_node) = hit {
                let mut doc_mut = doc.borrow_mut();
                // One container takes the whole wheel
                // (`wheel_scroll_target`): the nearest from the hit up
                // that can still move toward it, so a list at its end
                // chains to the scroller around it, and a diagonal
                // wheel is not split across two containers (Chrome and
                // Firefox send it to one). The walk falls back to the
                // container under the point when the hit is in another
                // branch (a fixed overlay). `lock_scroll` (#474) is in
                // the rule: a container outside an open `Modal`/
                // `Drawer` cannot move, on either route — it gates
                // here, at the *arm*, rather than restyling the body
                // (see `RinchDocument::set_scroll_locked`).
                //
                // `scrolled` keeps (container, handler) for the
                // container if it moved; the payload is read back off
                // the node once both axes have been applied, so a
                // diagonal's single `onscroll` carries both offsets.
                let mut scrolled: Vec<(u64, usize)> = Vec::new();
                let target = wheel_scroll_target(&doc_mut.tree, hit_node, x, y, -delta_x, -delta_y);
                let moves_on = |doc: &RinchDocument, axis| {
                    target.filter(|&id| rinch_dom::paint::scrollbar::overflows(&doc.tree, id, axis))
                };

                // Vertical scrolling
                if delta_y.abs() > 0.0
                    && let Some(scroll_node_id) = moves_on(
                        &doc_mut,
                        rinch_dom::paint::scrollbar::ScrollbarAxis::Vertical,
                    )
                {
                    if glide {
                        // A glide moves nothing yet: its frames do,
                        // from the `AboutToWait` clock
                        // (`tick_wheel_scroll`), each a scroll write
                        // and an `onscroll` of its own.
                        self.smooth_wheel.animate(
                            &doc_mut,
                            scroll_node_id,
                            smooth_wheel::WheelAxis::Vertical,
                            -delta_y,
                        );
                    } else {
                        let (moved, handler_id) =
                            Self::scroll_vertically_by(&mut doc_mut, scroll_node_id, -delta_y);
                        if moved {
                            self.scene_dirty = true;
                            if let Some(hid) = handler_id {
                                scrolled.push((scroll_node_id, hid));
                            }
                        }
                    }
                }

                // Horizontal scrolling
                if delta_x.abs() > 0.0
                    && let Some(scroll_node_id) = moves_on(
                        &doc_mut,
                        rinch_dom::paint::scrollbar::ScrollbarAxis::Horizontal,
                    )
                {
                    if glide {
                        self.smooth_wheel.animate(
                            &doc_mut,
                            scroll_node_id,
                            smooth_wheel::WheelAxis::Horizontal,
                            -delta_x,
                        );
                    } else {
                        let (moved, handler_id) =
                            Self::scroll_horizontally_by(&mut doc_mut, scroll_node_id, -delta_x);
                        if moved {
                            self.scene_dirty = true;
                            if let Some(hid) = handler_id
                                && !scrolled.iter().any(|(n, _)| *n == scroll_node_id)
                            {
                                scrolled.push((scroll_node_id, hid));
                            }
                        }
                    }
                }

                // Read the payloads only now, after both axes have been
                // applied: a diagonal fires one event and it must carry
                // both new offsets (#177).
                let to_fire: Vec<(usize, rinch_core::events::ScrollEvent)> = scrolled
                    .iter()
                    .map(|&(node_id, handler_id)| {
                        (handler_id, Self::scroll_event_for(&doc_mut.tree, node_id))
                    })
                    .collect();
                drop(doc_mut);
                for (handler_id, event) in to_fire {
                    use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
                    dispatch_scroll_event(EventHandlerId(handler_id), event);
                }
                actions.push(AppAction::RequestRedraw);
            }
        }
    }
}

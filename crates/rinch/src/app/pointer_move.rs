//! A pointer move: the drags it extends, the resize cursor, hover and the
//! `title` tooltip. Routed here from `handle_event_inner`.

use super::event_dispatch::EventCx;
use super::hover::HoverAt;
use super::*;

impl RinchApp {
    /// A pointer move (`PlatformEvent::MouseMove`): extends a drag-select, a
    /// pending or live element drag, a scrollbar-thumb drag or a text selection,
    /// drives a borderless window's resize cursor, and re-hovers and re-tooltips
    /// the page under the pointer.
    pub(super) fn on_mouse_move(
        &mut self,
        x: f32,
        y: f32,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) {
        let EventCx {
            vp_w,
            vp_h,
            scale_factor,
            ..
        } = cx;
        self.cursor_pos = Some((x, y));
        // Whether the press gestures below are this pointer's to drive.
        let own_press = self.event_is_the_press_pointers();

        // New editor (M5): extend an in-progress drag-select. The
        // `drag_anchor` lookup lives inside `extend_editor_drag`, which
        // answers `false` when this document has no drag-select — no
        // need to run it twice on every single pointer move.
        #[cfg(feature = "windowing")]
        if own_press && self.extend_editor_drag(x, y, scale_factor, cx.window_size) {
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // One hit test per move, shared by the `data-onmousemove`
        // dispatch, the drop-target search and hover (update-path
        // audit F2.1). A handler that mutates the document bumps the
        // hit cache's generation, and `shared_hit` re-tests after that,
        // so sharing never answers from a tree a handler changed.

        // Additive: fire data-onmousemove before any drag/scroll/hover
        // logic below (which can early-return). Skipped outright —
        // walk and hit test alike — when no node carries the
        // attribute, which is what every pointer move of an app
        // without a mousemove handler used to pay for.
        if self
            .doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().tree.counts.mousemove_handlers > 0)
        {
            let hit = self.move_target(x, y);
            self.dispatch_mouse_attr_at(
                "data-onmousemove",
                hit,
                x,
                y,
                events::MouseButton::Left,
                vp_w,
                vp_h,
            );
        }

        // Another pointer's gesture has the document.
        if !own_press && self.press_gesture_held() {
            self.move_beside_a_gesture(x, y);
            return;
        }

        // ── Drag-and-drop: pending → active transition ────────────
        if let Some(ref pending) = self.pending_drag {
            let dx = x - pending.mousedown_pos.0;
            let dy = y - pending.mousedown_pos.1;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= DRAG_THRESHOLD {
                let node_id = pending.node_id;
                let mousedown_pos = pending.mousedown_pos;
                self.pending_drag = None;

                // Capture snapshot and compute anchor
                self.activate_drag(node_id, mousedown_pos, (x, y), scale_factor);

                // Fire ondragstart handler, its click context the
                // press point and the source's painted box (#2154):
                // a source that draws its own ghost keeps the point
                // it was grabbed at under the pointer.
                if let Some(doc) = &self.doc {
                    let (ex, ey, ew, eh) = {
                        let d = doc.borrow();
                        crate::app::hit_testing::painted_element_box(&d.tree, node_id)
                    };
                    events::set_click_context(events::ClickContext {
                        mouse_x: mousedown_pos.0,
                        mouse_y: mousedown_pos.1,
                        element_x: ex,
                        element_y: ey,
                        element_width: ew,
                        element_height: eh,
                        text_hit: Default::default(),
                        viewport_width: vp_w,
                        viewport_height: vp_h,
                        button: events::MouseButton::Left,
                        modifiers: self.modifier_state(),
                    });
                    Self::dispatch_drag_attr(doc, node_id, "data-ondragstart");
                }

                actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Grabbing));
                // Not hover's: the next re-check sends hover's again.
                self.hover_cursor = None;
                actions.push(AppAction::RequestRedraw);
                return;
            }
            // Under threshold — stay pending, suppress all other mouse handling
            return;
        }

        // ── Drag-and-drop: active drag tracking ───────────────────
        if let Some(ref mut drag) = self.active_dnd {
            drag.cursor = (x, y);

            self.track_drag_pointer(vp_w, vp_h);

            self.scene_dirty = true;
            actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Grabbing));
            // Not hover's: the next re-check sends hover's again.
            self.hover_cursor = None;
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // Handle component drag (sliders, floating panels, etc.)
        //
        // `PrimaryButton::Unknown`, and honestly so: `PlatformEvent::
        // MouseMove` carries no button mask, and neither does what
        // produces it — winit 0.31's `WindowEvent::PointerMoved` gives a
        // position and a `PointerSource`, nothing about which buttons
        // are held. A missed release is healed instead by the next press, a
        // window blur, or the shell's OS query, which reaches this function
        // as `released_buttons` above (issue #381).
        //
        // Only the pointer that armed it drives it.
        if !Self::event_is_the_drag_pointers() && rinch_core::Drag::is_active() {
            self.move_beside_a_gesture(x, y);
            return;
        }
        let (drag_active, drag_forward_surface) =
            rinch_core::update_drag_with_button(x, y, rinch_core::PrimaryButton::Unknown);
        if drag_active && !drag_forward_surface {
            // No layout here. `on_move` wrote its signals and their
            // effects have already patched the DOM; the layout that
            // makes it visible runs once, at `AboutToWait` or in the
            // paint preamble, however many moves arrived before it.
            // Resolving per move laid the document out once per
            // pointer event — several times a frame on a high-rate
            // mouse (update-path audit F2.2). Owed, so that any other
            // event settles it first (see the top of this function).
            self.drag_layout_owed = true;
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // A drag whose container a scroll lock has since shut out is
        // **over**, not merely inert (#474). The gate that refused the
        // press is at the arm, and this continuation re-reads nothing —
        // so an overlay opened mid-drag by something other than the user
        // (a timer, a network reply, a menu callback) used to leave the
        // page scrolling under the lock for as long as the button was
        // held. State armed by one event and cleared only by a second
        // that may never arrive; ending it here is the independent
        // second clearing condition. Ended rather than suspended
        // deliberately: if the lock lifts mid-drag the pointer is
        // somewhere unrelated by then, and resuming would jump the
        // container to it.
        if let Some(drag) = &self.scrollbar_drag
            && let Some(doc) = &self.doc
            && doc.borrow().tree.scroll_locked_out(drag.node_id)
        {
            self.scrollbar_drag = None;
        }

        // Handle scrollbar drag
        if let Some(drag) = &self.scrollbar_drag {
            let node_id = drag.node_id;
            let axis = drag.axis;
            // Identical arithmetic on either axis. The pointer is
            // measured in the container's own space, where the track
            // is: a 10px pointer move inside a `scale(2)` container is
            // 5px of track (#203). The conversion from track distance
            // to scroll distance is the paint pass's own geometry
            // (`ScrollbarTrack::scroll_for_drag`), so the thumb moves
            // exactly as far as the pointer did (#400) — it used to
            // divide by a track measured across the *content* box while
            // paint drew one across the border box, and to ignore the
            // 20px minimum thumb entirely.
            let local = self
                .doc
                .as_ref()
                .map(|doc| pointer_in_node(&doc.borrow().tree, node_id, x, y))
                .unwrap_or((x, y));
            let moved = (axis.along(local.0, local.1) - drag.start_pos) as f64;
            let new_scroll = drag.track.scroll_for_drag(drag.start_scroll, moved);

            let mut scroll_handler_to_fire: Option<usize> = None;
            if let Some(doc) = &self.doc {
                let mut d = doc.borrow_mut();
                // Extract handler ID before mutable node access to avoid borrow conflicts
                let handler_id = d
                    .tree
                    .nodes
                    .get(node_id)
                    .and_then(|n| n.attributes().get("data-onscroll"))
                    .and_then(|s| s.parse::<usize>().ok());
                if let Some(node) = d.tree.nodes.get_mut(node_id) {
                    match axis {
                        ScrollAxis::Vertical => node.scroll_offset.1 = new_scroll,
                        ScrollAxis::Horizontal => node.scroll_offset.0 = new_scroll,
                    }
                    // Whole-container repaint: covers the thumb's old
                    // rect as well as its new one (see the mousedown
                    // arm).
                    d.tree.mark_scrolled(node_id);
                }
                d.tree.invalidation.dirty_nodes.insert(node_id);
                // A snap container is headed for the snap the release will
                // make from here (#3694).
                d.snap_track(node_id);
                if let Some(hid) = handler_id {
                    scroll_handler_to_fire = Some(hid);
                }
            }
            let to_fire = scroll_handler_to_fire.and_then(|hid| {
                self.doc
                    .as_ref()
                    .map(|doc| (hid, Self::scroll_event_for(&doc.borrow().tree, node_id)))
            });
            if let Some((handler_id, event)) = to_fire {
                use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
                dispatch_scroll_event(EventHandlerId(handler_id), event);
            }
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // A drag on a native range input holds the pointer (#3730).
        if self.drag_range_to(x, y) {
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // Handle read-only text selection drag
        if self.text_selecting
            && let Some(sel) = &mut self.text_selection
            && !sel.dragged
        {
            // Not a drag until the pointer leaves the press's spot.
            let (px, py) = sel.press;
            sel.dragged = (x - px).hypot(y - py) > 3.0;
        }
        // A drag-select in the focused text field (#3255).
        if self.extend_field_selection_to(x, y).is_some() {
            actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Text));
            self.hover_cursor = None;
            actions.push(AppAction::RequestRedraw);
            return;
        }
        if self.text_selecting && self.text_selection.as_ref().is_some_and(|s| s.dragged) {
            self.extend_text_selection_to(x, y);
            actions.push(AppAction::SetCursor(rinch_platform::CursorStyle::Text));
            self.hover_cursor = None;
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // Check resize edge for borderless windows. Deliberately AFTER
        // every live press gesture above, not before (#483): a
        // scrollbar thumb drag, a pointer-capture `Drag` (even one
        // forwarding to a captured render surface) and a read-only
        // text-selection drag each either returned above already or
        // (the surface-forwarding `Drag` case) left `drag_active`
        // true, so a stray resize-edge hit mid-gesture must not steal
        // the move and flip the cursor to a resize arrow instead of
        // tracking it. That used to drop the frame whenever the
        // pointer overshot the thumb's own extent (past the track
        // end) or wandered into the corner square, which never yields
        // to the thumb by design (#399/#439). Element DnD
        // (`pending_drag`/`active_dnd`) and the editor's own
        // drag-select already return above this point and need no
        // guard here.
        if self.scrollbar_drag.is_none() && !drag_active && !self.text_selecting {
            if let Some(ref props) = self.window_props {
                if props.borderless && props.resizable {
                    if let Some(inset) = props.resize_inset {
                        // Compared in one unit — logical (#299). `x`/`y`
                        // and the viewport are already logical, and
                        // `resize_inset` is documented as matching a CSS
                        // margin, so it is a CSS-pixel quantity to begin
                        // with; the old `inset * scale` against a physical
                        // `window_size` was compensating for a physical
                        // pointer.
                        if let Some(dir) = detect_resize_edge(x, y, vp_w, vp_h, inset)
                            && !self.scrollbar_thumb_beats_resize(dir, x, y)
                        {
                            // On a resize handle, over no content.
                            self.note_title_tooltip_move(None, x, y, rinch_core::timer::now());
                            // The arrow is not hover's cursor.
                            self.hover_cursor = None;
                            actions.push(AppAction::SetCursor(resize_direction_to_cursor(&dir)));
                            return;
                        }
                    }
                }
            }
        }

        // Update hover state and cursor
        let mut tooltip_hit = None;
        if let Some(doc) = self.doc.clone() {
            let doc = &doc;
            // `hovered` is the hit (the block, for an IFC's text),
            // which the surface and editor lookups below ask about;
            // `target` the element under the pointer (an inline one
            // in the text), which `:hover`, the cursor, the enter and
            // leave handlers and the tooltip take, as in Chrome
            // (#2648).
            let HoverAt {
                hovered,
                target,
                cursor: cursor_style,
                ..
            } = self.hover_at(doc, x, y);
            // Don't request redraw — AboutToWait batches dirty state.
            actions.push(AppAction::SetCursor(cursor_style));
            tooltip_hit = Some(target);

            // A press on a surface holds its pointer until the release
            // (`SurfaceEvent`'s capture note): the move is that surface's,
            // in its coordinates, wherever it is, and no surface hears
            // an enter or a leave meanwhile.
            let pointer = crate::render_surface::current_pointer(false);
            let captured = self
                .surface_captures
                .iter()
                .find(|c| c.pointer == pointer.id)
                .map(|c| (c.surface, c.node));
            if let Some((sid, nid)) = captured {
                self.move_captured_surface(doc, sid, nid, (x, y));
            } else {
                // Dispatch MouseMove + MouseEnter/MouseLeave to render surfaces.
                // During an active drag with forward_surface_events, dispatch MouseMove
                // to the captured surface even when the mouse is outside its bounds
                // (pointer capture semantics).
                let new_surface = if let Some(hit_id) = hovered {
                    let d = doc.borrow();
                    Self::find_render_surface_at_full(&d.tree, hit_id, x, y)
                } else {
                    None
                };

                let new_surface_entry = new_surface.as_ref().map(|(id, nid, _, _)| (*id, *nid));

                if new_surface_entry != self.hovered_surface {
                    if !drag_active {
                        // Normal (non-drag) path: dispatch enter/leave
                        if let Some((old_id, _)) = self.hovered_surface {
                            crate::render_surface::dispatch_surface_event(
                                old_id,
                                crate::render_surface::SurfaceEvent::MouseLeave,
                            );
                        }
                        if let Some((sid, _, lx, ly)) = &new_surface {
                            crate::render_surface::dispatch_surface_event(
                                *sid,
                                crate::render_surface::SurfaceEvent::MouseEnter { x: *lx, y: *ly },
                            );
                        }
                        self.hovered_surface = new_surface_entry;
                    }
                    // During drag: don't update hovered_surface or send
                    // enter/leave — the captured surface keeps getting events.
                }

                if let Some((surface_id, _, local_x, local_y)) = new_surface {
                    // Mouse is over a surface — dispatch with hit-tested coords
                    crate::render_surface::dispatch_surface_pointer(
                        surface_id,
                        crate::render_surface::PointerPhase::Move,
                        local_x,
                        local_y,
                        crate::render_surface::current_pointer(false),
                    );
                } else if drag_active && drag_forward_surface {
                    // Mouse is OFF any surface during a drag with forwarding.
                    // Pointer capture: dispatch to the captured surface with
                    // coordinates relative to its bounds (may be negative or
                    // beyond width/height).
                    if let Some((captured_sid, captured_nid)) = self.hovered_surface {
                        let d = doc.borrow();
                        let (local_x, local_y) =
                            Self::surface_local_coords(&d.tree, captured_nid, x, y);
                        drop(d);
                        crate::render_surface::dispatch_surface_pointer(
                            captured_sid,
                            crate::render_surface::PointerPhase::Move,
                            local_x,
                            local_y,
                            crate::render_surface::current_pointer(false),
                        );
                    }
                }
            }

            // Link and image hover for editors that asked for them: the
            // move's one hit test, and nothing at all while no editor
            // has a hover callback. Last, because the callbacks are app
            // code that may change the document the hit above was taken
            // in — so the image under the pointer is read before any
            // link hover callback runs, not after.
            #[cfg(feature = "windowing")]
            {
                let image_hover = crate::editor::image_hover_wanted()
                    .then(|| hovered.and_then(|hit| self.editor_image_at_hit(hit)));
                if crate::editor::link_hover_wanted() {
                    self.update_editor_link_hover(hovered, x, y);
                }
                if let Some(image_hover) = image_hover {
                    crate::editor::set_image_hover(self.input_doc(), image_hover);
                }
            }
        }
        // The `title` tooltip (#1646): (re)start the rest timer, or
        // take down one that no longer describes what the pointer is
        // over. Shown or hidden at `AboutToWait`.
        if let Some(hovered) = tooltip_hit {
            self.note_title_tooltip_move(hovered, x, y, rinch_core::timer::now());
        }
    }
}

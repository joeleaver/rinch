//! DOM drag and drop: starting a drag past the threshold, tracking the
//! pointer, the `data-ondrag*` handlers, and ending or cancelling it.

use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// Resolve what an element drag in flight is over, at its cursor
    /// (`ActiveDrag::cursor`): a render surface hears `DragEnter`/`DragOver`/
    /// `DragLeave`, a DOM drop target `data-ondragenter`/`data-ondragleave` on a
    /// change and `data-ondragover` every time, and the source
    /// `data-ondragmove`.
    ///
    /// A pointer move runs it, and so does a frame that auto-scrolled the
    /// content under a still pointer ([`Self::tick_drag_auto_scroll`]): what is
    /// under the pointer changed though the pointer did not.
    pub(super) fn track_drag_pointer(&mut self, vp_w: f32, vp_h: f32) {
        let Some((x, y)) = self.active_dnd.as_ref().map(|drag| drag.cursor) else {
            return;
        };
        // Hit test for drop targets — check both DOM elements and surfaces.
        // A render surface is found from the hit; the DOM drop-target walk
        // starts where the click walk does (#2246): an IFC's text is hit as
        // its root, so a `data-ondrop` on an inline `<span>` inside a
        // paragraph was never reached from its text.
        let (hit_id, drop_from) = match self.doc.as_ref() {
            Some(doc) => {
                let d = doc.borrow();
                (
                    self.shared_hit(&d, x, y),
                    self.shared_event_target(&d, x, y),
                )
            }
            None => (None, None),
        };
        // Kept for the frame's auto-scroll tick, which asks the same point.
        self.drag_hit_memo = self.hit_memo.get();
        let Some(drag) = self.active_dnd.as_mut() else {
            return;
        };

        // Check if mouse is over a render surface
        let surface_target = if let Some(doc) = &self.doc {
            hit_id.and_then(|hid| {
                let d = doc.borrow();
                Self::find_render_surface_at_full(&d.tree, hid, x, y)
            })
        } else {
            None
        };

        let new_surface = surface_target.as_ref().map(|(sid, nid, _, _)| (*sid, *nid));

        // Handle surface drag enter/leave transitions
        if new_surface != self.drag_over_surface {
            // Leave old surface
            if let Some((old_sid, _)) = self.drag_over_surface {
                crate::render_surface::dispatch_surface_event(
                    old_sid,
                    crate::render_surface::SurfaceEvent::DragLeave,
                );
            }
            // Enter new surface
            if let Some((sid, _, lx, ly)) = &surface_target {
                crate::render_surface::dispatch_surface_event(
                    *sid,
                    crate::render_surface::SurfaceEvent::DragEnter { x: *lx, y: *ly },
                );
            }
            self.drag_over_surface = new_surface;
        }

        // Dispatch DragOver to current surface, or DOM drag events
        if let Some((sid, _, lx, ly)) = surface_target {
            // Mouse is over a surface — dispatch DragOver
            crate::render_surface::dispatch_surface_event(
                sid,
                crate::render_surface::SurfaceEvent::DragOver { x: lx, y: ly },
            );

            // Clear DOM drop target since we're over a surface
            let old_target = drag.over_target.take();
            if let Some(doc) = &self.doc {
                if let Some(old_id) = old_target {
                    Self::dispatch_drag_attr(doc, old_id, "data-ondragleave");
                }
            }
        } else {
            // Not over a surface — use DOM drop target system
            let new_target = drop_from.and_then(|hid| {
                self.doc.as_ref().and_then(|doc| {
                    let d = doc.borrow();
                    Self::find_drop_target(&d.tree, hid)
                })
            });

            let old_target = drag.over_target;
            if new_target != old_target {
                drag.over_target = new_target;
                if let Some(doc) = &self.doc {
                    if let Some(old_id) = old_target {
                        Self::dispatch_drag_attr(doc, old_id, "data-ondragleave");
                    }
                    if let Some(new_id) = new_target {
                        Self::dispatch_drag_attr(doc, new_id, "data-ondragenter");
                    }
                }
            }

            if let Some(target_id) = drag.over_target {
                if let Some(doc) = &self.doc {
                    let (cx, cy) = drag.cursor;
                    Self::dispatch_drag_attr_with_context(
                        doc,
                        target_id,
                        "data-ondragover",
                        cx,
                        cy,
                    );
                }
            }
        }

        // Fire ondragmove on source so editor can track cursor position.
        if let Some(doc) = &self.doc {
            let (cx, cy) = drag.cursor;
            events::set_click_context(events::ClickContext {
                mouse_x: cx,
                mouse_y: cy,
                element_x: 0.0,
                element_y: 0.0,
                element_width: 0.0,
                element_height: 0.0,
                text_hit: Default::default(),
                viewport_width: vp_w,
                viewport_height: vp_h,
                button: events::MouseButton::Left,
                modifiers: events::ModifierState::default(),
            });
            Self::dispatch_drag_attr(doc, drag.node_id, "data-ondragmove");
        }
    }

    /// Cancel an element-to-element drag in flight: a render surface under it
    /// hears `DragLeave`, a drop target `data-ondragleave`, and nothing hears
    /// that something dropped. Then [`Self::end_active_dnd`].
    ///
    /// The one cancel path — Escape and `PointerCancel` both come here, so they
    /// cannot drift apart again (issue #333). Returns whether a drag was live.
    pub(super) fn cancel_active_dnd(&mut self, vp_w: f32, vp_h: f32) -> bool {
        let Some(drag) = self.active_dnd.take() else {
            return false;
        };
        if let Some((surface_sid, _)) = self.drag_over_surface.take() {
            crate::render_surface::dispatch_surface_event(
                surface_sid,
                crate::render_surface::SurfaceEvent::DragLeave,
            );
        }
        if let Some(doc) = &self.doc {
            if let Some(target_id) = drag.over_target {
                Self::dispatch_drag_attr(doc, target_id, "data-ondragleave");
            }
        }
        self.end_active_dnd(&drag, vp_w, vp_h);
        true
    }

    /// What every ending of an element-to-element drag owes once the target
    /// side is settled, whether it dropped or was cancelled: `data-ondragend`
    /// on the source, with the drag's last cursor as its `ClickContext` (the
    /// source has a ghost and a dragging class to undo, and this is the only
    /// callback that will ever tell it to); the built-in ghost visible again,
    /// since a `suppress_drag_ghost` lasts exactly as long as its drag; and a
    /// repaint, for the ghost's pixels.
    ///
    /// `drag` has already been taken out of `active_dnd`.
    pub(super) fn end_active_dnd(&mut self, drag: &ActiveDrag, vp_w: f32, vp_h: f32) {
        if let Some(doc) = &self.doc {
            let (cx, cy) = drag.cursor;
            events::set_click_context(events::ClickContext {
                mouse_x: cx,
                mouse_y: cy,
                element_x: 0.0,
                element_y: 0.0,
                element_width: 0.0,
                element_height: 0.0,
                text_hit: Default::default(),
                viewport_width: vp_w,
                viewport_height: vp_h,
                button: events::MouseButton::Left,
                modifiers: self.modifier_state(),
            });
            Self::dispatch_drag_attr(doc, drag.node_id, "data-ondragend");
        }
        // The runtime's end, whatever happened to the source node (#2091).
        events::notify_element_drag_ended();
        events::reset_drag_ghost_visibility();
        self.drag_auto_scroll_at = None;
        self.drag_hit_memo = None;
        self.scene_dirty = true;
    }

    /// Release everything an in-flight press is holding, without completing any
    /// of it. The body of a [`PlatformEvent::PointerCancel`] that names no pointer;
    /// [`Self::cancel_named_pointer`] is that of one that does.
    ///
    /// This is [`PlatformEvent::MouseUp`]'s teardown with every commit taken
    /// out: no click, no drop, no `on_end`. The pairing is the point — a press
    /// that ends in a cancel and a press that ends in a release leave the app in
    /// the same state, and differ only in what they fired on the way. Each of
    /// the five things released below is something a `MouseUp` would otherwise
    /// have *finished*:
    ///
    /// - a pending element drag, which `MouseUp` turns into a click. This is the
    ///   one that matters most on a touchscreen: without it, a flick through a
    ///   list ends in a click on whichever row the finger started on.
    /// - an active element drag, which `MouseUp` drops. Cancelled the way
    ///   Escape cancels it — `ondragleave` on the target, `ondragend` on the
    ///   source, no `ondrop` — because a cancelled drag must not commit.
    /// - a pointer-capture [`Drag`](rinch_core::Drag), whose `on_end` is its
    ///   commit callback. `Drag::cancel` fires `on_cancel` instead, which is
    ///   exactly what the web backend does on its own `pointercancel`.
    /// - a scrollbar or text-selection drag, both of which are just released.
    /// - the `:active` style, which would otherwise stick to an element the
    ///   finger has stopped pressing.
    ///
    /// Returns whether anything was released, so a cancel that finds nothing in
    /// flight — the common case, since most gestures start over an element that
    /// is not draggable — costs no repaint.
    pub(super) fn cancel_pointer_interaction(&mut self, vp_w: f32, vp_h: f32) -> bool {
        let mut released = false;

        // Scoped to the document this input stream belongs to, like every other
        // `end_drag` call site: a cancel in one document must not tear down a
        // drag-select another `RinchApp` on this thread is still holding
        // (issue #139).
        #[cfg(feature = "windowing")]
        crate::editor::end_drag(self.input_doc());

        released |= self.release_press_gestures(vp_w, vp_h, None);
        self.forget_press_pointers();

        // The pointer-capture drag's counterpart to the `finish_drag` on
        // `MouseUp`. A no-op when none is active.
        rinch_core::Drag::cancel();

        // Clear `:active`, and — as on `MouseUp` — don't count it as a reason to
        // redraw: the dirty state it leaves is batched by `AboutToWait`.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().update_active(None);
        }

        released
    }

    /// End every press-armed gesture `RinchApp` itself holds, committing none
    /// of it: the part of [`Self::cancel_pointer_interaction`] that
    /// [`Self::heal_missed_release`] shares (issue #1028).
    ///
    /// - A pending element drag is discarded outright. `MouseUp` would have
    ///   read it as "the threshold was never crossed, so this was a click" —
    ///   the reading a cancel exists to prevent.
    /// - An active element drag is cancelled ([`Self::cancel_active_dnd`]):
    ///   `data-ondragleave` on the target, `data-ondragend` on the source, no
    ///   `data-ondrop`.
    /// - A scrollbar-thumb drag and a read-only text-selection drag are just
    ///   released; the selection itself is kept, as a release would keep it.
    /// - A range input's drag ends as its release does, with `onchange` if
    ///   it moved the value ([`Self::release_range_drag`]).
    /// - A render surface holding a press hears it cancelled
    ///   ([`Self::release_surface_captures`]; `pressing` limits that to one
    ///   pointer's).
    ///
    /// Returns whether anything was in flight.
    pub(super) fn release_press_gestures(
        &mut self,
        vp_w: f32,
        vp_h: f32,
        pressing: Option<u64>,
    ) -> bool {
        // A double click armed by this press is no double click now (#3341).
        self.dblclick_press = None;
        // Nor does a click held for its release run (#3873).
        self.held_link_click = None;
        self.forget_press_target();
        let mut released = self.pending_drag.take().is_some();
        released |= self.cancel_active_dnd(vp_w, vp_h);
        released |= self.scrollbar_drag.take().is_some();
        released |= self.release_range_drag();
        released |= std::mem::take(&mut self.text_selecting);
        released |= self.release_field_select();
        released |= self.release_surface_captures(pressing);
        released
    }

    // ── Drag-and-drop helpers ─────────────────────────────────────────────

    /// The draggable a press at `(x, y)` is on. An IFC's text is hit as its
    /// root, so the walk starts where the click walk starts, at the text node
    /// under the glyphs (`event_target_at`): an inline `<span draggable>` or
    /// `<a draggable>` in a paragraph is on the way, as Chrome starts its drag
    /// (#2233).
    pub(super) fn draggable_at(&self, x: f32, y: f32) -> Option<u64> {
        let d = self.doc.as_ref()?.borrow();
        let hit = self.shared_hit(&d, x, y)?;
        let from = self.shared_event_target(&d, x, y).unwrap_or(hit);
        Self::find_draggable(&d.tree, from)
    }

    /// Walk up from `hit_id` looking for a `draggable="true"` attribute.
    /// Returns the node ID of the first draggable ancestor (or self).
    pub(crate) fn find_draggable(tree: &rinch_dom::NodeTree, hit_id: u64) -> Option<u64> {
        let mut current = Some(hit_id);
        while let Some(nid) = current {
            if let Some(node) = tree.get(nid) {
                if node.attributes().get("draggable") == Some("true") {
                    return Some(nid);
                }
                current = node.parent;
            } else {
                break;
            }
        }
        None
    }

    /// Walk up from `hit_id` looking for a `data-ondrop` attribute.
    /// Returns the node ID of the first drop target ancestor (or self).
    pub(crate) fn find_drop_target(tree: &rinch_dom::NodeTree, hit_id: u64) -> Option<u64> {
        let mut current = Some(hit_id);
        while let Some(nid) = current {
            if let Some(node) = tree.get(nid) {
                if node.attributes().contains_key("data-ondrop") {
                    return Some(nid);
                }
                current = node.parent;
            } else {
                break;
            }
        }
        None
    }

    /// Dispatch a drag event attribute with ClickContext set to cursor position
    /// and target element bounds. Used for `data-ondragover` where handlers need
    /// to know the cursor position relative to the target.
    pub(crate) fn dispatch_drag_attr_with_context(
        doc: &Rc<RefCell<RinchDocument>>,
        node_id: u64,
        attr: &str,
        cursor_x: f32,
        cursor_y: f32,
    ) {
        let handler_info = {
            let d = doc.borrow();
            let mut current = Some(node_id);
            let mut found = None;
            while let Some(nid) = current {
                if let Some(node) = d.tree.get(nid) {
                    // A stale attribute must not stop the walk — see the note
                    // on the `data-onenter` walk (issue #141).
                    if let Some(val) = node.attributes().get(attr) {
                        if let Some(id) = val
                            .parse::<usize>()
                            .ok()
                            .filter(|&id| events::has_click_handler(events::EventHandlerId(id)))
                        {
                            // The box the element is *painted* in, exactly as
                            // the click path reports it — a hand-rolled
                            // parent-chain sum composed no transform and made
                            // no `position: fixed` exception (#203).
                            let (ax, ay, aw, ah) = painted_element_box(&d.tree, nid);
                            found = Some((id, ax, ay, aw, ah));
                        }
                        break;
                    }
                    current = node.parent;
                } else {
                    break;
                }
            }
            found
        };
        if let Some((id, elem_x, elem_y, elem_w, elem_h)) = handler_info {
            events::set_click_context(events::ClickContext {
                mouse_x: cursor_x,
                mouse_y: cursor_y,
                element_x: elem_x,
                element_y: elem_y,
                element_width: elem_w,
                element_height: elem_h,
                text_hit: events::TextHitInfo::default(),
                viewport_width: 0.0,
                viewport_height: 0.0,
                button: events::MouseButton::Left,
                modifiers: events::ModifierState::default(),
            });
            events::dispatch_event(events::EventHandlerId(id));
        }
    }

    /// Dispatch a drag event attribute (data-ondragstart, data-ondrop, etc.)
    /// by walking up from `node_id` looking for the specified attribute.
    pub(crate) fn dispatch_drag_attr(doc: &Rc<RefCell<RinchDocument>>, node_id: u64, attr: &str) {
        let handler_id = {
            let d = doc.borrow();
            let mut current = Some(node_id);
            let mut found = None;
            while let Some(nid) = current {
                if let Some(node) = d.tree.get(nid) {
                    // A stale attribute must not stop the walk — see the note
                    // on the `data-onenter` walk (issue #141).
                    if let Some(id) = node
                        .attributes()
                        .get(attr)
                        .and_then(|v| v.parse::<usize>().ok())
                        .filter(|&id| events::has_click_handler(events::EventHandlerId(id)))
                    {
                        found = Some(id);
                        break;
                    }
                    current = node.parent;
                } else {
                    break;
                }
            }
            found
        };
        if let Some(id) = handler_id {
            events::dispatch_event(events::EventHandlerId(id));
        }
    }

    /// The pointer, now at `cursor`, has moved far enough from a pending
    /// drag's press: start dragging the draggable at the press point. `false`
    /// when there is none; the press then starts no drag any more, and its
    /// release still clicks what it clicks.
    ///
    /// Looked up now, on a laid-out document, as Chrome 159 does (measured),
    /// and not remembered from the press. The press may have blurred a field
    /// whose `onchange` rebuilt the card under the pointer: the new card is
    /// dragged. A card removed for good uncovers what it was in, one no longer
    /// `draggable` passes the drag to a draggable around it, and one that
    /// became disabled still drags. A grip shown only while its row is hovered
    /// is found in a rebuilt row too ([`Self::settle_hover_for_drag`]).
    pub(super) fn start_dom_drag(
        &mut self,
        cursor: (f32, f32),
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        let EventCx {
            vp_w,
            vp_h,
            scale_factor,
            ..
        } = cx;
        if self.has_pending_layout() {
            self.resolve_and_repaint(vp_w, vp_h);
            actions.push(AppAction::RequestRedraw);
        }
        let Some(press) = self.pending_drag.as_ref().map(|p| p.mousedown_pos) else {
            return false;
        };
        self.settle_hover_for_drag(press, (vp_w, vp_h), actions);
        let Some(pending) = &mut self.pending_drag else {
            return false;
        };
        pending.may_drag = false;
        let clicked = pending.clicked;
        let Some(node_id) = self.draggable_at(press.0, press.1) else {
            if clicked {
                // Its release has nothing left to do.
                self.pending_drag = None;
            }
            return false;
        };
        self.pending_drag = None;

        // Capture snapshot and compute anchor
        self.activate_drag(node_id, press, cursor, scale_factor);

        // Fire ondragstart handler, its click context the press point and the
        // source's painted box (#2154): a source that draws its own ghost
        // keeps the point it was grabbed at under the pointer.
        if let Some(doc) = &self.doc {
            let (ex, ey, ew, eh) = {
                let d = doc.borrow();
                crate::app::hit_testing::painted_element_box(&d.tree, node_id)
            };
            events::set_click_context(events::ClickContext {
                mouse_x: press.0,
                mouse_y: press.1,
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
        true
    }

    /// Transition from pending drag to active drag: capture snapshot and set
    /// up the active drag state.
    pub(crate) fn activate_drag(
        &mut self,
        node_id: u64,
        mousedown_pos: (f32, f32),
        cursor: (f32, f32),
        scale_factor: f64,
    ) {
        let Some(doc) = &self.doc else { return };

        // Computed up-front, once: both snapshot blocks below may be compiled
        // in the same build (desktop software + embed carries both painters).
        let anchor = {
            let d = doc.borrow();
            // Where in the dragged node the press landed, in the node's own
            // space. A painted origin subtracted from the pointer would be the
            // wrong unit inside a `scale()` ancestor (#203).
            //
            // `1.0`, not `scale_factor`: `mousedown_pos` is a `PlatformEvent`
            // pointer position, which is logical (#299). The `paint_subtree`
            // calls below deliberately keep `scale_factor` — they rasterise the
            // drag ghost, which is a picture and belongs in device pixels — so
            // the two adjacent scale arguments genuinely differ. The ghost's
            // translate (`cursor - anchor`) is therefore logical and is scaled
            // up at paint time; see `build_scene` / `build_pixels`.
            rinch_dom::paint::point_in_painted_box(
                &d.tree,
                node_id,
                1.0,
                mousedown_pos.0 as f64,
                mousedown_pos.1 as f64,
            )
            .map(|(lx, ly)| (lx as f32, ly as f32))
            .unwrap_or((0.0, 0.0))
        };

        // What the ghost covers around its origin, in device pixels, measured
        // once for the whole drag (#173): what its subtree paints, or `None`
        // where that cannot be bounded (a `fixed` or `sticky` descendant).
        // Such a ghost is drawn clipped to its own box as drawn (through its
        // own transform) on both renderers, so its damage is that box rather
        // than the whole surface on every frame (#3065).
        #[cfg(any(
            feature = "gpu-renderer",
            feature = "android-gpu",
            feature = "embed",
            software_shell
        ))]
        let (ghost_clip, ghost_reach) = {
            let d = doc.borrow();
            let node = d.tree.get(node_id);
            let (w, h) = node.map_or((1.0, 1.0), |n| {
                (
                    (n.layout.width as f64 * scale_factor).ceil().max(1.0),
                    (n.layout.height as f64 * scale_factor).ceil().max(1.0),
                )
            });
            let ghost_box = peniko::kurbo::Rect::new(0.0, 0.0, w, h);
            // The box as `paint_subtree` draws it, through the root's own
            // transform: an unbounded ghost is clipped to that, not to the
            // untransformed box, which cut a rotated or scaled one short.
            let ghost_clip = node.map_or(ghost_box, |n| {
                let identity = peniko::kurbo::Affine::IDENTITY;
                rinch_dom::paint::compose_node_transform(n, 0.0, 0.0, scale_factor, identity)
                    .transform_rect_bbox(ghost_box)
                    .expand()
            });
            let reach = rinch_dom::paint::paint_subtree_bounds(&d.tree, node_id, scale_factor);
            (ghost_clip, reach)
        };

        #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
        let snapshot = {
            let mut painter = VelloPainter::new();
            // Grey text: the ghost is appended at the pointer's fractional
            // translate, off the subpixel grid (#2286 stage 3).
            painter.set_subpixel_text(false);
            let mut d = doc.borrow_mut();
            let d = &mut *d;
            // Its clips reach the frame's count through `append_scene`: an
            // unbounded layer must not count the whole plane.
            painter.set_tile_target(peniko::kurbo::Rect::new(
                0.0,
                0.0,
                d.tree.viewport.width as f64 * scale_factor,
                d.tree.viewport.height as f64 * scale_factor,
            ));

            if ghost_reach.is_none() {
                painter.push_clip(
                    peniko::Fill::NonZero,
                    peniko::kurbo::Affine::IDENTITY,
                    &rinch_dom::paint::painter::PaintShape::Rect(ghost_clip),
                );
            }
            rinch_dom::paint::paint_subtree(
                &d.tree,
                &mut painter,
                node_id,
                scale_factor,
                &mut d.font_cx,
                &mut d.layout_cx,
            );
            if ghost_reach.is_none() {
                painter.pop_layer();
            }
            painter
        };

        // What the ghost covers wherever it is drawn: its damage (#173), and
        // what the software pixmap holds as much of as the window can show.
        #[cfg(damage_frames)]
        let snapshot_bounds = ghost_reach.unwrap_or(ghost_clip);

        // The software pixmap holds everything the ghost draws, as the GPU
        // scene does (an outline or a shadow past the box, a scaled-up
        // transform), within a surface's width and height of the grab point
        // (#3065; `drag_ghost_software`). Only for a window that presents
        // with software: one the GPU presents draws the scene, and owes it.
        #[cfg(software_shell)]
        let snapshot_software = {
            use super::drag_ghost_software::{GhostRequest, SoftwareSnapshot};
            let request = GhostRequest {
                node_id,
                scale: scale_factor,
                reach: ghost_reach,
                clip: ghost_clip,
                // The grab point, logical, in the snapshot's device pixels
                // (`ActiveDrag::ghost_translate`).
                anchor: (
                    anchor.0 as f64 * scale_factor,
                    anchor.1 as f64 * scale_factor,
                ),
            };
            let mut snapshot = SoftwareSnapshot::owed(request);
            if !self.presents_gpu_frames {
                snapshot.paint_owed(doc);
            }
            snapshot
        };

        self.active_dnd = Some(ActiveDrag {
            node_id,
            #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
            snapshot,
            #[cfg(software_shell)]
            snapshot_software,
            #[cfg(damage_frames)]
            snapshot_bounds,
            anchor,
            cursor,
            over_target: None,
        });
        self.drag_auto_scroll_at = None;
        self.drag_hit_memo = None;
        // A drag starts with the built-in ghost visible, whatever the last one
        // left behind: a `suppress_drag_ghost` lasts exactly as long as its
        // own drag. Every ending resets it too (`end_active_dnd`); this is the
        // half that holds for an ending nobody has written yet (issue #333).
        // Before `data-ondragstart` fires, so a source that hides the ghost
        // there still does.
        events::reset_drag_ghost_visibility();
        // `data-drag-ghost="false"` on the source or an ancestor hides it
        // (#2091): an attribute a component sets at render, which a host
        // applying a sandboxed guest's DOM reads like any other, where the
        // guest's own `suppress_drag_ghost()` reaches nothing that paints.
        let no_ghost = self.doc.as_ref().is_some_and(|doc| {
            let d = doc.borrow();
            std::iter::successors(Some(node_id), |&id| d.tree.get(id).and_then(|n| n.parent))
                .filter_map(|id| d.tree.get(id))
                .find_map(|n| n.attributes().get("data-drag-ghost"))
                .is_some_and(|v| v.eq_ignore_ascii_case("false"))
        });
        if no_ghost {
            events::suppress_drag_ghost();
        }
        // The ghost appears now, not on the next move: `build_pixels` names
        // its rect as the frame's damage.
        self.scene_dirty = true;
    }
}

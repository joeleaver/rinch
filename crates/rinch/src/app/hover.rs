//! Hover: what is under the pointer, the enter and leave handlers, and
//! re-hovering a still pointer when the page moves under it.

use super::*;

impl RinchApp {
    /// Fire `data-onleave` and `data-onenter` (`onmouseleave` /
    /// `onmouseenter`) as the pointer moves onto `target`, as the DOM fires
    /// `mouseleave` and `mouseenter` (#2648): each element of the previous
    /// hover chain (`chain`, the old target and its ancestors) that is not
    /// over `target`'s chain leaves, innermost first, then each element of
    /// the new chain that was not in the old enters, outermost first, as
    /// Chrome 157 orders them. Moving between two inline elements in one
    /// paragraph leaves the first and enters the second; the paragraph,
    /// which holds both, hears neither.
    ///
    /// `chain` is kept here rather than walked from the tree's previous
    /// hovered node, which a removal clears: an element whose hovered child
    /// was re-rendered under a still pointer is not entered again. A left
    /// element that has gone from the tree has nothing to run. The handler
    /// ids are read before any runs, so a handler that changes the tree does
    /// not change who is told.
    pub(super) fn dispatch_enter_leave(
        doc: &Rc<RefCell<RinchDocument>>,
        chain: &mut Vec<u64>,
        target: Option<u64>,
    ) {
        let handlers = {
            let d = doc.borrow();
            let mut new_chain = Vec::new();
            let mut cur = target;
            while let Some(id) = cur {
                let Some(node) = d.tree.get(id) else { break };
                new_chain.push(id);
                cur = node.parent;
            }
            // A stale attribute claims nothing: disposing a scope frees its
            // handlers (issue #141) while the attribute stays on the node.
            let handler = |id: u64, attr: &str| {
                d.tree
                    .get(id)
                    .and_then(|n| n.attributes().get(attr))
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&h| events::has_click_handler(events::EventHandlerId(h)))
            };
            let mut handlers = Vec::new();
            // An element that left the document is not told (#2766), as in
            // Chrome: a detached one keeps its attributes and, until its
            // scope is disposed, its handlers.
            for &id in chain
                .iter()
                .filter(|&&id| !new_chain.contains(&id) && d.is_in_document(id))
            {
                handlers.extend(handler(id, "data-onleave"));
            }
            for &id in new_chain.iter().rev().filter(|id| !chain.contains(id)) {
                handlers.extend(handler(id, "data-onenter"));
            }
            *chain = new_chain;
            handlers
        };
        for id in handlers {
            events::dispatch_event(events::EventHandlerId(id));
        }
    }

    /// The hover half of a pointer at `(x, y)`, shared by a real move (the
    /// `MouseMove` arm) and a still pointer whose content moved under it
    /// ([`Self::rehover_still_pointer`], #2766): hit-test (through the
    /// event's shared hit), move `:hover` (`update_hover`, after
    /// `settle_detached_hover` re-anchors a hover whose node left the
    /// document), fire `onmouseleave`/`onmouseenter` on the difference
    /// ([`Self::dispatch_enter_leave`]), and work out the cursor. Records the
    /// geometry it hit-tested ([`Self::hover_epoch`]) and the cursor.
    pub(super) fn hover_at(&mut self, doc: &Rc<RefCell<RinchDocument>>, x: f32, y: f32) -> HoverAt {
        let (hovered, target, cursor, epoch) = {
            let d = doc.borrow();
            let h = self.shared_hit(&d, x, y);
            let target = self.shared_target(&d, x, y);
            let cursor = target
                .and_then(|id| d.tree.get(id))
                .map(|n| n.computed_style.cursor);
            let mut cs = cursor
                .as_ref()
                .map(cursor_value_to_style)
                .unwrap_or(rinch_platform::CursorStyle::Default);
            // `cursor: auto` is the I-beam over selectable text; a cursor the
            // element names wins (an `<a>`'s `pointer`), as in Chrome.
            if cursor == Some(rinch_dom::computed_style::CursorValue::Auto)
                && let Some(hit_id) = h
                && Self::selectable_at(&d.tree, hit_id, x, y).is_some()
            {
                cs = rinch_platform::CursorStyle::Text;
            }
            // Read before any handler runs: a handler's scroll moves it, and
            // must be looked at again.
            (h, target, cs, d.tree.geometry_epoch())
        };
        let changed = {
            let mut d = doc.borrow_mut();
            d.settle_detached_hover(&self.hover_chain);
            let mut hovered_changed = false;
            d.update_hover(target, &mut hovered_changed);
            hovered_changed || self.hover_chain.first().copied() != target
        };
        if changed {
            Self::dispatch_enter_leave(doc, &mut self.hover_chain, target);
        }
        self.hover_epoch = epoch;
        self.hover_cursor = Some(cursor);
        HoverAt {
            hovered,
            target,
            cursor,
            changed,
        }
    }

    /// Hit-test hover again at the pointer's last position when the frame
    /// moved what may be under it (#2766): a layout, a scroll, or the removal
    /// of the hovered element, under a mouse that did not move. Chrome does
    /// the same after a layout or scroll, so an element a layout slides under
    /// a resting pointer is entered, and one slid away from it is left.
    ///
    /// Run at `AboutToWait`, after the frame's layout. It asks nothing on a
    /// frame whose geometry did not move (`NodeTree::geometry_epoch` is
    /// what [`Self::hover_at`] last hit-tested, and the hovered element is
    /// still in the document), nor when the mouse is not in the window (a
    /// leave cleared hover, #2672), its last move was a finger's or a pen's,
    /// or a press holds the pointer ([`Self::pointer_captured`]: Chrome sends
    /// no boundary events to others while the pointer is captured). A press
    /// that may yet drag its draggable (`PendingDrag`) captures nothing in
    /// Chrome 159, which hovers what replaced the pressed row while the button
    /// is down; hover is then asked at the press point, where the drag will
    /// look for its draggable ([`Self::settle_hover_for_drag`]) — but not at
    /// a finger's (`PendingDrag::focus_waits`), which hovers nothing. After the
    /// release, the next `AboutToWait` looks again only if the geometry moved
    /// meanwhile, or a gesture showed a cursor of its own (a drag's grabbing
    /// hand, the text I-beam and a resize arrow clear `hover_cursor`, so
    /// hover's cursor is sent again). When the element under
    /// the pointer is the one hover already has, nothing else happens: no
    /// event, no restyle, no cursor, no frame. Otherwise `:hover` restyles,
    /// the leave and enter handlers run as for a real move, the cursor
    /// follows and the `title` tooltip restarts its rest on the new element.
    /// Answers whether the restyle or the handlers left a frame to draw.
    pub(super) fn rehover_still_pointer(
        &mut self,
        vp_w: f32,
        vp_h: f32,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        if !self.mouse_in_window || self.left_while_captured {
            return false;
        }
        let at = match &self.pending_drag {
            Some(pending) if pending.focus_waits => return false,
            Some(pending) if pending.may_drag => Some(pending.mousedown_pos),
            _ if self.pointer_captured() => return false,
            _ => self.cursor_pos,
        };
        let (Some((x, y)), Some(doc)) = (at, self.doc.clone()) else {
            return false;
        };
        // A drag, a text-selection drag or a resize handle showed a cursor of
        // its own: hover's is owed again.
        if !self.hover_is_stale(&doc.borrow()) && self.hover_cursor.is_some() {
            return false;
        }
        // On a borderless window's resize handle the pointer is over no
        // content, and the cursor is the resize arrow (the `MouseMove` arm).
        if let Some(props) = &self.window_props
            && props.borderless
            && props.resizable
            && let Some(inset) = props.resize_inset
            && let Some(dir) = detect_resize_edge(x, y, vp_w, vp_h, inset)
            && !self.scrollbar_thumb_beats_resize(dir, x, y)
        {
            return false;
        }
        // Defensive: `handle_event` already dropped the memo, and nothing in
        // `AboutToWait` hit-tests before this outside a drag (when this does
        // not run); but a memo kept across a tick could answer from a
        // transform the tick moved without moving the generation.
        self.hit_memo.set(None);
        let old_cursor = self.hover_cursor;
        let h = self.hover_at(&doc, x, y);
        if old_cursor != Some(h.cursor) {
            actions.push(AppAction::SetCursor(h.cursor));
        }
        if !h.changed {
            return false;
        }
        let tooltip_up = self.title_tooltip.shown.is_some();
        self.note_title_tooltip_move(h.target, x, y, rinch_core::timer::now());
        let tooltip_hidden = tooltip_up && self.title_tooltip.shown.is_none();
        (self.has_dirty_nodes() && self.resolve_and_repaint(vp_w, vp_h)) || tooltip_hidden
    }

    /// Whether what is under a resting pointer may have changed since hover
    /// last hit-tested: a box moved, or the hovered element left the document.
    fn hover_is_stale(&self, d: &RinchDocument) -> bool {
        d.tree.geometry_epoch() != self.hover_epoch
            || self
                .hover_chain
                .first()
                .is_some_and(|&id| !d.is_in_document(id))
    }

    /// Before a drag looks for its draggable at the press point `(x, y)`, on a
    /// laid-out document: hover what is there now, if the page changed since
    /// hover last looked. The press's `onchange` may have rebuilt the row
    /// under the pointer, and a grip shown only on `.row:hover` is not there
    /// to be found until the new row is hovered. Lays out at most once more,
    /// for what the new `:hover` changed. An ordinary drag start finds nothing
    /// moved, or the same element there by the hit test the drag needs anyway.
    /// Not for a finger, which hovers nothing.
    pub(super) fn settle_hover_for_drag(
        &mut self,
        (x, y): (f32, f32),
        (vp_w, vp_h): (f32, f32),
        actions: &mut Vec<AppAction>,
    ) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        if crate::render_surface::current_pointer(false).kind
            == crate::render_surface::SurfacePointerKind::Touch
            || !self.hover_is_stale(&doc.borrow())
        {
            return;
        }
        self.hover_at(&doc, x, y);
        if self.has_pending_layout() {
            self.resolve_and_repaint(vp_w, vp_h);
            actions.push(AppAction::RequestRedraw);
        }
    }

    /// The mouse left the window ([`PlatformEvent::MouseLeft`], #2672):
    /// nothing is under the pointer, as in Chrome, whose `:hover` clears and
    /// whose elements hear `mouseleave` when the mouse leaves the page. The
    /// hover chain empties (and the elements whose style reads `:hover`
    /// restyle), each element it held hears its `onmouseleave`, innermost
    /// first, and a render surface under the pointer hears `MouseLeave`.
    /// Before, only the `title` tooltip went, and an `a:hover` stayed lit
    /// until the pointer came back. `cursor_pos` keeps the last position,
    /// where a release or a cancelled surface press with no move between is
    /// placed. While a press holds the pointer the leave waits for it to end
    /// ([`Self::pointer_captured`]). Answers whether anything changed.
    pub(super) fn pointer_left_window(&mut self) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let mut changed = false;
        let mut hovered_changed = false;
        let restyle = {
            let mut d = doc.borrow_mut();
            // A hovered node removed this turn (or by a touch tap) must not
            // leave its ancestors `:hover` (#2766 review).
            d.settle_detached_hover(&self.hover_chain);
            d.update_hover(None, &mut hovered_changed)
        };
        if hovered_changed || !self.hover_chain.is_empty() {
            Self::dispatch_enter_leave(&doc, &mut self.hover_chain, None);
            changed = true;
        }
        changed |= restyle;
        // A surface holding a press keeps its pointer until the release
        // (`SurfaceEvent`'s capture note); otherwise the one under the
        // pointer is left.
        if self.surface_captures.is_empty()
            && let Some((sid, _)) = self.hovered_surface.take()
        {
            crate::render_surface::dispatch_surface_event(
                sid,
                crate::render_surface::SurfaceEvent::MouseLeave,
            );
            changed = true;
        }
        // An editor's link or image is no longer under the pointer.
        #[cfg(feature = "windowing")]
        {
            if crate::editor::link_hover_wanted() {
                crate::editor::set_link_hover(self.input_doc(), None);
            }
            if crate::editor::image_hover_wanted() {
                crate::editor::set_image_hover(self.input_doc(), None);
            }
        }
        changed
    }
}

/// What [`RinchApp::hover_at`] found under the pointer.
pub(super) struct HoverAt {
    /// The hit (the block, for an IFC's text): what render surfaces and the
    /// editor's link and image hover ask about.
    pub(super) hovered: Option<u64>,
    /// The element under the pointer, an inline one in a paragraph's text
    /// included (#2648): what `:hover`, the enter and leave handlers, the
    /// cursor and the `title` tooltip take.
    pub(super) target: Option<u64>,
    /// The cursor shape `target` asks for.
    pub(super) cursor: rinch_platform::CursorStyle,
    /// Whether the hover chain changed (leave and enter handlers ran).
    pub(super) changed: bool,
}

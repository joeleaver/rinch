//! Dispatching the `data-on*` mouse handlers: the target under a point,
//! the event's button and modifiers, and the handler call.

use super::*;

impl RinchApp {
    /// Map a platform mouse button onto the `rinch-core` button enum carried by
    /// [`events::ClickContext`].
    pub(super) fn core_button(button: MouseButton) -> events::MouseButton {
        match button {
            MouseButton::Left => events::MouseButton::Left,
            MouseButton::Right => events::MouseButton::Right,
            MouseButton::Middle => events::MouseButton::Middle,
        }
    }

    /// Snapshot the live platform modifier state as the core
    /// [`events::ModifierState`] stored in [`events::ClickContext`].
    pub(super) fn modifier_state(&self) -> events::ModifierState {
        events::ModifierState {
            shift: self.modifiers.shift,
            ctrl: self.modifiers.ctrl,
            alt: self.modifiers.alt,
            meta: self.modifiers.meta,
        }
    }

    /// Hit-test `(x, y)`, walk up for `attr`, set the [`events::ClickContext`]
    /// (cursor + target bounds + button + modifiers), and dispatch the handler.
    ///
    /// Additive notification used for `data-onmousedown`/`data-onmouseup`/
    /// `data-onmousemove`. It never consumes the event, so it is safe to call at
    /// the top of the MouseDown/MouseUp/MouseMove arms before the existing
    /// click/drag/scroll logic (which may early-return).
    ///
    /// `bar` is the scroller whose scrollbar the event is on, if it is on one
    /// ([`Self::scrollbar_at`]): the event is that scroller's then, not the
    /// content's the bar is painted over (Chrome 159; #3996). Answers whether a
    /// handler ran.
    pub(super) fn dispatch_mouse_attr(
        &self,
        attr: &str,
        bar: Option<u64>,
        (x, y): (f32, f32),
        button: events::MouseButton,
        (vp_w, vp_h): (f32, f32),
    ) -> bool {
        // The element under the pointer, an inline one in a paragraph's
        // text included (#2648).
        let hit = bar.or_else(|| self.move_target(x, y));
        self.dispatch_mouse_attr_at(attr, hit, x, y, button, vp_w, vp_h)
    }

    /// The hit test for `(x, y)` in `d`, shared by every consumer of the event
    /// being handled (update-path audit F2.1 for a pointer move, #908 for a press).
    ///
    /// A left press asks "what is under the pointer" of the `data-onmousedown`
    /// dispatch, the editor, the focus claim, the draggable search, and each phase
    /// of the click — a toolbar press over a focused editor ran nine hit tests of
    /// one tree at one point, where the answer can only change when the tree does.
    /// The memo holds the last answer with the document and the hit cache's
    /// generation it was computed at; a generation that has moved since — a handler
    /// that mutated the document, a layout, a scroll — re-tests, so the answer is
    /// always the one a fresh [`hit_test`] would give.
    ///
    /// The generation is what the hit cache itself trusts, and one input is known
    /// to move without it: a transition or animation tick writes a `transform` into
    /// `computed_style` without bumping it (the hit cache keys its *contents* by
    /// `HitStyleKey`, which holds whether a transform is `none`, not its
    /// value). So the memo never outlives the event it was filled in:
    /// `handle_event` drops it on entry. The ticks run inside
    /// `handle_event(AboutToWait)` and nothing in that arm hit-tests, so no answer
    /// from before a tick is ever reused. A hit test added after the ticks there
    /// would have to drop the memo first.
    pub(crate) fn shared_hit(&self, d: &RinchDocument, x: f32, y: f32) -> Option<u64> {
        let doc_key = d.doc_key();
        let generation = d.tree.hit_cache.generation();
        let (xb, yb) = (x.to_bits(), y.to_bits());
        if let Some(m) = self.hit_memo.get()
            && m.doc_key == doc_key
            && m.generation == generation
            && m.x == xb
            && m.y == yb
        {
            return m.hit;
        }
        let hit = hit_test(&d.tree, x, y);
        // The hit test itself invalidates nothing, so the generation read
        // before it still describes the tree it answered for.
        self.hit_memo.set(Some(HitMemo {
            doc_key,
            generation,
            x: xb,
            y: yb,
            hit,
            target: None,
        }));
        hit
    }

    /// The element a pointer event at `(x, y)` targets: [`Self::shared_hit`]
    /// refined to the inline element under the point
    /// (`hit_testing::element_of_target`, #2648),
    /// shared within the event as the hit is. `:hover`, `:active`, the
    /// cursor, `mouseenter`/`mouseleave`, the `data-onmouse*` handlers,
    /// `oncontextmenu`, `onwheel`, the `title` tooltip and press focus take
    /// it; what asks about the block's text (selection, the editor, render
    /// surfaces, scrolling) keeps the hit.
    pub(crate) fn shared_target(&self, d: &RinchDocument, x: f32, y: f32) -> Option<u64> {
        let hit = self.shared_hit(d, x, y)?;
        let target = self.shared_event_target(d, x, y)?;
        Some(super::hit_testing::element_of_target(&d.tree, hit, target))
    }

    /// Where the click and drag walks start for a pointer event at `(x, y)`:
    /// [`Self::shared_hit`] refined by `hit_testing::event_target_at` (the text node
    /// under the glyphs, or the inline element whose padding is under the
    /// point), else the hit. Shared within the event as the hit is, so a
    /// press asks `event_target_at` once however many of its paths want
    /// the answer (#2647: three did, each measuring the paragraph's
    /// elements again).
    pub(crate) fn shared_event_target(&self, d: &RinchDocument, x: f32, y: f32) -> Option<u64> {
        let hit = self.shared_hit(d, x, y)?;
        // `shared_hit` left the memo describing this point, tree and hit.
        let memo = self.hit_memo.get();
        if let Some(target) = memo.and_then(|m| m.target) {
            return target;
        }
        let target = Some(super::hit_testing::event_target_at(&d.tree, hit, x, y).unwrap_or(hit));
        if let Some(mut m) = memo {
            m.target = Some(target);
            self.hit_memo.set(Some(m));
        }
        target
    }

    /// [`Self::shared_target`] against this app's own document.
    pub(super) fn move_target(&self, x: f32, y: f32) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        self.shared_target(&doc.borrow(), x, y)
    }

    /// [`Self::shared_hit`] against this app's own document (only the
    /// software-shell damage tests use it).
    #[cfg(all(test, software_shell))]
    pub(super) fn move_hit(&self, x: f32, y: f32) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        self.shared_hit(&doc.borrow(), x, y)
    }

    /// The live handler `attr` names on `hit` or the nearest element around it
    /// that has the attribute, and that element.
    pub(super) fn mouse_attr_handler(&self, attr: &str, hit: Option<u64>) -> Option<(usize, u64)> {
        let d = self.doc.as_ref()?.borrow();
        let mut current = hit;
        while let Some(nid) = current {
            let node = d.tree.get(nid)?;
            // A stale attribute must not stop the walk — see the note
            // on the `data-onenter` walk (issue #141).
            if let Some(val) = node.attributes().get(attr) {
                return val
                    .parse::<usize>()
                    .ok()
                    .filter(|&id| events::has_click_handler(events::EventHandlerId(id)))
                    .map(|id| (id, nid));
            }
            current = node.parent;
        }
        None
    }

    /// [`Self::dispatch_mouse_attr`] for a hit test the caller already ran.
    /// Answers whether a handler ran.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_mouse_attr_at(
        &self,
        attr: &str,
        hit: Option<u64>,
        x: f32,
        y: f32,
        button: events::MouseButton,
        vp_w: f32,
        vp_h: f32,
    ) -> bool {
        let Some(doc) = &self.doc else { return false };
        let Some((id, node)) = self.mouse_attr_handler(attr, hit) else {
            return false;
        };
        // The box the element is *painted* in, exactly as the click path
        // reports it — a hand-rolled parent-chain sum composed no transform
        // and made no `position: fixed` exception (#203).
        let (elem_x, elem_y, elem_w, elem_h) = painted_element_box(&doc.borrow().tree, node);
        events::set_click_context(events::ClickContext {
            mouse_x: x,
            mouse_y: y,
            element_x: elem_x,
            element_y: elem_y,
            element_width: elem_w,
            element_height: elem_h,
            text_hit: events::TextHitInfo::default(),
            viewport_width: vp_w,
            viewport_height: vp_h,
            button,
            modifiers: self.modifier_state(),
        });
        events::dispatch_event(events::EventHandlerId(id));
        true
    }
}

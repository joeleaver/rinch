//! What a press reaches: the focus it claims, the `oncontextmenu` handler
//! it fires, and the ancestors a click bubbles through.

use super::*;

impl RinchApp {
    /// The focus half of a pointer press, for **every** button: move
    /// `:focus` (and with it the keyboard focus ring), and move or release the arbiter's
    /// generic-node claim — the answer [`Self::resolve_click_focus`] gives.
    /// `primary` also sets `:active`, which is the primary button's alone.
    /// `bar` is the scroller whose scrollbar the press is on, if it is on one:
    /// see [`Self::press_focus_at`].
    ///
    /// A browser's mousedown focuses the nearest focusable ancestor of the hit
    /// node whatever the button (Chrome 153, measured: a right or middle press
    /// on a `tabindex="-1"` item inside a focused `tabindex="0"` listbox
    /// focuses the item). The right/middle path used to run none of this, so
    /// its release check in `handle_click_with_button` let go of the listbox
    /// and nothing took the keyboard (issue #452). Running the one claim on
    /// both paths is what makes that check agree with the press by
    /// construction.
    pub(super) fn claim_press_focus(&mut self, x: f32, y: f32, primary: bool, bar: Option<u64>) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        // The hit and the focus target it resolves to, in one
        // borrow: the walk starts where the hit test lands, so
        // re-borrowing between them buys nothing. The policy is
        // `resolve_click_focus`, which `handle_click`'s release
        // check also asks — one press, one answer (issue #316).
        let (pressed, press_focus, focus_dom_target) = {
            let d = doc.borrow();
            let (press_focus, pressed) = self.press_focus_at(&d, x, y, bar);
            // Where the DOM `:focus` state goes. The outer
            // `Option` is *whether to touch it at all*: a
            // `data-nofocus` press moves no focus, so it must not
            // clear the ring either (issue #312). The inner one is
            // where it lands: only ever on what takes the keyboard, so
            // never on a disabled control (issue #315), which
            // `resolve_click_focus` passes by, nor on a plain element.
            // An editor has the keyboard without `:focus`, as after a press in
            // its text.
            let dom_target = match press_focus {
                PressFocus::Preserve => None,
                PressFocus::Node(nid) if Self::editor_at_node(&d, nid) => Some(None),
                PressFocus::Node(nid) | PressFocus::Control(nid) => Some(Some(nid)),
                // What had the focus is blurred and nothing takes it (#3996),
                // but for a render surface, which takes the keyboard, and a
                // `contenteditable` that is no rich-text editor.
                PressFocus::Release => Some(
                    self.shared_hit(&d, x, y)
                        .and_then(|hit| Self::find_render_surface_at_full(&d.tree, hit, x, y))
                        .map(|(_, surface, ..)| surface)
                        .or_else(|| Self::editing_host_at(&d.tree, pressed)),
                ),
            };
            (pressed, press_focus, dom_target)
        };
        // The arbiter-held generic node (issue #228). A press that
        // resolves anywhere other than it moves or releases the
        // claim right here, so paths that return before
        // `handle_click` (pending drag, no hit) can't strand an
        // invisible, still-Enter-activatable claim.
        let node_claim = match self.focus_target {
            FocusTarget::Node(fid) => Some(fid),
            _ => None,
        };
        // The keyboard focus ring drops only with the focus (#3750):
        // `update_focus` clears it on the node it leaves. A press on the
        // node that already has the focus (or inside it), or one that
        // moves no focus (`data-nofocus`), keeps the ring, as Chrome
        // 159 does: Blink's `:focus-visible` is live,
        // `!last_focus_from_mouse || had_keyboard_event`, and only a
        // focus change of type `kMouse` touches either (see
        // `focus_modality.rs`). Measured with trusted input: Tab to a
        // button, then a left, right or middle press on it or on a span
        // inside it, keeps the ring; a press on a prevented `<div>`
        // keeps it; a press on a focused checkbox's label drops it (the
        // press moves the focus off the input first).
        // The popup a press before this one was in is left without a focus
        // moving, if nothing had the focus: told below.
        let mut left_unfocused = false;
        {
            let mut d = doc.borrow_mut();
            // :active applies while the primary button is pressed —
            // and only that button, as in a browser. Nothing is for a
            // press on a scrollbar (Chrome 159).
            if primary {
                d.update_active(pressed.filter(|_| bar.is_none()));
            }
            // :focus goes to the nearest focusable the press is in
            // (and persists after the release), to nothing where there
            // is none, and stays where it was for a `data-nofocus` press.
            if let Some(target) = focus_dom_target {
                d.update_focus(target);
            }
            // Tab goes on from here while nothing has the keyboard. What
            // takes it below clears this (`set_focus_target_deferred`). A
            // `data-nofocus` press leaves it as it leaves the focus.
            if focus_dom_target.is_some() || bar.is_some() {
                d.tree.interaction.tab_start = pressed;
            }
            if let Some(target) = focus_dom_target {
                let now = pressed
                    .filter(|_| target.is_none() && matches!(press_focus, PressFocus::Release));
                let before = std::mem::replace(&mut d.tree.interaction.unfocused_press, now);
                left_unfocused = before.is_some()
                    && before != now
                    && now.is_some()
                    && self.focus_target == FocusTarget::None;
            }
        }
        // No outstanding doc borrow from here on: the arbiter's
        // teardown re-borrows, and the callbacks it defers are user
        // code that may mutate the DOM.
        match press_focus {
            // The press declined to move focus (issue #312): the
            // current owner keeps the keyboard — editor, input,
            // surface or node alike — and the click still fires from
            // `handle_click` below. This is the
            // `preventDefault()`-on-mousedown escape hatch, which
            // desktop had no equivalent of.
            PressFocus::Preserve => {}
            // Re-press inside the already-focused node: nothing to
            // do, the claim and its state stay put.
            PressFocus::Node(nid) if node_claim == Some(nid) => {}
            // What the press is on in a node view focuses nothing itself: the
            // editor takes the keyboard, its selection where it was (#3980).
            #[cfg(feature = "windowing")]
            PressFocus::Node(nid) if Self::editor_at_node(&doc.borrow(), nid) => {
                if self.focus_target != FocusTarget::Editor(nid) {
                    self.focus_from_press(nid);
                    if let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), nid) {
                        handle.spell_user_focus();
                    }
                }
            }
            PressFocus::Node(nid) => {
                let (_, work) = self.set_focus_target_deferred(FocusTarget::Node(nid));
                Self::fire_focus_work(work);
                self.notify_node_focus_gained(nid);
            }
            // The control whose own scrollbar is pressed (a `<textarea>`): no
            // click follows to claim it, so it takes the keyboard here, its
            // selection and its scroll offset where they were.
            PressFocus::Control(nid) if bar.is_some() => {
                if !matches!(
                    self.focus_target,
                    FocusTarget::Input(id) | FocusTarget::Node(id) if id == nid
                ) {
                    self.focus_from_press(nid);
                    if self.focused_input_node_id == Some(nid) {
                        self.spell_user_focus(nid);
                    }
                }
            }
            PressFocus::Control(_) | PressFocus::Release if node_claim.is_some() => {
                self.set_focus_target(FocusTarget::None);
            }
            PressFocus::Control(_) | PressFocus::Release => {}
        }
        if left_unfocused {
            rinch_core::notify_focus_moved(self.doc_key());
        }
    }

    /// What the press at `(x, y)` focuses, and the element that answer is about:
    /// the one pressed, an inline one in a paragraph's text included (#2648).
    ///
    /// A press on a scrollbar is on `bar`, its scroller, whatever content the bar
    /// is painted over. It focuses the scroller or the nearest focusable around
    /// it; where there is none it moves no focus, unlike a press on content that
    /// focuses nothing: the field, button or editor that has the keyboard keeps
    /// it (Chrome 159, any button, overlay scrollbars or not; #3980).
    ///
    /// The caller passes `bar` rather than this looking for it: a press asks
    /// `find_scrollbar_hit` once for all it decides, and that is a walk.
    fn press_focus_at(
        &self,
        d: &RinchDocument,
        x: f32,
        y: f32,
        bar: Option<u64>,
    ) -> (PressFocus, Option<u64>) {
        let pressed = bar.or_else(|| self.shared_target(d, x, y));
        let focus = match Self::resolve_click_focus(&d.tree, pressed) {
            PressFocus::Release if bar.is_some() => PressFocus::Preserve,
            focus => focus,
        };
        (focus, pressed)
    }

    /// The outermost element that makes `node` editable by `contenteditable`,
    /// which a press inside focuses in a browser.
    fn editing_host_at(tree: &rinch_dom::NodeTree, node: Option<u64>) -> Option<u64> {
        let editable = |nid: &u64| {
            tree.get(*nid)
                .and_then(|n| n.attributes().get("contenteditable"))
                .is_some_and(|v| !v.eq_ignore_ascii_case("false"))
        };
        std::iter::successors(node, |&nid| tree.get(nid)?.parent)
            .filter(editable)
            .last()
    }

    /// The scrollbar a pointer event at `(x, y)` is on.
    pub(super) fn scrollbar_at(&self, x: f32, y: f32) -> Option<ScrollbarHit> {
        find_scrollbar_hit(&self.doc.as_ref()?.borrow().tree, x, y)
    }

    /// `bar`, the scrollbar the press at `(x, y)` is on, once the press's
    /// `data-onmousedown` ran: `None` when the handler took its scroller away.
    /// Such a press does nothing more, neither to what is behind the bar nor to
    /// what replaced the scroller, neither of which was pressed. A scroller the
    /// handler only moved (a window brought to the front) is still there.
    pub(super) fn scrollbar_after_handler(
        &self,
        bar: &ScrollbarHit,
        (x, y): (f32, f32),
    ) -> Option<ScrollbarHit> {
        self.scrollbar_at(x, y)
            .filter(|now| now.node_id == bar.node_id)
    }

    /// Whether `nid` is the container of an editor of this document.
    #[cfg(feature = "windowing")]
    fn editor_at_node(doc: &RinchDocument, nid: u64) -> bool {
        crate::editor::editor_for_doc(doc.doc_key(), nid).is_some()
    }

    /// Without windowing there is no rich-text editor on desktop.
    #[cfg(not(feature = "windowing"))]
    fn editor_at_node(_doc: &RinchDocument, _nid: u64) -> bool {
        false
    }

    /// The `:active` half alone, for a primary press whose focus waits.
    pub(super) fn press_active(&mut self, x: f32, y: f32) {
        if let Some(doc) = &self.doc {
            let hit = self.shared_target(&doc.borrow(), x, y);
            doc.borrow_mut().update_active(hit);
        }
    }

    /// The live `data-oncontextmenu` nearest `hit_id` on its ancestor chain:
    /// its handler id and the box it is painted in. The walk stops at the first
    /// element carrying the attribute; a stale one claims nothing.
    pub(super) fn oncontextmenu_handler_at(
        doc: &Rc<RefCell<RinchDocument>>,
        hit_id: u64,
    ) -> Option<(usize, f32, f32, f32, f32)> {
        let d = doc.borrow();
        let mut current = Some(hit_id);
        let mut found = None;
        while let Some(nid) = current {
            if let Some(node) = d.tree.get(nid) {
                // A stale attribute must not stop the walk — see the note
                // on the `data-onenter` walk (issue #141).
                if let Some(val) = node.attributes().get("data-oncontextmenu") {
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
    }

    /// Run a `data-oncontextmenu` handler found by
    /// [`Self::oncontextmenu_handler_at`], with the click context it reads.
    pub(super) fn fire_oncontextmenu(
        (id, elem_x, elem_y, elem_w, elem_h): (usize, f32, f32, f32, f32),
        x: f32,
        y: f32,
        viewport_width: f32,
        viewport_height: f32,
        modifiers: events::ModifierState,
    ) {
        events::set_click_context(events::ClickContext {
            mouse_x: x,
            mouse_y: y,
            element_x: elem_x,
            element_y: elem_y,
            element_width: elem_w,
            element_height: elem_h,
            text_hit: events::TextHitInfo::default(),
            viewport_width,
            viewport_height,
            button: events::MouseButton::Right,
            modifiers,
        });
        events::dispatch_event(events::EventHandlerId(id));
    }

    /// Build an absolute-positioned ancestor chain for `hit_id`, from immediate
    /// parent (index 0) out to the document root.
    ///
    /// Used by [`events::set_click_ancestors`] before dispatching click handlers
    /// so handlers can convert click coords into an arbitrary ancestor's frame
    /// (see [`events::find_click_ancestor`]).
    ///
    /// Each ancestor reports the box it is *painted* in, the same rect
    /// `ClickContext::element_x` carries — a handler subtracting an ancestor's
    /// origin from `mouse_x` is doing the arithmetic that only works if the two
    /// agree. The accumulating root→hit sum this replaces was O(depth) rather
    /// than O(depth²), but it composed no transform and had no `position:
    /// fixed` exception (#203); a chain is short, so the exact walk is cheap
    /// enough to be worth the agreement.
    pub(crate) fn collect_click_ancestors(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
    ) -> Vec<events::AncestorBounds> {
        // Chain from hit upward: [hit, parent, grandparent, ..., root]
        let mut chain: Vec<u64> = Vec::new();
        let mut cur = Some(hit_id);
        while let Some(nid) = cur {
            chain.push(nid);
            cur = tree.get(nid).and_then(|n| n.parent);
        }
        if chain.len() <= 1 {
            return Vec::new();
        }

        // Index 0 is the immediate parent of the hit element, so skip the hit
        // itself; the chain is already ordered outward from it.
        chain
            .iter()
            .skip(1)
            .filter_map(|&nid| {
                let n = tree.get(nid)?;
                let (x, y, width, height) = painted_element_box(tree, nid);
                Some(events::AncestorBounds {
                    tag: n.tag().unwrap_or("").to_string(),
                    id: n
                        .attributes()
                        .get("id")
                        .map(str::to_owned)
                        .unwrap_or_default(),
                    class: n
                        .attributes()
                        .get("class")
                        .map(str::to_owned)
                        .unwrap_or_default(),
                    x,
                    y,
                    width,
                    height,
                })
            })
            .collect()
    }
}

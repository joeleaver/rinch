//! Activating the focused node from the keyboard (Enter and Space), and
//! whether a stored focus target is still live.

use super::*;

impl RinchApp {
    /// Whether the generic node currently holding the keyboard is a
    /// `<select>` — the one focusable whose Enter/Space/Alt+Down opens a popup
    /// instead of dispatching a `data-rid` (issue #314).
    pub(crate) fn focused_node_is_select(&self) -> bool {
        let FocusTarget::Node(id) = self.focus_target else {
            return false;
        };
        self.doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().tree.get(id).and_then(|n| n.tag()) == Some("select"))
    }

    /// Enter/Space on a keyboard-focused generic node (issue #228): dispatch
    /// the click handler of the nearest ancestor-or-self carrying a **live**
    /// `data-rid` (the same liveness probe as the pointer path,
    /// `rinch_dom::live_click_handler` — a freed handler must not swallow the
    /// key), stopping at a disabled form control as a click does, with a
    /// `ClickContext` synthesized from the handler node's absolute rect, cursor
    /// at its center. A node with no such handler is a quiet no-op.
    ///
    /// Answers whether there was something to activate
    /// (`RinchApp::key_down_unused`, #3075).
    pub(super) fn activate_focused_node(&mut self, node_id: u64, vp_w: f32, vp_h: f32) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        // A focused `<select>` opens its own popup (issue #314). Without this
        // the walk below would keep going and fire the enclosing card's or
        // form's `data-rid` instead — a keyboard activation landing on
        // something the user was not aiming at.
        if doc.borrow().tree.get(node_id).and_then(|n| n.tag()) == Some("select") {
            return self.open_select_popup(node_id, vp_w, vp_h);
        }
        let d = doc.borrow();
        let mut current = Some(node_id);
        // The link the walk goes through on its way to the handler, as the
        // pointer path records it (`events::click_link`): Enter on a focused
        // link names it.
        let mut link: Option<String> = None;
        while let Some(nid) = current {
            let Some(node) = d.tree.get(nid) else { break };
            // A disabled form control stops the walk, as it stops a click
            // (`rinch_dom::click_handler_from`, #3772): a handler inside it
            // runs, its own and those above it do not (#3945).
            if rinch_dom::node_blocks_click(&d.tree, nid) {
                return false;
            }
            if link.is_none()
                && node.tag() == Some("a")
                && let Some(href) = node.attributes().get("href")
            {
                link = Some(href.to_owned());
            }
            if let Some(events::EventHandlerId(handler_id)) = rinch_dom::live_click_handler(node) {
                // The same painted box the pointer path reports, through the
                // same helper — so Enter on a transformed element hands the
                // handler the rect a click on it would (#203).
                let (elem_x, elem_y, elem_w, elem_h) = painted_element_box(&d.tree, nid);

                events::set_click_context(events::ClickContext {
                    mouse_x: elem_x + elem_w / 2.0,
                    mouse_y: elem_y + elem_h / 2.0,
                    element_x: elem_x,
                    element_y: elem_y,
                    element_width: elem_w,
                    element_height: elem_h,
                    text_hit: events::TextHitInfo::default(),
                    viewport_width: vp_w,
                    viewport_height: vp_h,
                    button: events::MouseButton::Left,
                    modifiers: self.modifier_state(),
                });
                events::set_click_ancestors(Self::collect_click_ancestors(&d.tree, nid));

                drop(d);
                events::set_click_link(link);
                events::dispatch_event(events::EventHandlerId(handler_id));
                events::set_click_link(None);
                // The handler may have requested focus (e.g. opening a dialog
                // that focuses an input) — honor it like the pointer path does.
                // No layout has run since, so an overlay request is re-parked
                // rather than resolved against the pre-open tree (issue #695).
                // It applies any set_selection_range()/select() (issue #552)
                // after the focus request, for the same reason.
                self.drain_focus_requests(false);
                self.scene_dirty = true;
                return true;
            }
            current = node.parent;
        }
        false
    }

    /// Whether a `FocusTarget::Node` claim still names a live, attached,
    /// focusable node. Node ids are recycled slab indices (the same hazard
    /// [`Self::live_focused_input_handler`] documents for inputs), so a claim
    /// that outlived its node must be dropped before it swallows Enter/Space,
    /// anchors Tab, or activates whatever unrelated node reused the slot.
    ///
    /// A **registered** focus target (issue #147) is excused only the
    /// *attribute* half of the probe: its unmount deregisters through the scope
    /// cleanup, which is a push notification rather than a guess, so a live
    /// registration stands in for the `tabindex` that a mid-flight re-render may
    /// momentarily not have written yet. It is **not** excused the attachment
    /// check below — a registration whose node was detached (registered outside
    /// a render scope, or removed with `remove_child` while its scope lives on)
    /// would otherwise own the keyboard forever and let Enter activate a
    /// `data-rid` in a subtree that is no longer in the document.
    ///
    /// Neither path closes the recycled-slot window (issue #304): a slot reused
    /// by another focusable node — or re-registered by a *different* widget —
    /// still passes, and that widget starts receiving `on_key` without ever
    /// having been announced an `on_focus_gained`. Closing it needs a
    /// registration identity (a generation counter), not a sharper probe.
    pub(super) fn node_target_is_live(&self, node_id: u64) -> bool {
        // A registered target `set_inner_html` freed (#1509): dead whatever
        // node `rinch-dom` minted on its id since.
        if crate::focus_registry::was_freed(self.doc_key(), node_id) {
            return false;
        }
        let registered = crate::focus_registry::is_registered(self.doc_key(), node_id);
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        let focusable = registered
            || d.tree
                .get(node_id)
                .and_then(Self::effective_tabindex)
                .is_some();
        if !focusable {
            return false;
        }
        // Attached to the root? A detached node keeps its slab slot (and its
        // attributes) but must not stay focus-owner.
        let mut cur = Some(node_id);
        while let Some(nid) = cur {
            if nid == 0 {
                return true;
            }
            cur = d.tree.get(nid).and_then(|n| n.parent);
        }
        false
    }
}

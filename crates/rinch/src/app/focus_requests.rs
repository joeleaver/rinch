//! Moving focus: programmatic focus requests, autofocus, focus restores,
//! pending text selections, blurring, and focusing an element with or
//! without the focus ring.

use super::*;

impl RinchApp {
    /// Apply a parked `FocusRequest` (issue #695), **after a layout pass**.
    ///
    /// The one place the request kinds are turned into arbiter transitions, so
    /// every consumer that can promise a fresh layout behaves identically.
    /// Called with no outstanding borrow of `self.doc`: everything below can run
    /// user code through the arbiter's teardown.
    ///
    /// Consumers go through [`Self::drain_focus_requests`], which also says
    /// what a consumer that *cannot* promise a fresh layout does.
    pub(crate) fn apply_focus_request(&mut self, request: rinch_core::FocusRequest) {
        // What the pointer moved before this request is the pointer's; what
        // the request moves is not (#3429).
        self.settle_pointer_focus();
        let before = self.focused_node();
        let mut options = None;
        match request {
            rinch_core::FocusRequest::Node(node_id) => self.try_focus_input(node_id),
            rinch_core::FocusRequest::NodeWith(node_id, opts) => {
                self.try_focus_input(node_id);
                options = Some((node_id, opts));
            }
            rinch_core::FocusRequest::Into(root, policy) => self.focus_into_subtree(root, policy),
            rinch_core::FocusRequest::Restore { opener, root } => {
                self.apply_focus_restore(opener, root)
            }
        }
        self.show_ring_after_script_focus(before);
        if let Some((node_id, opts)) = options {
            self.apply_focus_options(before, node_id, opts);
        }
        self.remark_pointer_focus();
    }

    /// Drain and apply the focus work parked for this document — the parked
    /// [`FocusRequest`](rinch_core::FocusRequest) and every release
    /// (`EditorHandle::blur`, [`rinch_core::post_release_request`]) — one after
    /// another **in the order they were posted**, so a `focus()` and a
    /// `blur()` from the same handler or effect end the way the later one
    /// says. Returns whether anything was applied.
    ///
    /// `layout_is_fresh: false` is for the two synchronous drains that sit
    /// directly after `dispatch_event` and have **not** run a layout. A request
    /// that needs one is then left parked, not answered: resolving an `Into`
    /// against the pre-open tree finds every child still boxless, focuses
    /// nothing, and — because the slot has been emptied — the post-layout turn
    /// that follows finds nothing to do. The move is lost for good rather than
    /// delayed, which is what happened to every overlay opened by a **mouse
    /// click** (`click_handling`) or by **Enter/Space** (`activate_focused_node`),
    /// i.e. essentially all of them (issue #695). The releases posted around it
    /// wait with it, so the order holds. The `AboutToWait` arm runs every loop
    /// iteration, so parked work is always picked up.
    ///
    /// `Node` is applied at once either way: it is the pre-#695
    /// `request_focus`, whose target is a node the handler already has in hand,
    /// and deferring it would change behaviour that predates this.
    ///
    /// Every pending [`NodeHandle::set_selection_range`]/`select()` is applied
    /// last ([`Self::drain_pending_text_selection`]), at every drain: a
    /// selection posted with a `focus()` lands on the field that focus just
    /// focused, and one posted by a key handler is in place before the next
    /// key is routed, as a browser's `setSelectionRange` applies at once
    /// (#3347). Draining focus alone used to leave a handler's selection
    /// parked until the frame, behind the keys already queued, and the caret
    /// jumped back once they had been typed.
    pub(crate) fn drain_focus_requests(&mut self, layout_is_fresh: bool) -> bool {
        let steps = rinch_core::take_pending_focus_steps(self.doc_key(), layout_is_fresh);
        let mut any = !steps.is_empty();
        for step in steps {
            match step {
                rinch_core::FocusStep::Request(request) => self.apply_focus_request(request),
                rinch_core::FocusStep::Release(node_id) => self.blur_node(node_id),
            }
        }
        // The mounted document's `autofocus` (#2731), after whatever the app
        // asked for: as in Chrome, it applies only while nothing is focused.
        if layout_is_fresh && std::mem::take(&mut self.autofocus_pending) {
            any |= self.apply_autofocus();
        }
        any |= self.drain_pending_text_selection();
        any
    }

    /// Focus the mounted document's first `autofocus` element in tree order
    /// (issue #2731), as Chrome does when a document loads — unless something
    /// already holds the focus (an app's own `focus()` made while building, or
    /// a click), which Chrome lets win too. Answers whether it focused one.
    ///
    /// The candidates are `focus_into_subtree`'s — `collect_focusable_nodes_from`
    /// over `<body>` — so a hidden or disabled `autofocus` element is passed
    /// over, and it needs the fresh layout its visibility filter reads: run
    /// only from a drain that has one.
    pub(super) fn apply_autofocus(&mut self) -> bool {
        if self.focus_target != FocusTarget::None {
            return false;
        }
        let Some(body) = self.doc.as_ref().map(|d| d.borrow().body().0) else {
            return false;
        };
        self.focus_into_subtree(body, rinch_core::dom::FocusIntoPolicy::AutofocusOnly);
        self.focus_target != FocusTarget::None
    }

    /// Apply the focus work parked for this document before a key, a
    /// composition or the window's keyboard enter is handled (issue #2731),
    /// so the key reaches — and the app hears the window is focused with —
    /// the element a `focus()`, an overlay's `focus_into` or `autofocus` asked
    /// for. A request that needs a layout used to stay parked here until the
    /// turn's `AboutToWait`, and a key arriving first went nowhere; now the
    /// layout is run first, only when such a request (or the mount's
    /// `autofocus`) is waiting.
    pub(crate) fn drain_focus_before_input(&mut self, vp_w: f32, vp_h: f32) -> bool {
        if self.autofocus_pending || rinch_core::pending_focus_request_needs_layout(self.doc_key())
        {
            self.resolve_and_repaint(vp_w, vp_h);
            self.drain_focus_requests(true)
        } else {
            self.drain_focus_requests(false)
        }
    }

    /// Drain and apply every pending [`NodeHandle::set_selection_range`]/
    /// `select()` request (issue #552). [`Self::drain_focus_requests`] ends
    /// with it, so it runs at every focus drain — including, when both were posted
    /// from the same effect (`focus()` then `set_selection_range()`, the "open a rename box,
    /// focused and with its name selected" shape), **after** that drain, so
    /// a request for a node this very turn just focused lands on the live
    /// `EditableState` rather than finding it not-yet-focused and being
    /// stashed.
    ///
    /// Drains **all** of them, not one: the channel is keyed per node (review
    /// of #1325, finding 2), so two different nodes' requests posted in the
    /// same tick — a form restoring two independent selections, with no
    /// `focus()` between them — must both land rather than the second
    /// silently discarding the first.
    ///
    /// Answers whether a request was applied to the focused field, which then
    /// shows a new selection: the caller asks for the frame (#2608 review — a
    /// wake no longer asks for one because a signal changed, and a second
    /// window drains these in its `AboutToWait`, after the wake decided).
    pub(crate) fn drain_pending_text_selection(&mut self) -> bool {
        let mut applied = false;
        for (node_id, start, end, direction) in
            rinch_core::take_pending_text_selection_requests(self.doc_key())
        {
            applied |= self.apply_or_stash_text_selection(node_id, start, end, direction);
        }
        self.prune_stale_text_selection_stash();
        applied
    }

    /// Apply a text-selection request (issue #552) to the focused input
    /// directly if `node_id` already holds the keyboard — converting the
    /// UTF-16 offsets to the byte offsets `EditableState` keeps, and
    /// resyncing the caret/selection overlay — or stash it in
    /// `pending_text_selection` for [`Self::try_focus_input`] to consult the
    /// next time `node_id` is focused. Mirrors a browser's own
    /// `setSelectionRange()`/`select()` on an unfocused control: the range is
    /// set immediately and simply shows up the first time the control is
    /// focused.
    ///
    /// **Only stashes for a node `node_takes_text_focus` would accept**
    /// (review of #1325, finding 3): a checkbox, a `<select>`, or a generic
    /// `FocusTarget::Node` never reaches `try_focus_input`'s stash-consuming
    /// branch at all, so stashing for one would sit forever, unconsumed — a
    /// silent, unbounded leak. A browser's own `setSelectionRange` throws
    /// `InvalidStateError` on such a control; dropping the request is rinch's
    /// equivalent (see `DomFocus::set_selection_range`'s doc comment).
    pub(crate) fn apply_or_stash_text_selection(
        &mut self,
        node_id: u64,
        start: usize,
        end: usize,
        direction: rinch_core::dom::SelectionDirection,
    ) -> bool {
        if self.focused_input_node_id == Some(node_id) {
            // The offsets index the value the app sees, which may be one it
            // has just written (`text.set(..)` then `set_selection_range` in
            // one handler). The drain after a handler runs before the frame's
            // `resolve_and_repaint` adopts that write, so adopt it first:
            // otherwise the offsets would be clamped to the old text and
            // `sync_input_cursor_to_dom` would write the old text back over
            // the app's (review of #3347). A browser's `setSelectionRange`
            // always sees the latest `.value`.
            self.adopt_focused_input_value_from_dom();
        }
        if self.focused_input_node_id == Some(node_id)
            && let Some(state) = self.focused_input_state.as_mut()
        {
            let text = state.document.to_text();
            let start_byte = utf16_units_to_byte_offset(&text, start);
            let end_byte = utf16_units_to_byte_offset(&text, end);
            state.selection = selection_for_range(direction, start_byte, end_byte);
            self.pending_text_selection.remove(&node_id);
            self.sync_input_cursor_to_dom();
            self.scene_dirty = true;
            return true;
        }
        let takes_text_focus = self.doc.as_ref().is_some_and(|doc| {
            doc.borrow()
                .tree
                .get(node_id)
                .is_some_and(Self::node_takes_text_focus)
        });
        if takes_text_focus {
            self.pending_text_selection
                .insert(node_id, (start, end, direction));
            // What `NodeHandle::selection_range` reads back for the control
            // until it is focused (issue #1678).
            if let Some(doc) = &self.doc {
                doc.borrow_mut()
                    .tree
                    .interaction
                    .text_selections
                    .insert(node_id, (start, end, direction));
            }
        }
        false
    }

    /// Drop any `pending_text_selection` entry whose node is no longer
    /// **connected** to the document (`DomTree::is_connected`) — review
    /// of #1325, finding 3 — so a node that is stashed and then removed
    /// before ever being focused does not hold its entry forever. Checked by
    /// connectivity rather than slab presence: `remove()`/`discard()` are
    /// both a detach on desktop today (#723 — `discard` does not actually
    /// free the slot), so a slab-presence check would never fire. Cheap and
    /// called on every drain (`pending_text_selection` holds only nodes a
    /// `set_selection_range` named and that have not yet been focused, which
    /// is small in practice).
    ///
    /// **Does not close the #304 recycled-slab-id hazard** CLAUDE.md
    /// documents for every node-keyed registry: a removed node's id can be
    /// handed to an unrelated new node before this prune next runs, and that
    /// node would then inherit the stale request. Accepted as a pre-existing,
    /// project-wide hazard class (shared with `active_element`,
    /// `register_focus_target`'s registry, …) rather than one this map
    /// introduces or could close alone.
    pub(super) fn prune_stale_text_selection_stash(&mut self) {
        if self.pending_text_selection.is_empty() {
            return;
        }
        let Some(doc) = self.doc.clone() else {
            self.pending_text_selection.clear();
            return;
        };
        let d = doc.borrow();
        self.pending_text_selection.retain(|&node_id, _| {
            rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(node_id))
        });
    }

    /// Give the keyboard back now that the overlay rooted at `root` has closed,
    /// or let it go (issue #695) — the apply-time half of
    /// [`DomFocus::restore_focus`](rinch_core::dom::DomFocus::restore_focus),
    /// where the boxes are current.
    ///
    /// Three rules, in order, none of which the component that posted this could
    /// have applied itself:
    ///
    /// 1. **A claim outside `root` is the user's.** They moved the keyboard out
    ///    of the overlay before it closed, so nothing happens — HTML's dialog
    ///    rule, which returns focus only when the dialog contained it, or when
    ///    nothing did.
    /// 2. **Hand it back only if `opener` can take it now.** Attachment is not
    ///    enough: an opener that went `disabled` while the dialog worked, or one
    ///    that lives inside an *outer* overlay which has since closed, is
    ///    connected and unfocusable. `try_focus_input` silently refuses the
    ///    first and silently *accepts* the second — it has no visibility test —
    ///    so committing on attachment leaves the claim in a `display: none`
    ///    subtree either way. The focus is **verified** afterwards, as
    ///    `rinch-web` and `handle_trapped_tab` verify theirs, so a refusal the
    ///    predicate did not anticipate still falls through to rule 3.
    /// 3. **Otherwise release the claim**, which by rule 1 is inside `root`.
    pub(super) fn apply_focus_restore(&mut self, opener: Option<u64>, root: u64) {
        let restorable = opener.filter(|&id| self.node_can_take_focus_now(id));
        let Some(claim) = self.claim_node_or_dom_focus() else {
            // Nothing holds the keyboard. Rule 1 counts that as the overlay's to
            // return — a browser restores from `<body>` too — so the hand-back
            // still runs and rule 3 has nothing to release.
            if let Some(id) = restorable {
                self.restore_onto(id);
            }
            return;
        };
        if !self.node_is_self_or_descendant(claim, root) {
            return;
        }
        if let Some(id) = restorable {
            self.restore_onto(id);
            if matches!(
                self.focus_target,
                FocusTarget::Input(cur) | FocusTarget::Node(cur) if cur == id
            ) {
                return;
            }
            #[cfg(feature = "windowing")]
            if self.focus_target == FocusTarget::Editor(id) {
                return;
            }
        }
        self.blur_node(claim);
    }

    /// Give `id` the keyboard for [`Self::apply_focus_restore`]: an editor's
    /// container through `try_focus_input`, which hands it to the editor as
    /// `EditorHandle::focus` does (issue #1126), anything else as a Tab move.
    pub(super) fn restore_onto(&mut self, id: u64) {
        #[cfg(feature = "windowing")]
        if crate::editor::editor_for_doc(self.doc_key(), id).is_some() {
            self.try_focus_input(id);
            return;
        }
        self.focus_element_by_script(id);
    }

    /// The node the keyboard claim names, falling back to the DOM's own focused
    /// node for a claim the arbiter does not model as a node id.
    pub(super) fn claim_node_or_dom_focus(&self) -> Option<u64> {
        let from_arbiter = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) | FocusTarget::Select(id) => Some(id),
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => Some(id),
            _ => None,
        };
        from_arbiter.or_else(|| self.doc.as_ref()?.borrow().tree.interaction.focused_node)
    }

    /// Whether `node` is `root` or sits under it.
    pub(super) fn node_is_self_or_descendant(&self, node: u64, root: u64) -> bool {
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        let mut cur = Some(node);
        while let Some(id) = cur {
            if id == root {
                return true;
            }
            cur = d.tree.get(id).and_then(|n| n.parent);
        }
        false
    }

    /// Whether `node` could take the keyboard **right now** — the question
    /// `try_focus_input` does not ask before answering (issue #695).
    ///
    /// Its own acceptance rule (not disabled, and either an effective tabindex
    /// or a text control carrying `data-oninput`) plus the two facts it omits:
    /// the node is still **attached**, and it still has a **box**. A detached
    /// node keeps its last layout, so a visibility test alone would accept one;
    /// a node inside a closed overlay is attached with a zero box, so an
    /// attachment test alone would accept that. Both are ordinary at the moment
    /// an overlay closes.
    ///
    /// A rich-text editor's container counts too (issue #1126): it is what an
    /// overlay opened from a focused editor remembers as its opener, and
    /// `try_focus_input` gives it the keyboard as `EditorHandle::focus` does.
    pub(super) fn node_can_take_focus_now(&self, node_id: u64) -> bool {
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        let Some(node) = d.tree.get(node_id) else {
            return false;
        };
        if !rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(node_id)) {
            return false;
        }
        if !Self::node_is_visible(node) || Self::node_is_disabled_in_tree(&d.tree, node_id) {
            return false;
        }
        #[cfg(feature = "windowing")]
        if crate::editor::editor_for_doc(d.doc_key(), node_id).is_some() {
            return true;
        }
        Self::effective_tabindex(node).is_some()
            || (Self::node_takes_text_focus(node) && node.attributes().contains_key("data-oninput"))
    }

    /// Release the keyboard from `node_id`, if it still holds it — an
    /// overlay's close handing nothing back, and a parked release
    /// (`EditorHandle::blur`, [`Self::drain_focus_requests`]).
    ///
    /// The `holds` re-check is not ceremony: this runs a layout after the close
    /// that asked for it, and focus can move in between by a route that never
    /// touches the request slot — a pointer press claims its node immediately.
    /// The DOM's own `:focus` is cleared either way, so a closed overlay never
    /// keeps painting a focus ring.
    pub(super) fn blur_node(&mut self, node_id: u64) {
        let holds = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) | FocusTarget::Select(id) => {
                id == node_id
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => id == node_id,
            _ => false,
        };
        if holds {
            self.set_focus_target(FocusTarget::None);
        }
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            if d.tree.interaction.focused_node == Some(node_id) {
                d.set_focus_visible(node_id, false);
                d.update_focus(None);
            }
        }
        self.scene_dirty = true;
    }

    /// `showModal()`'s focusing steps over the subtree at `root` (issue #695):
    /// the `autofocus` descendant if there is one, else — under
    /// `FocusIntoPolicy::FirstFocusable` — the first Tab stop inside.
    ///
    /// **The focusable set is `collect_focusable_nodes_from`'s**, the same one
    /// `trap_focus` confines Tab to, so "where an opening dialog puts the
    /// keyboard" and "where Tab can take it afterwards" cannot disagree. That
    /// also buys the visibility and `disabled` filtering for free — including
    /// the `<fieldset disabled>` inheritance seeded from above `root`.
    ///
    /// `autofocus` is read by **presence**, HTML's rule for a boolean attribute
    /// (issue #612) and the rule `NodeHandle::write_attribute` writes for. It is
    /// looked for *within the focusable set* rather than in the raw tree, so
    /// `autofocus` on a hidden or disabled node falls through to the first real
    /// stop instead of moving focus nowhere.
    pub(super) fn focus_into_subtree(
        &mut self,
        root: u64,
        policy: rinch_core::dom::FocusIntoPolicy,
    ) {
        let candidates = self.collect_focusable_nodes_from(root);
        let target = {
            let Some(doc) = &self.doc else { return };
            let d = doc.borrow();
            let autofocus = candidates.iter().copied().find(|&id| {
                d.tree
                    .get(id)
                    .is_some_and(|n| n.attributes().contains_key("autofocus"))
            });
            match (autofocus, policy) {
                (Some(id), _) => Some(id),
                (None, rinch_core::dom::FocusIntoPolicy::FirstFocusable) => {
                    candidates.first().copied()
                }
                (None, rinch_core::dom::FocusIntoPolicy::AutofocusOnly) => None,
            }
        };
        if let Some(id) = target {
            self.focus_element_by_script(id);
        }
    }

    /// Focus a specific element by node ID via Tab: an `<input>`/`<textarea>`,
    /// or a generic `tabindex >= 0` node (issue #228). Keyboard-driven, so the
    /// focused node gets the `:focus-visible` ring either way.
    pub(super) fn focus_element(&mut self, node_id: u64) {
        self.focus_element_with_ring(node_id, true);
    }

    /// [`Self::focus_element`] for a focus the app's code moves (an overlay's
    /// `focus_into`, `autofocus`, a restore): the ring follows Chrome's rule
    /// for a script's focus, [`Self::script_focus_shows_ring`] (#3440).
    pub(super) fn focus_element_by_script(&mut self, node_id: u64) {
        let ring = self.script_focus_shows_ring();
        self.focus_element_with_ring(node_id, ring);
    }

    /// The body of [`Self::focus_element`]; `ring` says whether the node it
    /// focuses shows `:focus-visible`.
    pub(super) fn focus_element_with_ring(&mut self, node_id: u64, ring: bool) {
        let takes_text_focus = {
            let Some(doc) = &self.doc else { return };
            let d = doc.borrow();
            let Some(node) = d.tree.get(node_id) else {
                return;
            };
            // A rich-text editor's container (a Tab stop while it is
            // editable, #3470, or when the app gives it a `tabindex`) takes the keyboard as the editor, through
            // `try_focus_input`'s editor branch, as a script's focus of it
            // does. A generic `Node` claim on it left the editor without the
            // keyboard: typing after a Tab onto it went nowhere (#3455).
            let editor = {
                #[cfg(feature = "windowing")]
                {
                    crate::editor::editor_for_doc(d.doc_key(), node_id).is_some()
                }
                #[cfg(not(feature = "windowing"))]
                {
                    false
                }
            };
            editor || Self::node_takes_text_focus(node)
        };

        // A blurred owner's user code (a `data-onchange` commit, a registered
        // target's `on_focus_lost`), held back until this node's DOM focus
        // state is installed below — the handler may mutate the DOM, and the
        // install must not race it (issue #147, the #244 review's rule).
        let mut pending_work = None;
        // Whether the arbiter actually *moved* onto this node. A re-focus of
        // the node that already holds the claim (Tab in a document with a
        // single focusable, a `request_focus` re-run) is not a new gain, and
        // announcing one would give a registered target a second
        // `on_focus_gained` with no `on_focus_lost` between them.
        let mut target_changed = false;
        if takes_text_focus {
            // `try_focus_input` takes focus through the arbiter (tears down any
            // prior surface / editor / input).
            self.try_focus_input(node_id);
        } else {
            // A generic focusable node: take focus through the arbiter too, so
            // the previous owner (an input's keys and IME included) is torn
            // down instead of lingering alongside a focus that went nowhere.
            let (changed, work) = self.set_focus_target_deferred(FocusTarget::Node(node_id));
            target_changed = changed;
            pending_work = work;
        }

        // Update DOM focus state and mark the keyboard focus ring — but only
        // when the arbiter actually claimed this node. `try_focus_input` bails
        // on a malformed `data-oninput` (or a vanished node); painting `:focus`
        // + the ring on a node that owns no keys would split the visual focus
        // from the keyboard focus.
        let claimed = matches!(
            self.focus_target,
            FocusTarget::Input(id) | FocusTarget::Node(id) if id == node_id
        );
        if claimed && let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            d.update_focus(Some(node_id));
            if ring {
                d.set_focus_visible(node_id, true);
            }
            // Sequential focus navigation scrolls the new focus into view
            // (applied by `apply_scroll_into_view` after the next layout pass),
            // like browsers — Tab must never land on a control the user can't
            // see because it sits below the fold of a scroll container.
            d.request_scroll_into_view(rinch_core::dom::NodeId(node_id));
        }
        // An editor taken this way (`try_focus_input`'s editor branch, which
        // asks for no scroll of its own) is scrolled into view the same, as
        // a Tab onto one is in a browser. It takes no `:focus` and no ring:
        // an editor's claim sets no DOM focused node (#1126).
        #[cfg(feature = "windowing")]
        if self.focus_target == FocusTarget::Editor(node_id)
            && let Some(doc) = &self.doc
        {
            doc.borrow_mut()
                .request_scroll_into_view(rinch_core::dom::NodeId(node_id));
        }

        self.scene_dirty = true;
        // Installation complete: the blurred owner's callbacks, then the new
        // owner's. `notify_node_focus_gained` re-checks the arbiter, so an
        // `on_focus_lost` that moved focus again cannot produce a phantom gain.
        Self::fire_focus_work(pending_work);
        if claimed && target_changed {
            self.notify_node_focus_gained(node_id);
        }
    }
}

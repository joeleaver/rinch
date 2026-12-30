//! The focus arbiter (design A10).
//!
//! [`FocusTarget`] is the single source of truth for which
//! widget owns keyboard/IME input. All focus changes go through
//! [`RinchApp::set_focus_target`], which tears the previous owner down before the
//! caller installs the next — so the three engines (render surfaces, `<input>`,
//! and the editor) can never be focused at once, and the `KeyDown`/`KeyUp`
//! routing is a single exhaustive match instead of the old
//! interceptor-then-fallback chain.

use super::*;

/// User code owed to the widget that just lost focus, collected during teardown
/// and dispatched by [`RinchApp::fire_focus_work`] once the caller has finished
/// installing the new focus owner's state.
///
/// **User code must never run mid-teardown.** Dispatching it while the caller
/// still holds pre-transition captures (the new input's value, a hit-test node
/// id) lets a handler that mutates the DOM invalidate them — the empirically
/// confirmed stale-install / recycled-slot bugs from the #244 review — and the
/// arbiter's own state is inconsistent while a transition is half-done, so a
/// re-entrant focus change would compound it.
///
/// The two payloads are mutually exclusive in practice (there is one previous
/// owner, and it is either an `<input>` or a registered node), but the struct
/// carries both so the mechanism stays one thing rather than two parallel ones.
#[must_use]
pub(crate) struct PendingFocusWork {
    /// A blurred `<input>`'s `data-onchange` commit as `(handler id, value)`
    /// (issue #226).
    input_commit: Option<(usize, String)>,
    /// A blurred registered focus target's `on_focus_lost`, as its
    /// `(doc_key, node id)` (issue #147).
    focus_lost: Option<(u64, u64)>,
    /// The `on_focus_lost` owed to a registered target `set_inner_html` freed
    /// while it held the claim (#1509), whose registration is gone.
    freed_focus_lost: Option<crate::focus_registry::FreedFocusLost>,
    /// The document whose focus moved, for the key-handler entries' focus
    /// check (`rinch_core::notify_focus_moved`, issue #434). Set on every
    /// transition.
    focus_moved: Option<u64>,
    /// The blurred editor, if it was composing: the composition is committed into
    /// it, as an `<input>`'s is. Deferred because its `on_change` is user code.
    #[cfg(feature = "windowing")]
    composition: Option<crate::editor::EditorHandle>,
}

impl RinchApp {
    /// Mirror an editor claim into the document's `keyboard_editor` (issue
    /// #1126), which `DomFocus::active_element` answers: an editor takes no
    /// CSS `:focus`, so `focused_node` never names it, and an overlay opened
    /// from it remembered no opener. A surface claim goes into
    /// `keyboard_surface` the same way, for `DomFocus::keyboard_holder`
    /// (#3090). Called wherever `focus_target` is written.
    pub(crate) fn sync_keyboard_owner(&self) {
        let editor = match self.focus_target {
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => Some(id),
            _ => None,
        };
        let surface = match self.focus_target {
            FocusTarget::Surface(id) => Some(id),
            _ => None,
        };
        // `borrow_mut`, not `try_`: every caller writes `focus_target` with no
        // document borrow held (the arbiter's teardown borrows it too), and a
        // skipped write would leave the mirror naming the wrong editor.
        if let Some(doc) = &self.doc {
            let interaction = &mut doc.borrow_mut().tree.interaction;
            interaction.keyboard_editor = editor;
            interaction.keyboard_surface = surface;
        }
    }

    /// Switch keyboard/IME focus to `target`, tearing down whatever was focused
    /// before. Returns `true` if the focus target actually changed.
    ///
    /// Tearing down an `Input` whose value changed since focus dispatches its
    /// `data-onchange` commit (issue #226), and tearing down a registered focus
    /// target fires its `on_focus_lost` (issue #147) — both **before
    /// returning**. Callers that install new-owner state after the transition
    /// must use [`Self::set_focus_target_deferred`] instead, and fire the
    /// returned work only once their installation is complete.
    pub(crate) fn set_focus_target(&mut self, target: FocusTarget) -> bool {
        let (changed, work) = self.set_focus_target_deferred(target);
        Self::fire_focus_work(work);
        changed
    }

    /// Release the keyboard from a control that has just become **disabled**,
    /// without running its `data-onchange` commit (issue #315).
    ///
    /// The **one** transition where that commit is suppressed. Everywhere else
    /// it is load-bearing — a window blur deliberately *retains* the claim
    /// precisely so alt-tabbing cannot fire `onchange` on every field (#226) —
    /// but a control going disabled is not the user committing an edit, and
    /// browsers agree: focus moves to the body and no `change` is dispatched.
    ///
    /// Deliberately **not** a general "blur without side effects". It drops
    /// only `input_commit`; a registered target still hears `on_focus_lost`,
    /// the DOM `:focus` and ring still clear, the popup teardown still runs.
    /// Called from exactly one place ([`Self::live_focused_input_handler`]) so
    /// a later caller reaching for it has to justify itself here first.
    ///
    /// The preedit is dropped rather than committed for two reasons: composed
    /// text must not land in a field that just became disabled, and the
    /// teardown's commit-before-blur re-enters `live_focused_input_handler`,
    /// which would route straight back into this function. The `data-preedit`
    /// attribute is cleared by the teardown's `clear_input_focus_attrs`
    /// regardless.
    pub(crate) fn release_focus_for_disabled(&mut self) {
        self.focused_input_preedit = None;
        let (_, work) = self.set_focus_target_deferred(FocusTarget::None);
        if let Some(mut work) = work {
            // The suppression, and the whole point of this function.
            work.input_commit = None;
            Self::fire_focus_work(Some(work));
        }
        self.scene_dirty = true;
    }

    /// Dispatch the work collected by [`Self::set_focus_target_deferred`], if
    /// any. Returns whether an input's `data-onchange` commit actually fired —
    /// the input paths re-adopt the DOM value afterwards, because the handler
    /// may have rewritten the very field being focused.
    ///
    /// Must be called with no outstanding borrow of `self.doc`: everything here
    /// is user code and may mutate the DOM.
    pub(crate) fn fire_focus_work(work: Option<PendingFocusWork>) -> bool {
        let Some(work) = work else { return false };
        let committed = work.input_commit.is_some();
        // First, as `compositionend` comes before `blur`.
        #[cfg(feature = "windowing")]
        if let Some(editor) = work.composition {
            editor.finish_composition();
            editor.hide_overlays();
        }
        if let Some((handler_id, value)) = work.input_commit {
            events::dispatch_input_event(events::EventHandlerId(handler_id), value);
        }
        if let Some((doc_key, node_id)) = work.focus_lost {
            crate::focus_registry::notify_focus_lost(doc_key, node_id);
        }
        if let Some(lost) = work.freed_focus_lost {
            lost.fire();
        }
        // Last: a popup that owns the keyboard closes once focus has left it
        // (issue #434). Callers fire this work after installing the new owner,
        // so the document's focused node is the new one by now.
        if let Some(doc_key) = work.focus_moved {
            rinch_core::notify_focus_moved(doc_key);
        }
        committed
    }

    /// Fire the element focus events (`onfocus`, `onblur`, `onfocusin`,
    /// `onfocusout` — issue #2731) that bring [`Self::announced_focus`] up to
    /// date, and answer whether any handler was offered one.
    ///
    /// **The rule is Chrome's.** The element that should be announced is the
    /// document's active element while the window has the keyboard, and
    /// nothing while it does not: so a window losing the keyboard fires `blur`
    /// on the active element, regaining it fires `focus` again, and a focus
    /// moved while the window is in the background fires nothing until it
    /// comes back. When it changes: `blur` on the old element, then
    /// `focusout` on it and each ancestor (it bubbles), then `focus` on the
    /// new one, then `focusin` on it and each ancestor. Every handler id is
    /// read before any runs, as the key chain does (#1678).
    ///
    /// **A reconciliation, not a hook in the arbiter.** Called after every
    /// event `handle_event` handles (and from the `WindowFocus` arm before
    /// `window_focused()` is published), so every route that moves the focus
    /// — a press, Tab, a parked `focus()` or release, an overlay's focus
    /// move, the arbiter's self-heals, the window — is covered by one diff,
    /// and the events fire with no arbiter state half-installed. A route
    /// outside `handle_event` (a debug command, an embed host's direct call)
    /// is announced at the next event, which the desktop loop's
    /// `AboutToWait` sends every turn. Unlike Chrome, which fires `focus`
    /// inside `el.focus()`, desktop fires it where the parked request is
    /// applied: that is where the focus moves.
    ///
    /// An element that leaves the document while focused is no longer the
    /// focus, and is sent `blur` (with `focusout` up what is left of its
    /// ancestors) if its handlers are still registered — Chrome 157 fires both
    /// on removal, measured in its twin; one whose scope went with it has none
    /// to run. (Its slab id may name another node by then, the #304 hazard
    /// every node-keyed registry here carries.)
    pub(crate) fn fire_focus_events(&mut self) -> bool {
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let (new, blur, focusout, focus, focusin) = {
            let d = doc.borrow();
            let connected =
                |id: u64| rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(id));
            let new = if self.window_focused {
                rinch_core::dom::DomFocus::active_element(&*d)
                    .map(|n| n.0)
                    .filter(|&id| connected(id))
            } else {
                None
            };
            if new == self.announced_focus {
                return false;
            }
            let (blur, focusout) = self
                .announced_focus
                .map(|id| Self::focus_event_handlers(&d.tree, id, "data-onblur", "data-onfocusout"))
                .unwrap_or_default();
            let (focus, focusin) = new
                .map(|id| Self::focus_event_handlers(&d.tree, id, "data-onfocus", "data-onfocusin"))
                .unwrap_or_default();
            (new, blur, focusout, focus, focusin)
        };
        self.announced_focus = new;
        let mut offered = false;
        for id in blur.into_iter().chain(focusout).chain(focus).chain(focusin) {
            offered |= events::dispatch_event(events::EventHandlerId(id));
        }
        offered
    }

    /// The handler ids one focus event pair reaches from `node`: its own
    /// non-bubbling `own` handler (`data-onfocus` / `data-onblur`), and the
    /// bubbling `bubbling` handler (`data-onfocusin` / `data-onfocusout`) of
    /// `node` and each ancestor, nearest first.
    fn focus_event_handlers(
        tree: &rinch_dom::NodeTree,
        node: u64,
        own: &str,
        bubbling: &str,
    ) -> (Vec<usize>, Vec<usize>) {
        let parse = |n: &rinch_dom::node::Node, attr: &str| {
            n.attributes()
                .get(attr)
                .and_then(|v| v.parse::<usize>().ok())
        };
        let own = tree
            .get(node)
            .and_then(|n| parse(n, own))
            .into_iter()
            .collect();
        let mut up = Vec::new();
        let mut cur = Some(node);
        while let Some(id) = cur {
            let Some(n) = tree.get(id) else { break };
            up.extend(parse(n, bubbling));
            cur = n.parent;
        }
        (own, up)
    }

    /// Announce `on_focus_gained` to the registered target now holding the
    /// keyboard, once the caller has finished installing it.
    ///
    /// A no-op unless `node_id` is *currently* the arbiter's `Node` target — so
    /// a path that bailed part-way (a vanished node, a malformed handler, an
    /// `on_focus_lost` that moved focus again) never announces a gain that did
    /// not happen — and a no-op for an unregistered node: every generic
    /// `tabindex` node takes `FocusTarget::Node`, only some registered for the
    /// news.
    ///
    /// Also a no-op while the window lacks the keyboard (#2731): the
    /// `WindowFocus(true)` arm announces the gain when it arrives, and a shell
    /// window now starts unfocused, so a node focused at mount would otherwise
    /// hear `on_focus_gained` twice.
    pub(crate) fn notify_node_focus_gained(&self, node_id: u64) {
        if self.window_focused && self.focus_target == FocusTarget::Node(node_id) {
            crate::focus_registry::notify_focus_gained(self.doc_key(), node_id);
        }
    }

    /// Walk up from `start` looking for `attr`, returning the first parseable
    /// handler id — the desktop analogue of the web backend's delegation walk
    /// (`change`/`input` bubble in the browser, so a handler may sit on an
    /// ancestor of the control).
    pub(crate) fn input_attr_handler_up(
        tree: &rinch_dom::NodeTree,
        start: u64,
        attr: &str,
    ) -> Option<usize> {
        let mut cur = Some(start);
        while let Some(nid) = cur {
            let node = tree.get(nid)?;
            if let Some(s) = node.attributes().get(attr) {
                return s.parse::<usize>().ok();
            }
            cur = node.parent;
        }
        None
    }

    /// [`Self::set_focus_target`], except the blurred owner's user code (an
    /// input's `data-onchange` commit, a registered target's `on_focus_lost`)
    /// is **returned instead of dispatched**, for callers that finish
    /// installing the new owner's state after the transition (the input click
    /// path, programmatic focus, the mousedown claim): fire it via
    /// [`Self::fire_focus_work`] once installation is complete, then adopt any
    /// rewrite the handler made (`adopt_focused_input_value_from_dom`).
    ///
    /// This only handles **teardown** of the previous owner; the caller installs
    /// the new owner's state (the rich per-engine state — `EditableState`, the CE
    /// cursor, the editor selection — lives outside the enum). Re-focusing the
    /// same target is a no-op (returns `false`) so a re-click inside the focused
    /// widget keeps its state rather than tearing itself down.
    ///
    /// Must be called with no outstanding borrow of `self.doc` (it writes DOM
    /// attributes while clearing input/CE focus).
    pub(crate) fn set_focus_target_deferred(
        &mut self,
        target: FocusTarget,
    ) -> (bool, Option<PendingFocusWork>) {
        self.yield_page_selection_to(target);
        if self.focus_target == target {
            return (false, None);
        }
        // Tab goes on from what takes the keyboard, not from an older press.
        if target != FocusTarget::None
            && let Some(doc) = &self.doc
        {
            let interaction = &mut doc.borrow_mut().tree.interaction;
            interaction.tab_start = None;
            interaction.unfocused_press = None;
        }
        // The built-in text context menu belongs to the owner being torn
        // down (#813): it goes with the claim, whoever moves it.
        self.close_text_context_menu();
        // Everything the blurred owner is owed, collected in its arm and
        // dispatched only after the transition completes — see
        // [`PendingFocusWork`] for why it cannot run here.
        let mut pending = PendingFocusWork {
            input_commit: None,
            focus_lost: None,
            freed_focus_lost: None,
            focus_moved: Some(self.doc_key()),
            #[cfg(feature = "windowing")]
            composition: None,
        };
        match self.focus_target {
            FocusTarget::None => {}
            FocusTarget::Surface(_) => {
                // `set_focused_surface` dispatches `FocusLost` to the old surface.
                crate::render_surface::set_focused_surface(None);
            }
            FocusTarget::Input(prev) => {
                // Blur commits a pending IME composition first, matching the
                // browser's compositionend-before-blur: the composed text
                // enters the buffer and the `value` attribute and fires
                // `oninput` exactly as a normal IME commit would, so the
                // change payload below includes it. This runs before any
                // teardown mutation, with arbiter state fully consistent —
                // equivalent to the commit event arriving just before the
                // blur.
                if let Some((preedit, _)) = self.focused_input_preedit.take() {
                    self.dispatch_input_ime(prev, ImeEvent::Commit(preedit));
                }
                // Focus leaving the input ends the typed gesture: fire
                // `data-onchange` with the final text, HTML-style — only if the
                // value actually changed since the gesture began (baseline), and
                // only through a still-live handler (a scope-disposal self-heal
                // lands here with the input's handlers already freed).
                if self.focused_input_value != self.focused_input_baseline
                    && let Some(doc) = &self.doc
                {
                    let d = doc.borrow();
                    // The slot must still be the gesture's input: node ids are
                    // recycled slab indices, so `prev` could name an unrelated
                    // element by now — and that element's handlers being live
                    // would not make the commit right.
                    // A field with no handler (#2585) is ours while it is
                    // still such a field.
                    let still_ours = d
                        .tree
                        .get(prev)
                        .and_then(Self::text_field_handler)
                        .is_some_and(|h| h == self.focused_input_handler_id);
                    if still_ours {
                        // Payload: the live `value` attribute — what the field
                        // displays and what the web backend's listener
                        // delivers — not the private keystroke buffer, which a
                        // programmatic mid-gesture rewrite never reaches. The
                        // buffer-vs-baseline gate above stays authoritative
                        // for "did the user change anything" (a purely
                        // programmatic change never commits, like the
                        // browser's dirty flag).
                        let payload = rinch_dom::form_control::control_value(&d.tree.nodes, prev)
                            .map(|v| v.into_owned())
                            .unwrap_or_else(|| self.focused_input_value.clone());
                        pending.input_commit =
                            Self::input_attr_handler_up(&d.tree, prev, "data-onchange")
                                .filter(|&hid| {
                                    events::has_input_handler(events::EventHandlerId(hid))
                                })
                                .map(|hid| (hid, payload));
                    }
                }
                self.clear_input_focus_attrs();
                self.focused_input_handler_id = None;
                self.focused_input_value.clear();
                self.focused_input_baseline.clear();
                self.focused_input_state = None;
                self.focused_input_node_id = None;
                self.field_select = None;
                self.focused_input_preedit = None;
                self.focused_input_deferred_value = None;
                // Clear the input's DOM focus and keyboard focus ring, exactly
                // like the Node arm below — otherwise a blur that never goes
                // through a left-mousedown (a click into the rich-text editor,
                // a right/middle click, the stale-handler self-heal) leaves the
                // input painting `:focus-visible` while something else owns the
                // keyboard. The `focused_node` guard keeps a successor that
                // already moved DOM focus from being blurred by this teardown.
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    d.set_focus_visible(prev, false);
                    if d.tree.interaction.focused_node == Some(prev) {
                        d.update_focus(None);
                    }
                }
            }
            FocusTarget::Select(_) => {
                // Tearing down select focus dismisses its popup: remove the
                // app-created backdrop + panel nodes.
                self.remove_select_popup_nodes();
            }
            FocusTarget::Node(prev) => {
                // Clear the node's DOM focus and keyboard focus ring. The
                // `focused_node` guard keeps a successor that already moved DOM
                // focus (the pointer path updates it on mousedown, before the
                // arbiter runs) from being blurred by this teardown.
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    d.set_focus_visible(prev, false);
                    if d.tree.interaction.focused_node == Some(prev) {
                        d.update_focus(None);
                    }
                }
                // Tell a registered custom widget it lost the keyboard (issue
                // #147) — deferred, like the input commit above.
                //
                // An *unmounted* target is silently absent here: its scope
                // disposal already deregistered it, so this finds nothing and
                // nothing is announced. That is deliberate (decision 5) —
                // calling back after disposal reads freed signals and panics
                // (issue #141 PR4).
                // While the window lacks the keyboard it was already told (the
                // `WindowFocus(false)` arm), or never told of a gain (#2731).
                let doc_key = self.doc_key();
                if crate::focus_registry::is_registered(doc_key, prev) {
                    if self.window_focused {
                        pending.focus_lost = Some((doc_key, prev));
                    }
                } else {
                    // Freed by `set_inner_html` while its component lives on
                    // (#1509): still told, unless disposed by the time it fires.
                    let freed = crate::focus_registry::take_freed(doc_key, prev);
                    if self.window_focused {
                        pending.freed_focus_lost = freed;
                    }
                }
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(prev) => {
                // Hide the blurred editor's caret and selection highlight so an
                // unfocused editor shows neither. (Its model state lives in the
                // `EditorHandle` — this only clears the overlays.) A pure focus
                // change doesn't dirty layout, so the post-layout caret pass may
                // short-circuit; hide explicitly here at the focus choke-point.
                if let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), prev) {
                    handle.hide_overlays();
                    if handle.is_composing() {
                        pending.composition = Some(handle);
                    }
                }
            }
        }
        self.focus_target = target;
        self.sync_keyboard_owner();
        crate::focus_registry::note_claim(
            self.doc_key(),
            match target {
                FocusTarget::Node(id) => Some(id),
                _ => None,
            },
        );
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        self.scene_dirty = true;
        let has_work = pending.input_commit.is_some()
            || pending.focus_lost.is_some()
            || pending.freed_focus_lost.is_some()
            || pending.focus_moved.is_some();
        (true, has_work.then_some(pending))
    }
}

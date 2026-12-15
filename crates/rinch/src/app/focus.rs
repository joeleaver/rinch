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
#[cfg(any(feature = "windowing", feature = "embed", test))]
use rinch_core::ElementBounds;

/// The IME state the focus arbiter wants the platform input method to be in.
///
/// The desktop shell diffs it against the window's current IME state each tick
/// and issues a winit `request_ime_update` only on change, so enable/disable and
/// candidate-box placement follow focus and the caret uniformly across targets.
/// An embedded host reads the same answer through
/// [`RinchContext::ime_state`](crate::embed::RinchContext::ime_state) and drives
/// its own input method from it (#1147).
// The Android shell drives no platform IME from the arbiter yet (#372).
#[cfg(any(feature = "windowing", feature = "embed", test))]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ImeState {
    /// Whether a text target is focused, the window has focus, and the target
    /// takes composition: an `<input>`/`<textarea>`, an editor that is not
    /// read-only, or a node registered with `FocusEntry::on_ime`.
    pub enabled: bool,
    /// The caret's rect for candidate-box placement, in **logical** (CSS)
    /// pixels from the document's top-left, where the caret is painted
    /// (transforms and a field's horizontal scroll included), when known.
    pub cursor_area: Option<ElementBounds>,
}

/// One request that moves a platform input method from the state last applied
/// to the state wanted now. The desktop shell turns it into a winit
/// `ImeRequest`; an embedded host gets it from
/// [`RinchContext::take_ime_change`](crate::embed::RinchContext::take_ime_change)
/// and makes its own platform's call.
#[cfg(any(feature = "windowing", feature = "embed", test))]
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ImeChange {
    /// Switch the input method on. `cursor_area` is where the candidate box
    /// goes, or `None` when the target has no caret rect yet (the desktop shell
    /// then uses a 1x16 box at the origin).
    #[non_exhaustive]
    Enable {
        /// The candidate box, logical px.
        cursor_area: Option<ElementBounds>,
    },
    /// The input method stays on; the candidate box moves.
    #[non_exhaustive]
    Update {
        /// The candidate box, logical px.
        cursor_area: ElementBounds,
    },
    /// Switch the input method off.
    Disable,
}

#[cfg(any(feature = "windowing", feature = "embed", test))]
impl ImeState {
    /// Advance `self`, the state last applied to the platform, to `desired`,
    /// and answer the request that does it, or `None` when nothing needs
    /// saying. The one decision the desktop shell's `sync_ime` and
    /// `RinchContext::take_ime_change` both make: an enable/disable flip is one `Enable`/`Disable`; while on, a
    /// moved caret is an `Update` (a caret that goes away asks for nothing and
    /// is forgotten, so its return is an `Update`); while off, nothing.
    pub(crate) fn change_to(&mut self, desired: ImeState) -> Option<ImeChange> {
        if desired.enabled != self.enabled {
            *self = if desired.enabled {
                desired
            } else {
                ImeState::default()
            };
            return Some(if desired.enabled {
                ImeChange::Enable {
                    cursor_area: desired.cursor_area,
                }
            } else {
                ImeChange::Disable
            });
        }
        if desired.enabled && desired.cursor_area != self.cursor_area {
            self.cursor_area = desired.cursor_area;
            return desired
                .cursor_area
                .map(|cursor_area| ImeChange::Update { cursor_area });
        }
        None
    }

    /// `cursor_area` as `(x, y, w, h)`, for the crate's own tests.
    #[cfg(test)]
    pub(crate) fn cursor_tuple(&self) -> Option<(f32, f32, f32, f32)> {
        self.cursor_area.map(|b| (b.x, b.y, b.width, b.height))
    }
}

/// `(x, y, w, h)` in logical px as the public rect.
#[cfg(any(feature = "windowing", feature = "embed", test))]
fn bounds(area: (f32, f32, f32, f32)) -> ElementBounds {
    ElementBounds {
        x: area.0,
        y: area.1,
        width: area.2,
        height: area.3,
    }
}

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
}

impl RinchApp {
    /// Mirror an editor claim into the document's `keyboard_editor` (issue
    /// #1126), which `DomFocus::active_element` answers: an editor takes no
    /// CSS `:focus`, so `focused_node` never names it, and an overlay opened
    /// from it remembered no opener. Called wherever `focus_target` is written.
    pub(crate) fn sync_keyboard_editor(&self) {
        let editor = match self.focus_target {
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => Some(id),
            _ => None,
        };
        // `borrow_mut`, not `try_`: every caller writes `focus_target` with no
        // document borrow held (the arbiter's teardown borrows it too), and a
        // skipped write would leave the mirror naming the wrong editor.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.interaction.keyboard_editor = editor;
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
        if self.focus_target == target {
            return (false, None);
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
                    handle.ime_clear_preedit();
                    handle.hide_overlays();
                }
            }
        }
        self.focus_target = target;
        self.sync_keyboard_editor();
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

    /// The IME state the focused target wants — enable + caret rect for a text
    /// target, disabled otherwise. The runtime applies it via the window. This is
    /// the single bridge from focus → the platform IME surface (see
    /// [`ImeState`]).
    #[cfg(any(feature = "windowing", feature = "embed", test))]
    pub(crate) fn ime_state(&self) -> ImeState {
        // A blurred window drives no IME, whatever holds the in-document claim
        // (issue #147): the claim is deliberately *kept* across a window blur,
        // so without this gate the OS candidate window would keep following a
        // caret in a window that no longer has the keyboard.
        // Nor does a window under its open text context menu: the menu owns
        // the keyboard, composition included (#822).
        if !self.window_focused || self.open_text_menu.is_some() {
            return ImeState {
                enabled: false,
                cursor_area: None,
            };
        }
        match self.focus_target {
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container);
                // A read-only editor composes nothing (`EditorHandle::set_read_only`
                // refuses the commit and shows no preedit), so the OS input method
                // stays off for it: no candidate window over text that cannot take
                // the result. Re-read on every reconcile, so it follows the switch.
                let enabled = !handle.as_ref().is_some_and(|h| h.refuses_edits());
                let cursor_area = handle.and_then(|handle| {
                    let head = handle.selection().head();
                    self.editor_caret_point(&handle, head)
                        .map(|(x, y, h)| bounds((x, y, 1.0, h)))
                });
                ImeState {
                    enabled,
                    cursor_area,
                }
            }
            FocusTarget::Input(node_id) => ImeState {
                enabled: true,
                cursor_area: self.input_caret_area(node_id).map(bounds),
            },
            // A registered target that consumes composition (`FocusEntry::on_ime`)
            // is a text target and drives IME exactly like the two built-in
            // engines — that is the whole of issue #176's enablement half, and
            // it has to be here, because this is the only bridge to the window.
            // A focusable node that is *not* text (a card, a toolbar button, an
            // unregistered `tabindex`) still reports disabled: switching the OS
            // input method on for it would swallow its keys.
            //
            // `caret_rect` is user code, re-read on every reconcile, so the
            // candidate box follows the caret with no notification needed. An
            // unmounted target is deregistered and falls out here as not-text,
            // so it reports disabled for free.
            FocusTarget::Node(node_id)
                if crate::focus_registry::wants_ime(self.doc_key(), node_id) =>
            {
                ImeState {
                    enabled: true,
                    cursor_area: crate::focus_registry::caret_rect_of(self.doc_key(), node_id)
                        .map(bounds),
                }
            }
            // A generic focusable node is not a text target — explicit rather
            // than folded into `_` so a future text-capable variant can't land
            // here silently (issue #176 documents that trap for Surface).
            FocusTarget::Node(_) => ImeState {
                enabled: false,
                cursor_area: None,
            },
            // Surfaces and no focus do not drive desktop IME.
            _ => ImeState {
                enabled: false,
                cursor_area: None,
            },
        }
    }

    /// Whether a text input element is currently focused.
    pub fn has_focused_input(&self) -> bool {
        self.focused_input_node().is_some()
    }

    /// The focused `<input>`'s node id, if one holds focus.
    ///
    /// The Android shell watches this rather than [`Self::has_focused_input`]:
    /// a soft keyboard's composing region belongs to the field it was started
    /// in, and moving between two fields is invisible to Android (one
    /// `RinchInputView` holds focus throughout), so the shell has to notice the
    /// move itself and restart the IME. Crate-internal, like the
    /// `focused_editor_id` below it — the shell is in this crate, and
    /// embedders are served by `has_focused_input`.
    pub(crate) fn focused_input_node(&self) -> Option<u64> {
        match self.focus_target {
            FocusTarget::Input(id) => Some(id),
            _ => None,
        }
    }

    /// Whether the focused text control accepts a line break.
    ///
    /// True for a focused `<textarea>` and nothing else: an `<input>` holds a
    /// single-line value, and a rich-text editor is not a `FocusTarget::Input`.
    ///
    /// A soft keyboard has to be told this per field, because it draws a
    /// different Enter key for each — an action (Go, Send, ✓) that *ends* the
    /// input session, or a newline that stays in it. Android learns of it
    /// through `EditorInfo`, which is built once per input session, so the
    /// shell watches this value and restarts the session when it changes.
    /// Rinch moves focus between its own fields without Android seeing
    /// anything (one `RinchInputView` holds focus throughout), so nothing else
    /// would tell the keyboard.
    pub fn focused_input_is_multiline(&self) -> bool {
        let FocusTarget::Input(node_id) = self.focus_target else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        Self::node_is_textarea(&d.tree, node_id)
    }

    /// Whether `node_id` is a `<textarea>` — the one control tag whose value
    /// can hold a line break. One predicate for both readers of it (the Enter
    /// key path's insert-or-submit decision and the soft-keyboard flag above),
    /// so they cannot drift apart.
    pub(crate) fn node_is_textarea(tree: &rinch_dom::NodeTree, node_id: u64) -> bool {
        tree.get(node_id).and_then(|n| n.tag()) == Some("textarea")
    }

    /// Whether a generic focusable node (`tabindex`, `FocusTarget::Node`,
    /// issue #228) holds focus — **any** one, including a plain `<button>` or
    /// `<a href>` a mousedown just claimed (issue #252 made every such tag
    /// focusable with no `tabindex` needed). Public beside
    /// [`Self::has_focused_input`] / [`Self::has_focused_contenteditable`].
    ///
    /// This is **not** the right question for "should an embed host hand me
    /// its keyboard" — see [`Self::has_focused_key_consumer`] (issue #548):
    /// most generic-node focus is a plain button that only ever consumes
    /// Enter/Space through the runtime's own activation path, so an embed
    /// host that withholds every key while *any* node is focused ends up
    /// swallowing its own Esc/hotkeys the moment the user mouse-clicks a
    /// button.
    pub fn has_focused_node(&self) -> bool {
        matches!(self.focus_target, FocusTarget::Node(_))
    }

    /// Whether the focused target is one an embed host should hand its
    /// keyboard to (issue #548, [`crate::embed::RinchContext::wants_keyboard`]
    /// is this plus the text targets it already covers).
    ///
    /// The real distinction turned out to be **how the node got focus, not
    /// whether it registered anything** — the review of #1311 caught the
    /// first cut (registered-`on_key` only) breaking Tab navigation and
    /// Enter/Space activation of ordinary controls, since Tab-focus and
    /// mouse-click focus both land on plain `FocusTarget::Node` with
    /// nothing registered. A browser's own answer to this is
    /// `:focus-visible`: keyboard-driven focus shows the ring, a mouse click
    /// does not. rinch already tracks that bit —
    /// [`Node::is_focus_visible`](rinch_dom::node::Node::is_focus_visible),
    /// set `true` only by Tab/`request_focus`/programmatic
    /// [`NodeHandle::focus`](rinch_core::dom::NodeHandle::focus)
    /// (`RinchApp::focus_element_with_ring`, `focus_requests.rs`, which Tab
    /// handling reaches too), and
    /// **not** set by a mouse press claiming the node — `claim_press_focus`
    /// (`event_dispatch.rs`) only clears the *previous* node's ring, it never
    /// sets the new one. So:
    ///
    /// - A **mouse-clicked** plain `<button>`/`<a href>` (no `tabindex`
    ///   needed, issue #252): `is_focus_visible` is `false` and nothing is
    ///   registered ⇒ `false`. This is #548's actual repro, and the one case
    ///   that must answer `false`.
    /// - A **Tab-focused** (or `NodeHandle::focus()`-focused) plain control:
    ///   `is_focus_visible` is `true` ⇒ `true` — so Tab navigation and
    ///   Enter/Space activation keep reaching rinch under the documented
    ///   host pattern, exactly as they did before #1311 (`has_focused_node`)
    ///   and matching a browser's own click-vs-keyboard-focus split.
    /// - A **registered** custom widget ([`FocusEntry::on_key`][k], arrow-key
    ///   navigation, a shortcut of its own) ⇒ `true` whether it was clicked
    ///   or Tabbed to — the runtime cannot know which keys it wants without
    ///   seeing them.
    /// - An open native **`<select>`** popup (`FocusTarget::Select`) ⇒
    ///   `true` unconditionally: its own arrow/Enter/Escape handling needs
    ///   every key, and this target has no "registered" or "focus-visible"
    ///   concept of its own (pre-existing gap found in the same review,
    ///   unrelated to the click-vs-Tab question — `has_focused_node()`
    ///   never matched `Select` either, before or after #1311).
    /// - Every other target (`None`, `Surface`, and `Input`/`Editor` — which
    ///   `wants_keyboard()` already covers through
    ///   [`Self::has_focused_input`]/[`Self::has_focused_contenteditable`])
    ///   ⇒ `false`.
    ///
    /// [k]: crate::focus_registry::FocusEntry::on_key
    pub fn has_focused_key_consumer(&self) -> bool {
        match self.focus_target {
            FocusTarget::Node(id) => {
                self.node_is_focus_visible(id)
                    || crate::focus_registry::wants_key_routing(self.doc_key(), id)
            }
            FocusTarget::Select(_) => true,
            _ => false,
        }
    }

    /// Whether `node_id` currently shows the keyboard focus ring —
    /// [`Node::is_focus_visible`](rinch_dom::node::Node::is_focus_visible),
    /// set only by keyboard/programmatic focus, never by a mouse press
    /// claiming `FocusTarget::Node`. See [`Self::has_focused_key_consumer`].
    fn node_is_focus_visible(&self, node_id: u64) -> bool {
        self.doc.as_ref().is_some_and(|doc| {
            doc.borrow()
                .tree
                .get(node_id)
                .is_some_and(|n| n.is_focus_visible)
        })
    }

    /// The container id of the focused new-editor, if one holds focus. Drives
    /// the post-layout caret/selection overlay pass.
    #[cfg(feature = "windowing")]
    pub(crate) fn focused_editor_id(&self) -> Option<u64> {
        match self.focus_target {
            FocusTarget::Editor(id) => Some(id),
            _ => None,
        }
    }

    /// The editor whose caret should be *blinking* — [`Self::focused_editor_id`]
    /// gated on the window actually having OS focus (issue #316, item 2).
    ///
    /// A blurred window used to keep blinking, and the blink is the runtime's
    /// **only** `WaitUntil` arm, so a rinch app in the background woke twice a
    /// second for ever — to animate a caret nobody is typing into, in a window
    /// that does not have the keyboard.
    ///
    /// The gate belongs here and not in `focused_editor_id`: that one also
    /// feeds the post-layout `update_all_carets` pass, and starving *it* would
    /// drop the selection highlight along with the caret. `caret_blink_tick`
    /// already restores the previously-blinked caret to solid when its target
    /// changes, so returning `None` here does exactly the right thing — a
    /// blurred window shows a **static** caret and arms no wake, and refocusing
    /// resumes the blink from the solid phase.
    ///
    /// A method on `RinchApp` rather than an `if` in the runtime because the
    /// runtime owns the winit loop and has no test harness; this is the
    /// decision, and it is testable.
    #[cfg(feature = "windowing")]
    pub(crate) fn blinking_editor_id(&self) -> Option<u64> {
        if !self.window_focused {
            return None;
        }
        self.focused_editor_id()
    }

    /// Whether a rich-text editor currently holds focus. Kept (and repointed at
    /// `FocusTarget`) for the embed and Android soft-keyboard callers (design A9).
    /// The name is retained for those callers; the editor is desktop-only, so
    /// non-desktop builds have no rich-text focus target.
    pub fn has_focused_contenteditable(&self) -> bool {
        #[cfg(feature = "windowing")]
        {
            matches!(self.focus_target, FocusTarget::Editor(_))
        }
        #[cfg(not(feature = "windowing"))]
        {
            false
        }
    }

    /// What kind of control holds the keyboard, for the menu chords' yield
    /// question ([`crate::menu::chord_yields_to`], #1169, #1290):
    ///
    /// - [`KeyOwner::Text`]: a text-taking `<input>` or `<textarea>`, the
    ///   rich-text editor (read-only too — it still owns the keys it would
    ///   type), or a registered target that consumes composition
    ///   (`FocusEntry::on_ime`, #176). Not [`Self::ime_state`]: that one is off
    ///   for a blurred window and a read-only editor, neither of which makes
    ///   `/` a menu key.
    /// - [`KeyOwner::Select`]: a focused, closed `<select>`.
    /// - [`KeyOwner::Activator`]: any other focused node (a button, a
    ///   checkbox, a `tabindex` control) — Enter and Space activate it.
    /// - [`KeyOwner::AllKeys`]: a focused `RenderSurface`, or an open
    ///   `<select>` popup.
    ///
    /// [`KeyOwner::Text`]: crate::menu::KeyOwner::Text
    /// [`KeyOwner::Select`]: crate::menu::KeyOwner::Select
    /// [`KeyOwner::Activator`]: crate::menu::KeyOwner::Activator
    /// [`KeyOwner::AllKeys`]: crate::menu::KeyOwner::AllKeys
    #[cfg(feature = "windowing")]
    pub(crate) fn key_owner(&self) -> crate::menu::KeyOwner {
        use crate::menu::KeyOwner;
        // A menu popup is open (#2552): the app's menu shortcuts are held,
        // as a native menu holds them.
        #[cfg(feature = "windowing")]
        if crate::popup::chain::menu_open(&crate::window_handle::popups()) {
            return KeyOwner::AllKeys;
        }
        let tag_and_type = |id: u64| -> (Option<String>, Option<String>) {
            self.doc.as_ref().map_or((None, None), |doc| {
                let d = doc.borrow();
                d.tree.get(id).map_or((None, None), |node| {
                    (
                        node.tag().map(str::to_string),
                        node.attributes().get("type").map(str::to_owned),
                    )
                })
            })
        };
        match self.focus_target {
            // An `<input type=checkbox>` carrying `data-oninput` takes this
            // claim too, and has no text to type `/` into: it activates.
            FocusTarget::Input(id) => match tag_and_type(id) {
                (Some(tag), Some(ty))
                    if tag == "input" && !crate::menu::input_type_takes_text(&ty) =>
                {
                    KeyOwner::Activator
                }
                _ => KeyOwner::Text,
            },
            FocusTarget::Editor(_) => KeyOwner::Text,
            FocusTarget::Node(id) => {
                if crate::focus_registry::wants_ime(self.doc_key(), id) {
                    KeyOwner::Text
                } else if tag_and_type(id).0.as_deref() == Some("select") {
                    KeyOwner::Select
                } else {
                    KeyOwner::Activator
                }
            }
            FocusTarget::Surface(_) | FocusTarget::Select(_) => KeyOwner::AllKeys,
            FocusTarget::None => KeyOwner::None,
        }
    }

    /// Try the menu chords for a key press the shell has not yet handed the
    /// app, answering whether one ran — in which case the shell swallows the
    /// key. A keystroke the focused control keeps runs nothing
    /// ([`crate::menu::chord_yields_to`]): a bare key a text field, select,
    /// button or surface acts on (#1169, #1290), and AltGr text typed into a
    /// text field, which Windows reports as Ctrl+Alt (#934, #1291).
    ///
    /// `key_without_modifiers` is winit's layout-resolved key for this press,
    /// ignoring Shift/Caps — issue #1170's letter-by-character matching reads
    /// it to answer "what does this layout type for the key the user pressed",
    /// and the AltGr test compares `text` against it. `text` is winit's
    /// `KeyEvent::text`.
    #[cfg(feature = "windowing")]
    pub(crate) fn try_menu_shortcut(
        &self,
        mods: Modifiers,
        key: winit::keyboard::KeyCode,
        key_without_modifiers: &winit::keyboard::Key,
        text: Option<&str>,
    ) -> bool {
        // An open runtime popup (the text context menu, a `<select>` list)
        // owns the keyboard, as a native popup menu does: no chord runs under
        // it, and the key goes on to the popup (#822).
        if self.open_text_menu.is_some() || self.is_select_open() {
            return false;
        }
        let unmodified = match key_without_modifiers {
            winit::keyboard::Key::Character(s) => Some(s.as_str()),
            _ => None,
        };
        let alt_graph_text = rinch_platform::is_alt_graph_text(
            rinch_platform::alt_graph_is_ctrl_alt(),
            mods,
            text,
            unmodified,
        );
        crate::menu::match_shortcut(
            mods.ctrl,
            mods.meta,
            mods.alt,
            mods.shift,
            key,
            key_without_modifiers,
            self.key_owner(),
            alt_graph_text,
        )
    }
}

/// `ImeState::change_to`, the decision the desktop shell and an embed host
/// share (#1147).
#[cfg(test)]
mod ime_change_tests {
    use super::{ElementBounds, ImeChange, ImeState};

    const A: ElementBounds = ElementBounds {
        x: 12.0,
        y: 30.0,
        width: 1.0,
        height: 18.0,
    };
    const B: ElementBounds = ElementBounds {
        x: 47.0,
        y: 30.0,
        width: 1.0,
        height: 18.0,
    };

    fn on(area: Option<ElementBounds>) -> ImeState {
        ImeState {
            enabled: true,
            cursor_area: area,
        }
    }

    #[test]
    fn each_request_is_made_once_and_only_on_a_change() {
        let mut applied = ImeState::default();
        assert_eq!(applied.change_to(ImeState::default()), None);
        assert_eq!(
            applied.change_to(on(Some(A))),
            Some(ImeChange::Enable {
                cursor_area: Some(A)
            })
        );
        assert_eq!(applied.change_to(on(Some(A))), None);
        assert_eq!(
            applied.change_to(on(Some(B))),
            Some(ImeChange::Update { cursor_area: B })
        );
        // An Update is made once: the moved caret is now the applied one.
        assert_eq!(applied.change_to(on(Some(B))), None);
        // A caret that goes away asks for nothing, and its return moves the box.
        assert_eq!(applied.change_to(on(None)), None);
        assert_eq!(
            applied.change_to(on(Some(B))),
            Some(ImeChange::Update { cursor_area: B })
        );
        // Off: the area it reports does not matter, and nothing is asked twice.
        let off = ImeState {
            enabled: false,
            cursor_area: Some(A),
        };
        assert_eq!(applied.change_to(off), Some(ImeChange::Disable));
        assert_eq!(applied.change_to(off), None);
        // Back on with no caret yet: an Enable without an area.
        assert_eq!(
            applied.change_to(on(None)),
            Some(ImeChange::Enable { cursor_area: None })
        );
    }
}

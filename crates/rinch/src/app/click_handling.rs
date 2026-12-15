//! Click handling: processes mouse clicks with hit testing.

use super::*;

/// The glyph a `password` field is laid out with, one per character.
const PASSWORD_BULLET: &str = "\u{2022}";

/// A field's text as Parley laid it out for paint, plus where that text sits
/// in the field's border box. See [`RinchApp::input_text_layout`].
pub(super) struct InputTextLayout {
    pub layout: parley::layout::Layout<peniko::Brush>,
    /// The field's real value (a password field's layout is over bullets).
    pub value: String,
    pub is_password: bool,
    /// Where the layout's origin sits in the field's border box, logical px
    /// (`rinch_dom::form_control::field_text_origin`): the text column, a
    /// single-line input's centring, and the field's scroll — horizontal for
    /// an `<input>` (#1721), vertical for a `<textarea>` (#827) — all in it.
    pub origin_x: f32,
    pub origin_y: f32,
}

impl RinchApp {
    // ── Click handling ───────────────────────────────────────────────────

    pub(super) fn handle_click(
        &mut self,
        x: f32,
        y: f32,
        scale_factor: f64,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Vec<AppAction> {
        self.handle_click_with_button(
            x,
            y,
            scale_factor,
            MouseButton::Left,
            viewport_width,
            viewport_height,
        )
    }

    pub(super) fn handle_click_with_button(
        &mut self,
        x: f32,
        y: f32,
        _scale_factor: f64,
        button: MouseButton,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Vec<AppAction> {
        let mut actions = Vec::new();
        let Some(doc) = self.doc.clone() else {
            return actions;
        };
        let doc = &doc;

        // An open native `<select>` popup took the press first, in
        // `handle_event` (`handle_open_select_press`): a press on the list
        // never gets here, and one elsewhere closed it before coming on.

        // ── Phase 0: render surface detection ────────────────────────
        // Check if the click lands on a render surface. If so, dispatch
        // the event, set focus, and return early.
        {
            let surface_hit = {
                let d = doc.borrow();
                if let Some(hit_id) = self.shared_hit(&d, x, y) {
                    Self::find_render_surface_at_full(&d.tree, hit_id, x, y)
                } else {
                    None
                }
            };

            if let Some((surface_id, surface_node, local_x, local_y)) = surface_hit {
                // Dispatch the press to the surface (every click, regardless of
                // whether focus changes), and give it the pointer until the
                // release: its moves and its release go to this surface
                // wherever they happen (`SurfaceEvent`'s capture note).
                // A press of another button while this pointer already holds
                // a surface is a chord: the first press keeps its capture
                // until its own button comes up (#1087).
                let pointer = crate::render_surface::current_pointer(true);
                if !self
                    .surface_captures
                    .iter()
                    .any(|c| c.pointer == pointer.id && c.button != button)
                {
                    self.surface_captures.retain(|c| c.pointer != pointer.id);
                    self.surface_captures.push(super::SurfaceCapture {
                        pointer: pointer.id,
                        device: pointer,
                        button,
                        surface: surface_id,
                        node: surface_node,
                    });
                }
                crate::render_surface::dispatch_surface_pointer(
                    surface_id,
                    crate::render_surface::PointerPhase::Down(
                        crate::render_surface::SurfaceMouseButton::from_platform(button),
                    ),
                    local_x,
                    local_y,
                    pointer,
                );

                // Take keyboard focus through the arbiter: it tears down whatever
                // was focused before (input / CE / editor / a prior surface), then
                // we register this surface. `set_focused_surface` dispatches
                // `FocusGained` (and `FocusLost` to any prior surface) — surfaces
                // are routed by `FocusTarget::Surface` now, not the old keyboard
                // interceptor hijack.
                if self.set_focus_target(FocusTarget::Surface(surface_id)) {
                    crate::render_surface::set_focused_surface(Some(surface_id));
                }

                actions.push(AppAction::RequestRedraw);
                return actions;
            }

            // Clicking outside any surface drops surface focus (the arbiter's
            // teardown dispatches FocusLost). Other targets are taken below.
            if matches!(self.focus_target, FocusTarget::Surface(_)) {
                self.set_focus_target(FocusTarget::None);
            }
        }

        // ── Phase 0.5: a press on a native <select> ──────────────────
        // A press on a closed `<select>` (its options are display:none, so the
        // hit lands on the control itself) is the control's, and consumed.
        //
        // The primary button opens the combobox popup (issue #1111), which
        // then holds the keyboard. Two presses open nothing and focus the
        // control instead, as a browser's mousedown does whatever the button
        // (#452): a right or middle press, which a browser's list ignores
        // (the right one's `contextmenu` was offered before this path runs),
        // and the press that closed this control's open list (#3457) —
        // Chrome cancels a popup that its dismissing press re-opened. A
        // disabled control takes neither (`focus_select_control`). Returning
        // skips nothing these presses need: the focus move below has already
        // blurred an editor or committed a field, as phase 2 and 3 would,
        // and a right or middle press dispatches no `data-rid` (#1093).
        {
            let select_hit = {
                let d = doc.borrow();
                self.shared_hit(&d, x, y)
                    .and_then(|hid| Self::select_ancestor(&d.tree, hid))
            };
            if let Some(select_id) = select_hit {
                if button == MouseButton::Left && self.select_closed_by_press != Some(select_id) {
                    self.open_select_popup(select_id, viewport_width, viewport_height);
                } else {
                    self.focus_select_control(select_id);
                }
                actions.push(AppAction::RequestRedraw);
                return actions;
            }
        }

        // ── Phase 1: editor focus management (short borrow) ─────────
        // A click that misses every `data-rid` handler blurs the focused editor
        // (unless it lands inside the editor's own container chrome). A click
        // that *hits* a `data-rid` (e.g. a toolbar button) preserves editor
        // focus so "click Bold, keep typing" works (audit S2) and falls through
        // to Phase 3 to dispatch the handler. `data-nofocus` says the same
        // thing explicitly (issue #312), and covers the toolbar chrome *around*
        // the buttons — its blank space must not blur the editor either.
        // Left-clicks inside the editor are handled earlier by
        // `try_new_editor_click` and never reach here.
        enum ClickFocus {
            /// Hit a `data-rid` handler or a `data-nofocus` region — preserve
            /// editor focus, continue.
            PreserveEditor,
            /// Nothing under the click asked for the editor's focus to be kept
            /// — blur the editor if the press landed outside it.
            Blur,
            /// No hit at all.
            NoHit,
        }

        let click_focus = {
            let d = doc.borrow();
            if let Some(hit_id) = self.shared_hit(&d, x, y) {
                let mut preserves = false;
                // From where the click walk starts (an inline handler in a
                // paragraph is on the way: phase 3 runs it), up to the hit.
                let start = self.shared_event_target(&d, x, y);
                let mut inline = start.filter(|&s| s != hit_id);
                while let Some(nid) = inline {
                    if nid == hit_id {
                        break;
                    }
                    let Some(node) = d.tree.get(nid) else { break };
                    if node.attributes().contains_key("data-rid") || Self::node_is_nofocus(node) {
                        preserves = true;
                        break;
                    }
                    inline = node.parent;
                }
                let mut walk = (!preserves).then_some(hit_id);
                while let Some(nid) = walk {
                    if let Some(node) = d.tree.get(nid) {
                        if node.attributes().contains_key("data-rid") || Self::node_is_nofocus(node)
                        {
                            preserves = true;
                            break;
                        }
                        // The **box** tree (#566). An anonymous block box is
                        // not in the element tree, so a walk that hit one — the
                        // blank area of a mixed-content toolbar is exactly that
                        // — must step through it to reach the container that
                        // carries the attribute, or it reports no
                        // `data-nofocus` region above it and blurs the editor a
                        // press was supposed to protect. Pinned by
                        // `a_nofocus_toolbar_is_found_through_an_anonymous_box`.
                        walk = rinch_dom::RinchDocument::box_tree_parent(&d.tree.nodes, nid);
                    } else {
                        break;
                    }
                }
                if preserves {
                    ClickFocus::PreserveEditor
                } else {
                    ClickFocus::Blur
                }
            } else {
                ClickFocus::NoHit
            }
        }; // d dropped here

        // ── Phase 2: apply the focus change ─────────────────────────
        match click_focus {
            ClickFocus::Blur => {
                // A click on the focused editor's OWN chrome (padding / empty
                // area) is not a blur — only blur when the click landed outside
                // its container. (Left clicks inside the editor never reach here:
                // they short-circuit in `try_new_editor_click`. This covers
                // right-click and clicks elsewhere in the window.)
                #[cfg(feature = "windowing")]
                if let FocusTarget::Editor(focused) = self.focus_target
                    && self.editor_container_at(x, y) != Some(focused)
                {
                    self.set_focus_target(FocusTarget::None);
                }
            }
            ClickFocus::PreserveEditor => {
                // Editor focus preserved — fall through to Phase 3 for the
                // `data-rid` dispatch (the toolbar-button case).
            }
            ClickFocus::NoHit => {
                return actions;
            }
        }

        // ── Phase 2.5: selectable text detection ─────────────────────
        // If we didn't land on a CE element, check if we hit selectable text.
        // Gather data from the doc borrow, then mutate after dropping the borrow.
        enum TextSelAction {
            StartSelection { ifc_node_id: u64, offset: usize },
            Clear,
            Keep,
        }
        // A left press only (issue #1087): a right or middle press — a
        // context menu, or a chord while the left button drags a selection —
        // leaves the selection, and a selection drag in progress, alone.
        let mut started_selection = false;
        self.held_link_click = None;
        let text_sel_action = if button != MouseButton::Left {
            TextSelAction::Keep
        } else {
            let d = doc.borrow();
            // A press on a picture starts no selection: Chrome drags the
            // image from there, selecting nothing (#2259).
            let on_picture = |hit: u64| {
                !self.modifier_state().shift
                    && d.tree
                        .get(hit)
                        .is_some_and(|n| matches!(n.tag(), Some("img")))
            };
            if let Some(hit_id) = self.shared_hit(&d, x, y)
                && !on_picture(hit_id)
            {
                if let Some(ifc_node_id) = Self::selectable_at(&d.tree, hit_id, x, y) {
                    let offset = Self::compute_ifc_offset_from_click(&d.tree, ifc_node_id, x, y);
                    TextSelAction::StartSelection {
                        ifc_node_id,
                        offset,
                    }
                } else {
                    TextSelAction::Clear
                }
            } else {
                TextSelAction::Clear
            }
        };
        match text_sel_action {
            TextSelAction::StartSelection {
                ifc_node_id,
                offset,
            } => {
                let shift = self.modifier_state().shift;
                self.start_text_selection(ifc_node_id, offset, self.click_count, shift, (x, y));
                started_selection = true;
                actions.push(AppAction::RequestRedraw);
            }
            TextSelAction::Clear => {
                self.clear_text_selection();
            }
            TextSelAction::Keep => {}
        }

        // ── Phase 3: normal click handling (data-oninput, data-rid) ─
        let d = doc.borrow();
        let Some(hit_id) = self.shared_hit(&d, x, y) else {
            return actions;
        };

        // Walk up from hit target to detect text input focus: a text control
        // by its element, whether or not the app listens to it (#2585), or a
        // custom control carrying `data-oninput`. This must happen before the
        // data-rid walk which may return early.
        let mut found_input_focus: Option<(u64, Option<usize>, String)> = None; // (node_id, handler_id, value)
        {
            let mut check = Some(hit_id);
            while let Some(nid) = check {
                if let Some(node) = d.tree.get(nid) {
                    if node.attributes().contains_key("data-oninput")
                        || Self::node_is_text_entry(node)
                    {
                        // A disabled field takes no claim from a press either
                        // (issue #315). Resolving to "no input claim" rather
                        // than continuing the walk is deliberate: a disabled
                        // `<input>` inside a clickable card must not hand the
                        // card's own handler an input focus it never asked for
                        // — the walk stops at the field on the enabled path
                        // too.
                        if !Self::node_is_disabled_in_tree(&d.tree, nid)
                            && let Some(handler_id) = Self::text_field_handler(node)
                        {
                            let value = rinch_dom::form_control::control_value(&d.tree.nodes, nid)
                                .map(|v| v.into_owned())
                                .unwrap_or_default();
                            found_input_focus = Some((nid, handler_id, value));
                        }
                        break;
                    }
                    check = node.parent;
                } else {
                    break;
                }
            }
        }

        // Compute click-to-cursor byte offset if we're focusing an input
        let input_cursor_offset = if let Some((nid, _, _)) = found_input_focus {
            Some(Self::compute_input_cursor_from_click(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                nid,
                x,
                y,
            ))
        } else {
            None
        };

        // Whether this press leaves the current claim alone: it resolves to the
        // keyboard-focused generic node itself (the ring already dropped on
        // mousedown), or it declines to move focus at all (`data-nofocus`,
        // issue #312 — which protects an `<input>` or surface claim too, not
        // just a node's). Anything else blurs.
        //
        // `resolve_click_focus` is the same policy the mousedown claim applies
        // (issue #316, item 3). This used to accept *any* ancestor, so a press
        // on a nested focusable — or on an `<input>` — inside the focused node
        // read as "still inside it" and the outer node kept the keyboard while
        // the user interacted with something else. Every button's press has
        // already run that claim (`claim_press_focus`, issue #452 for the
        // right/middle path, which used to run none and so released the outer
        // node to nobody) and installed its answer, so the two agree by
        // construction and this branch does nothing on a fresh tree.
        //
        // Deliberately re-resolved rather than threaded down from the claim:
        // between the two, `fire_focus_work` runs user code that may re-render
        // the clicked subtree, and node ids are recycled slab indices — this
        // `hit_id` is a *fresh* hit test, so it must be compared against a
        // resolution from the same tree, not a possibly-stale id.
        // From the element pressed, as the claim walked (#2648).
        let pressed = self.shared_target(&d, x, y).unwrap_or(hit_id);
        let press_keeps_claim = match Self::resolve_click_focus(&d.tree, Some(pressed)) {
            PressFocus::Preserve => true,
            PressFocus::Node(nid) => self.focus_target == FocusTarget::Node(nid),
            PressFocus::Release => false,
        };

        // Pre-resolve the click's claim (data-rid / data-drag-window) BEFORE
        // any focus change below: a blurred input's `data-onchange` commit
        // (issue #226) is user code that may re-render the clicked subtree, and
        // node ids are recycled slab indices — walking with the stale `hit_id`
        // after the commit dispatched an unrelated element's handler in the
        // #244 review's empirical probe. The claim is re-verified against the
        // post-commit tree before dispatching.
        //
        // The liveness probe is what keeps a *stale* `data-rid` from swallowing
        // the click. Disposing a scope frees its handlers (issue #141) but
        // nothing strips the attribute from a node that outlives them, and this
        // walk commits to the first node carrying one — so without the probe a
        // dead button would consume clicks that belong to the row, backdrop or
        // modal wrapping it, silently and permanently.
        enum ClickClaim {
            /// (node_id, handler_id, the node is a `BACKDROP_ATTRIBUTE` backdrop)
            Rid(u64, usize, bool),
            DragWindow,
        }
        // The link the press went through on its way to the claim
        // (`events::click_link`): the nearest `<a href>` from the hit up.
        // An IFC's text is hit as its root, so the walk starts at the text
        // node under the point (`text_node_at`): an inline `<a>` or `onclick`
        // span in a paragraph is on the way, as in a browser.
        let mut click_link: Option<String> = None;
        let click_claim = {
            let mut claim = None;
            let mut cur = Some(self.shared_event_target(&d, x, y).unwrap_or(hit_id));
            while let Some(node_id) = cur {
                let Some(node) = d.tree.get(node_id) else {
                    break;
                };
                if click_link.is_none()
                    && node.tag() == Some("a")
                    && let Some(href) = node.attributes().get("href")
                {
                    click_link = Some(href.to_string());
                }
                if let Some(rid_str) = node.attributes().get("data-rid")
                    && let Ok(handler_id) = rid_str.parse::<usize>()
                    && events::has_click_handler(events::EventHandlerId(handler_id))
                {
                    let backdrop = node
                        .attributes()
                        .get(events::BACKDROP_ATTRIBUTE)
                        .is_some_and(rinch_core::dom::data_attr_is_on);
                    claim = Some(ClickClaim::Rid(node_id, handler_id, backdrop));
                    break;
                }
                if node.attributes().contains_key("data-drag-window") {
                    claim = Some(ClickClaim::DragWindow);
                    break;
                }
                cur = node.parent;
            }
            claim
        };

        // A left press on a `<label>` (issue #866) activates the label's
        // control once the press's own click has run — resolved here, on the
        // tree as pressed, and re-checked after that click
        // (`activate_label_control`).
        let label_press = if button == MouseButton::Left {
            Self::pressed_label(&d.tree, hit_id)
                .and_then(|label| Some((label, Self::labeled_control(&d.tree, label)?)))
        } else {
            None
        };

        // Drop the borrow before calling methods that re-borrow self.doc
        drop(d);

        if let Some((nid, handler_id, value)) = found_input_focus {
            // Drain the text-selection channel *before* doing anything else
            // (review of #1325 round 2, finding 1): a `set_selection_range()`
            // posted for this node and not yet drained — `drain_pending_text_selection`
            // runs at per-frame checkpoints separate from click dispatch, so
            // "post, then click, same tick, no drain in between" is the
            // ordinary case, not a contrived one — would otherwise still be
            // sitting in the lower-level `PENDING_TEXT_SELECTIONS` channel
            // when the click's own `self.pending_text_selection.remove(&nid)`
            // below runs, clearing a map that request had not reached yet.
            // Drained here, it lands in `pending_text_selection` (applied
            // live, since nothing has focused `nid` yet to race it) and the
            // `remove(&nid)` below then clears exactly that entry.
            self.drain_pending_text_selection();
            // Take input focus through the arbiter: tears down a prior surface /
            // CE / editor / different input (re-clicking the same input is a no-op
            // teardown, so we just move its cursor below). The blurred input's
            // change commit is deferred until this input's state is installed —
            // the handler is user code and may rewrite the very input being
            // focused (#244 review).
            let (focus_changed, work) = self.set_focus_target_deferred(FocusTarget::Input(nid));
            // A re-click inside the already-focused input absorbs the DOM value
            // into the buffer below without moving the baseline, so a write that
            // landed since the last frame would look like a user edit and commit
            // `onchange` by itself. Adopt it first, under the baseline rule (a
            // no-op on a fresh focus: the teardown cleared the state).
            self.adopt_focused_input_value_from_dom();
            self.focused_input_handler_id = handler_id;
            self.focused_input_value = value.clone();
            self.focused_input_node_id = Some(nid);
            if focus_changed {
                // A fresh gesture: snapshot the commit baseline (issue #226). A
                // re-click inside the already-focused input is a caret move —
                // the gesture (and its baseline) continues.
                self.focused_input_baseline = value.clone();
            }

            // Create EditableState from the current value. A primary press
            // selects as Chrome's does (#3255): by its click count, from the
            // anchor with Shift held in the field already focused, and holds
            // the pointer for a drag-select.
            let byte_offset = input_cursor_offset.unwrap_or(value.len());
            let selection = if button == MouseButton::Left {
                let prior = self
                    .focused_input_state
                    .as_ref()
                    .filter(|_| !focus_changed)
                    .map(|s| s.selection.clone());
                self.press_field_selection(nid, &value, byte_offset, prior.as_ref())
            } else {
                // Another button's press ends a held drag-select: its caret
                // (the context menu's rule) is not the drag's to move.
                self.release_field_select();
                Selection::cursor(byte_offset)
            };
            let mut state = EditableState::new(StringDocument::with_text(&value));
            state.selection = selection;
            self.focused_input_state = Some(state);
            // The click just placed the caret itself, which supersedes any
            // `set_selection_range()`/`select()` stashed for this node before
            // it was focused — the same way a browser's click overrides a
            // pending `setSelectionRange()`. Clearing it (rather than only
            // `try_focus_input` clearing its own stash reads) is what stops a
            // stale pre-click request from reappearing on a *later*
            // programmatic/Tab focus (review of #1325, finding 1).
            self.pending_text_selection.remove(&nid);
            self.sync_input_cursor_to_dom();
            self.scene_dirty = true;

            // Installation complete: fire the blurred input's commit, then adopt
            // any rewrite its handler made to THIS input (the Enter path's
            // pattern — a no-op when the DOM value already matches, so the
            // click-placed caret survives the common case).
            let commit_fired = Self::fire_focus_work(work);
            if commit_fired {
                self.adopt_focused_input_value_from_dom();
                self.focused_input_baseline = self.focused_input_value.clone();
            }
            // A press in a text field is the user's interaction (#2862).
            if self.focused_input_node_id == Some(nid) {
                self.spell_user_focus(nid);
            }
        } else if !press_keeps_claim
            && matches!(
                self.focus_target,
                FocusTarget::Input(_) | FocusTarget::Surface(_) | FocusTarget::Node(_)
            )
        {
            // Clicked a non-input target: drop input/surface/generic-node focus.
            // Editor focus is preserved here so its toolbar buttons (data-rid,
            // dispatched below) keep working; an empty/non-toolbar click already
            // blurred the editor in Phase 2 (`ClickFocus::Blur`).
            self.set_focus_target(FocusTarget::None);
        }

        // A `data-rid` is a `click`, and a browser clicks for the primary
        // button only (issue #1093): a right press is a `contextmenu` (its
        // `data-oncontextmenu` claim was offered before this path runs), a
        // middle press an `auxclick`, which rinch has no attribute for. The
        // press still claimed the `data-rid` above — so it stops the walk, and
        // a right press on a titlebar button does not drag the window — but it
        // dispatches nothing. Everything above (focus, the input caret, a
        // blurred field's commit) applies to every button, as a browser's
        // `mousedown` does; `data-onmousedown` / `data-onmouseup` fire for
        // every button before this path is reached.
        //
        // A **backdrop** (`BACKDROP_ATTRIBUTE`) is the exception: dismissing an
        // overlay on a press outside it is a `mousedown` of any button, so its
        // `data-rid` runs for every button.
        let click_claim = match click_claim {
            Some(ClickClaim::Rid(_, _, false)) if button != MouseButton::Left => return actions,
            claim => claim,
        };

        // Dispatch the pre-resolved click claim. For a data-rid claim the node
        // is re-verified against the (possibly commit-mutated) tree: it must
        // still carry the SAME handler id, still live — a re-rendered or
        // recycled slot fails the check and the click lands nowhere, exactly
        // like a browser click on an element that was removed under the
        // pointer.
        match click_claim {
            Some(ClickClaim::Rid(node_id, handler_id, _)) => {
                let d = doc.borrow();
                let still_valid = d
                    .tree
                    .get(node_id)
                    .and_then(|n| n.attributes().get("data-rid"))
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|h| {
                        h == handler_id
                            && events::has_click_handler(events::EventHandlerId(handler_id))
                    });
                if !still_valid {
                    return actions;
                }
                let text_hit = Self::compute_text_hit_info(&d.tree, hit_id, x, y);
                drop(d);
                // A press on a link in selectable text: a click follows it,
                // a drag selects it. Its click waits for the release
                // (`release_held_link_click`); a double or triple click
                // selects and follows nothing.
                if started_selection && click_link.is_some() {
                    if self.click_count == 1 {
                        self.held_link_click = Some(HeldLinkClick {
                            node_id,
                            handler_id,
                            text_hit,
                            at: (x, y),
                            viewport: (viewport_width, viewport_height),
                            link: click_link,
                        });
                    }
                    actions.push(AppAction::RequestRedraw);
                    return actions;
                }
                self.dispatch_rid_click(
                    node_id,
                    handler_id,
                    text_hit,
                    (x, y),
                    button,
                    (viewport_width, viewport_height),
                    click_link,
                );
                if let Some((label, control)) = label_press {
                    self.activate_label_control(
                        label,
                        control,
                        Some(node_id),
                        (x, y),
                        (viewport_width, viewport_height),
                    );
                }
                actions.push(AppAction::RequestRedraw);
                return actions;
            }
            Some(ClickClaim::DragWindow) => {
                actions.push(AppAction::DragWindow);
                return actions;
            }
            None => {
                if let Some((label, control)) = label_press {
                    self.activate_label_control(
                        label,
                        control,
                        None,
                        (x, y),
                        (viewport_width, viewport_height),
                    );
                    actions.push(AppAction::RequestRedraw);
                }
            }
        }
        actions
    }

    /// Dispatch a `data-rid` click on `node_id`, with the click context a
    /// handler reads (and `link`, the `<a href>` the press went through, for
    /// `events::click_link`), then apply the focus and selection requests it
    /// posted.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_rid_click(
        &mut self,
        node_id: u64,
        handler_id: usize,
        text_hit: events::TextHitInfo,
        (x, y): (f32, f32),
        button: MouseButton,
        (viewport_width, viewport_height): (f32, f32),
        link: Option<String>,
    ) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let d = doc.borrow();
        // The element bounds a handler reads are the bounds it is
        // *painted* at, which is what rinch-web already reports here
        // (`getBoundingClientRect`) and what `Drag::percent()` divides
        // by. The hand-rolled parent-chain sum this replaces composed no
        // transform and had no `position: fixed` exception, so a slider
        // inside the `translate(-50%, -50%)` centring idiom measured
        // itself against a box nobody can see (#203). Hit testing works
        // in layout pixels, so the painted box is asked for at scale 1.
        let (elem_x, elem_y, elem_w, elem_h) = painted_element_box(&d.tree, node_id);

        events::set_click_context(events::ClickContext {
            mouse_x: x,
            mouse_y: y,
            element_x: elem_x,
            element_y: elem_y,
            element_width: elem_w,
            element_height: elem_h,
            text_hit,
            viewport_width,
            viewport_height,
            // The button that pressed (issue #1087): a pointer-capture
            // `Drag` armed from this handler ends on that button's
            // release. Only a left press reaches a `data-rid`, or a
            // press of any button a backdrop (#1093).
            button: Self::core_button(button),
            modifiers: self.modifier_state(),
        });
        events::set_click_ancestors(Self::collect_click_ancestors(&d.tree, node_id));

        drop(d);
        events::set_click_link(link);
        events::dispatch_event(events::EventHandlerId(handler_id));
        events::set_click_link(None);
        // Process any pending focus request from the event handler
        // (e.g., a handler may call request_focus on an input element).
        // No layout has run since the handler mutated state, so an
        // overlay request is re-parked rather than resolved against the
        // pre-open tree (issue #695).
        // The drain applies a pending set_selection_range()/select()
        // (issue #552) after the focus request, so a selection posted
        // alongside a focus() for the same node lands on the input the
        // focus request just focused.
        self.drain_focus_requests(false);
    }

    // ── Label activation (issue #866) ────────────────────────────────────

    /// The `<label>` a press on `hit` activates, if any: the nearest `<label>`
    /// ancestor-or-self, unless the walk meets **interactive content** first —
    /// a press on a `<button>`, a link or the control itself inside a label is
    /// that element's alone, as in Chrome (whose label handler returns for a
    /// target inside interactive content). A `<label>` is interactive content
    /// too, so of nested labels only the innermost acts.
    pub(super) fn pressed_label(tree: &rinch_dom::NodeTree, hit: u64) -> Option<u64> {
        let mut cur = Some(hit);
        while let Some(nid) = cur {
            let node = tree.get(nid)?;
            if node.tag() == Some("label") {
                return Some(nid);
            }
            if Self::is_interactive_content(node) {
                return None;
            }
            // The box tree, as the claim walks above: an anonymous box a press
            // can land on is not in the element tree (#566).
            cur = rinch_dom::RinchDocument::box_tree_parent(&tree.nodes, nid);
        }
        None
    }

    /// HTML's *interactive content* (minus `<label>`, which
    /// [`Self::pressed_label`] tests first): what a press inside a label keeps
    /// for itself. A `tabindex` does not make an element interactive content —
    /// Chrome 156 forwards a press on a `<span tabindex>` inside a label.
    fn is_interactive_content(node: &rinch_dom::Node) -> bool {
        let has = |attr: &str| node.attributes().contains_key(attr);
        match node.tag() {
            Some("button" | "details" | "embed" | "iframe" | "select" | "textarea") => true,
            Some("a") => has("href"),
            Some("audio" | "video") => has("controls"),
            Some("img") => has("usemap"),
            Some("input") => !Self::input_is_hidden(node),
            _ => false,
        }
    }

    fn input_is_hidden(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("type")
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("hidden"))
    }

    /// HTML's *labelable elements*: what a label can label.
    fn is_labelable(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("button" | "meter" | "output" | "progress" | "select" | "textarea") => true,
            Some("input") => !Self::input_is_hidden(node),
            _ => false,
        }
    }

    /// A label's **labeled control** (HTML's `label.control`): with a `for`
    /// attribute, the first element in tree order in the label's tree with
    /// that `id`, if it is labelable — a `for` that names nothing labelable
    /// labels nothing, it does not fall back to a descendant; without one, the
    /// label's first labelable descendant in tree order.
    pub(super) fn labeled_control(tree: &rinch_dom::NodeTree, label: u64) -> Option<u64> {
        let node = tree.get(label)?;
        if let Some(for_id) = node.attributes().get("for") {
            let mut root = label;
            while let Some(parent) = tree.get(root).and_then(|n| n.parent) {
                root = parent;
            }
            let target = Self::first_in_tree_order(tree, root, &|n| {
                n.attributes().get("id").is_some_and(|id| id == for_id)
            })?;
            return tree
                .get(target)
                .is_some_and(Self::is_labelable)
                .then_some(target);
        }
        node.children
            .iter()
            .find_map(|&child| Self::first_in_tree_order(tree, child, &Self::is_labelable))
    }

    /// The first node of the subtree at `root` (itself included), in tree
    /// order, that `pred` accepts.
    fn first_in_tree_order(
        tree: &rinch_dom::NodeTree,
        root: u64,
        pred: &dyn Fn(&rinch_dom::Node) -> bool,
    ) -> Option<u64> {
        let mut stack = vec![root];
        while let Some(nid) = stack.pop() {
            // `root` and every id below it come from a walk of the tree.
            let Some(node) = tree.get_live(nid) else {
                continue;
            };
            if node.tag().is_some() && pred(node) {
                return Some(nid);
            }
            stack.extend(node.children.iter().rev().copied());
        }
        None
    }

    /// A label's activation behaviour, after the press's own click (issue
    /// #866): focus the label's control, then click it — the nearest live
    /// `data-rid` above the control, which is what a press on the control
    /// itself dispatches. Chrome 156's order for a press on a label is
    /// `click@label | focus@control | click@control`.
    ///
    /// Skipped when the label or its control changed under the press's own
    /// handler (re-checked on the tree as it is now; Chrome resolves the
    /// control after the label's listeners, and a label the handler replaced
    /// has nothing of rinch's left to forward to), and when the control is
    /// disabled — by its own `disabled` or a disabled `<fieldset>` — which
    /// Chrome neither focuses nor clicks.
    ///
    /// The control's `data-rid` is **not** dispatched again when it is the one
    /// the press already dispatched (`dispatched`): `Checkbox`, `Radio` and
    /// `Switch` put their handler on the `<label>` around the `<input>`, and a
    /// browser's second click there is the gesture duplicate rinch-web
    /// suppresses (#272). One press, one toggle.
    fn activate_label_control(
        &mut self,
        label: u64,
        control: u64,
        dispatched: Option<u64>,
        point: (f32, f32),
        viewport: (f32, f32),
    ) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let rid = {
            let d = doc.borrow();
            let still_labels =
                rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(label))
                    && d.tree.get(label).and_then(|n| n.tag()) == Some("label")
                    && Self::labeled_control(&d.tree, label) == Some(control);
            if !still_labels || Self::node_is_disabled_in_tree(&d.tree, control) {
                return;
            }
            let mut rid = None;
            let mut cur = Some(control);
            while let Some(nid) = cur {
                let Some(node) = d.tree.get(nid) else { break };
                if let Some(handler_id) = node
                    .attributes()
                    .get("data-rid")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&h| events::has_click_handler(events::EventHandlerId(h)))
                {
                    rid = Some((nid, handler_id));
                    break;
                }
                cur = node.parent;
            }
            rid
        };
        self.try_focus_input(control);
        // A press on a label that focused its text field (#2862).
        if self.focus_target == FocusTarget::Input(control) {
            self.spell_user_focus(control);
        }
        if let Some((node_id, handler_id)) = rid
            && dispatched != Some(node_id)
        {
            self.dispatch_rid_click(
                node_id,
                handler_id,
                events::TextHitInfo::default(),
                point,
                MouseButton::Left,
                viewport,
                None,
            );
        }
    }

    /// Compute text hit info for click-to-position in rich text editors.
    fn compute_text_hit_info(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        click_x: f32,
        click_y: f32,
    ) -> events::TextHitInfo {
        let mut block_index = 0usize;
        let mut block_node_id = None;
        let mut current = Some(hit_id);

        while let Some(node_id) = current {
            if let Some(node) = tree.get(node_id) {
                if let Some(idx_str) = node.attributes().get("data-block-index")
                    && let Ok(idx) = idx_str.parse::<usize>()
                {
                    block_index = idx;
                    block_node_id = Some(node_id);
                    break;
                }
                current = node.parent;
            } else {
                break;
            }
        }

        let Some(block_id) = block_node_id else {
            return events::TextHitInfo::default();
        };

        let Some(block_node) = tree.get(block_id) else {
            return events::TextHitInfo::default();
        };

        // The click in the block's own space — Parley's layout lives there, so a
        // transformed block still resolves to the character under the pointer
        // (#203). The parent-chain sum this replaces composed no transform and
        // made no `position: fixed` exception.
        let (local_x, local_y) = pointer_in_node(tree, block_id, click_x, click_y);
        let rel_x = local_x.max(0.0);
        let rel_y = local_y.max(0.0);

        rinch_dom::text_residency::ensure_shaped(tree, block_id);
        let byte_offset = if let Some(ref layout) = block_node.text_layout {
            // A caret never stands inside a grapheme cluster (#1684).
            // At the text drawn under the point (#2404).
            rinch_dom::text_query::grapheme_offset_in_inline(layout, rel_x, rel_y)
        } else if let Some(ref layout) = block_node.cached_text_parley {
            byte_offset_from_position(layout, rel_x, rel_y)
        } else {
            let mut offset = 0usize;
            for &child_id in &block_node.children {
                if let Some(child) = tree.nodes.get(child_id)
                    && let Some(ref layout) = child.cached_text_parley
                {
                    offset = byte_offset_from_position(layout, rel_x, rel_y);
                    break;
                }
            }
            offset
        };

        events::TextHitInfo {
            block_index,
            byte_offset,
            inline_root_node_id: block_id,
            valid: true,
        }
    }

    /// Compute the byte offset for a click position within a text input node.
    ///
    /// Rebuilds the Parley layout `paint_input_value` drew the field's text with
    /// — same font stack, same font context, same wrap width — and asks it which
    /// character the click landed on. The two layouts have to agree glyph for
    /// glyph, and so do the coordinate spaces: the click arrives in layout
    /// pixels, and the box's painted origin is where paint and hit testing say
    /// it is, IFC content-box offset included.
    pub(super) fn compute_input_cursor_from_click(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        click_x: f32,
        click_y: f32,
    ) -> usize {
        let Some(it) = Self::input_text_layout(tree, font_cx, layout_cx, node_id) else {
            return 0;
        };

        // The click in the field's own space, relative to its border-box origin
        // — the same descent paint makes, so the IFC content-box offset a field
        // a text flow positions needs is already inside it. A `<textarea>`
        // between two blocks is one: the anonymous block box the IFC wraps it in
        // clones the *containing block's* computed style (`ifc/anon_box_create.rs`), padding
        // included, and paint reads that padding when it hands
        // `paint_inline_layout` a content-box origin.
        let (box_x, box_y) = pointer_in_node(tree, node_id, click_x, click_y);

        // Into the layout's own space: the text origin paint draws at, the
        // field's scroll in it (#1721, #827), so the press lands on the
        // character painted under it.
        let local_x = (box_x - it.origin_x).max(0.0);
        let adjusted_y = (box_y - it.origin_y).max(0.0);

        // A caret never stands inside a grapheme cluster (#1684); a password
        // field's layout is over bullets, one per char, so it has none.
        let byte_offset = if it.is_password {
            byte_offset_from_position(&it.layout, local_x, adjusted_y)
        } else {
            rinch_dom::text_query::grapheme_offset_from_position(
                &it.layout, &it.value, local_x, adjusted_y,
            )
        };

        // For password fields, map display byte offset back to real value byte offset
        if it.is_password {
            let char_index = byte_offset / PASSWORD_BULLET.len();
            it.value
                .char_indices()
                .nth(char_index)
                .map(|(i, _)| i)
                .unwrap_or(it.value.len())
        } else {
            byte_offset
        }
    }

    /// The caret rect for byte `offset` of a field's value, in window px
    /// `(x, y, 1, line height)` — the inverse of
    /// [`Self::compute_input_cursor_from_click`], over the same layout, so a
    /// caret placed by a press and the rect reported for it agree glyph for
    /// glyph. `None` for an empty field (nothing to lay out) or a missing node.
    /// (A downstream caret: the tests' question. The runtime asks
    /// [`Self::input_caret_rect_with_affinity`] with the caret's own, #941.)
    #[cfg(test)]
    pub(super) fn input_caret_rect_for_offset(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        offset: usize,
    ) -> Option<(f32, f32, f32, f32)> {
        Self::input_caret_rect_with_affinity(
            tree,
            font_cx,
            layout_cx,
            node_id,
            offset,
            rinch_core::dom::CaretAffinity::Downstream,
        )
    }

    /// `Self::input_caret_rect_for_offset` for a caret with `affinity`: an
    /// upstream caret at a soft wrap is the end of the upper line, as paint
    /// draws it (#941).
    pub(super) fn input_caret_rect_with_affinity(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        offset: usize,
        affinity: rinch_core::dom::CaretAffinity,
    ) -> Option<(f32, f32, f32, f32)> {
        let it = Self::input_text_layout(tree, font_cx, layout_cx, node_id)?;
        // A password field is laid out as bullets: the value's byte offset
        // becomes a character count, then a bullet-text byte offset.
        let display_offset = if it.is_password {
            let clamped = offset.min(it.value.len());
            it.value[..clamped].chars().count() * PASSWORD_BULLET.len()
        } else {
            offset.min(it.value.len())
        };
        // Topped at the glyphs, as paint's caret is (#320).
        let (lx, ly) =
            rinch_dom::form_control::field_caret_position(&it.layout, display_offset, affinity);
        // The line box's height, from the same cursor geometry.
        let geometry = parley::layout::Cursor::from_byte_index(
            &it.layout,
            display_offset,
            match affinity {
                rinch_core::dom::CaretAffinity::Downstream => parley::layout::Affinity::Downstream,
                rinch_core::dom::CaretAffinity::Upstream => parley::layout::Affinity::Upstream,
            },
        )
        .geometry(&it.layout, 0.0);
        let line_h = (geometry.y1 - geometry.y0).max(1.0) as f32;
        // Into the border box (the text origin, scroll included), then
        // forward through the composed transform to the painted box (#203).
        let bx = (it.origin_x + lx) as f64;
        let by = (it.origin_y + ly) as f64;
        let (ax, ay) = rinch_dom::paint::point_from_painted_box(tree, node_id, 1.0, bx, by);
        let (_, ay2) =
            rinch_dom::paint::point_from_painted_box(tree, node_id, 1.0, bx, by + line_h as f64);
        Some((ax as f32, ay as f32, 1.0, (ay2 - ay).abs() as f32))
    }

    /// The box of the glyph cluster at byte `offset` of a field's value, in
    /// window px `(x, y, width, height)`, over the layout it is painted and
    /// hit-tested with ([`Self::input_text_layout`]: its text column, a
    /// single-line field's scroll and centring, bullets for a password field)
    /// and carried through the painted box's transform (the bounding box of its
    /// four corners, [`rinch_dom::paint::rect_from_painted_box`]) like
    /// [`Self::input_caret_rect_with_affinity`]. `None` for an empty field, a
    /// missing node or an offset past the value.
    #[cfg(feature = "debug")]
    pub(super) fn input_glyph_rect(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
        offset: usize,
    ) -> Option<(f32, f32, f32, f32)> {
        let it = Self::input_text_layout(tree, font_cx, layout_cx, node_id)?;
        // An offset inside a char is the char boundary before it, as
        // `painted_caret_rect` takes it (slicing there panics, review of
        // PR #1745).
        let mut offset = offset.min(it.value.len());
        while !it.value.is_char_boundary(offset) {
            offset -= 1;
        }
        let display_offset = if it.is_password {
            it.value[..offset].chars().count() * PASSWORD_BULLET.len()
        } else {
            offset
        };
        let g = rinch_dom::text_query::glyph_bounds_for_offset_layout(&it.layout, display_offset)?;
        // Topped where the caret is, over the glyphs (#320): the line box
        // above a field's glyphs holds its half-leading.
        let (_, top) = rinch_dom::form_control::field_caret_position(
            &it.layout,
            display_offset,
            rinch_core::dom::CaretAffinity::Downstream,
        );
        let bx = (it.origin_x + g.x) as f64;
        let by = (it.origin_y + top) as f64;
        let (x, y, w, h) = rinch_dom::paint::rect_from_painted_box(
            tree,
            node_id,
            1.0,
            (bx, by, g.width as f64, g.height as f64),
        );
        Some((x as f32, y as f32, w as f32, h as f32))
    }

    /// The Parley layout `paint_input_value` draws a field's text with, rebuilt
    /// with the app's own contexts — one builder, shared by the click→offset
    /// map and the offset→caret map so the two agree. `None` for a missing
    /// node or an empty value.
    pub(super) fn input_text_layout(
        tree: &rinch_dom::NodeTree,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<peniko::Brush>,
        node_id: u64,
    ) -> Option<InputTextLayout> {
        let node = tree.get(node_id)?;

        let value =
            rinch_dom::form_control::control_value(&tree.nodes, node_id).unwrap_or_default();
        let value = value.as_ref();
        if value.is_empty() {
            return None;
        }

        // Password masking: the layout is built over bullet text
        let is_password = node.attributes().get("type") == Some("password");
        let password_display;
        let display_text = if is_password {
            let total_chars = value.chars().count();
            password_display = PASSWORD_BULLET.repeat(total_chars);
            password_display.as_str()
        } else {
            value
        };

        // The builder paint draws with (`field_text_layout`, #827). Both
        // contexts are the app's own, never fresh ones: a
        // `FontContext::new()` here would re-scan the system on every click and
        // would not have the app's own registered typefaces in it at all, so it
        // would measure the text against a face the painter never used — and a
        // `LayoutContext::new()` would throw away its shaping caches once per
        // click for no gain.
        let layout = rinch_dom::form_control::field_text_layout(
            node,
            display_text,
            1.0,
            None,
            font_cx,
            layout_cx,
        );
        let scroll = rinch_dom::form_control::field_scroll(tree, font_cx, layout_cx, node_id);
        let (origin_x, origin_y) =
            rinch_dom::form_control::field_text_origin(node, &layout, 1.0, scroll);

        Some(InputTextLayout {
            layout,
            value: value.to_string(),
            is_password,
            origin_x,
            origin_y,
        })
    }

    /// Walk up from `hit_id` looking for a `data-render-surface` attribute.
    ///
    /// Returns `(surface_id, local_x, local_y)` where local coords are
    /// relative to the surface element's top-left corner.
    pub(crate) fn find_render_surface_at(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        screen_x: f32,
        screen_y: f32,
    ) -> Option<(usize, f32, f32)> {
        Self::find_render_surface_at_full(tree, hit_id, screen_x, screen_y)
            .map(|(sid, _nid, lx, ly)| (sid, lx, ly))
    }

    /// Like `find_render_surface_at` but also returns the surface's DOM node ID.
    pub(crate) fn find_render_surface_at_full(
        tree: &rinch_dom::NodeTree,
        hit_id: u64,
        screen_x: f32,
        screen_y: f32,
    ) -> Option<(usize, u64, f32, f32)> {
        let mut current = Some(hit_id);
        while let Some(nid) = current {
            if let Some(node) = tree.get(nid) {
                if let Some(id_str) = node.attributes().get("data-render-surface") {
                    if let Ok(surface_id) = id_str.parse::<usize>() {
                        let (local_x, local_y) =
                            Self::surface_local_coords(tree, nid, screen_x, screen_y);
                        return Some((surface_id, nid, local_x, local_y));
                    }
                }
                current = node.parent;
            } else {
                break;
            }
        }
        None
    }

    /// Compute screen-to-local coordinates for a surface DOM node.
    ///
    /// The surface's own space, not the painted box's origin subtracted: the
    /// app renders into a buffer sized from the surface's layout box, so a
    /// pointer inside a `transform: scale()` container has to come back divided
    /// rather than merely shifted (#203).
    pub(crate) fn surface_local_coords(
        tree: &rinch_dom::NodeTree,
        surface_dom_node: u64,
        screen_x: f32,
        screen_y: f32,
    ) -> (f32, f32) {
        if tree.get(surface_dom_node).is_none() {
            return (screen_x, screen_y);
        }
        pointer_in_node(tree, surface_dom_node, screen_x, screen_y)
    }
}

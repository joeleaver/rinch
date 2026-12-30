//! Click handling: processes mouse clicks with hit testing.

use super::click_target::{ClickAt, ClickClaim, click_claim};
use super::*;

impl RinchApp {
    // ── Click handling ───────────────────────────────────────────────────

    /// A right press's click: focus and the caret; no `data-rid` but a
    /// backdrop's.
    pub(super) fn handle_click_with_button(
        &mut self,
        x: f32,
        y: f32,
        _scale_factor: f64,
        button: MouseButton,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Vec<AppAction> {
        self.handle_click(
            (x, y),
            button,
            (viewport_width, viewport_height),
            ClickAt::Press,
        )
    }

    /// A press at `(x, y)` that nothing before it took: focus, the caret, a
    /// text selection, then the click. A press on a draggable runs it in two
    /// parts, and `at` says which this is: the focus is settled in one of them
    /// (`ClickAt::settles_focus`), here and nowhere else but
    /// `claim_press_focus`, which ran just before it.
    pub(super) fn handle_click(
        &mut self,
        (x, y): (f32, f32),
        button: MouseButton,
        (viewport_width, viewport_height): (f32, f32),
        at: ClickAt,
    ) -> Vec<AppAction> {
        let mut actions = Vec::new();
        let Some(doc) = self.doc.clone() else {
            return actions;
        };
        let doc = &doc;

        // An open native `<select>` popup took the press first, in
        // `handle_event` (`handle_open_select_press`): a press on the list
        // never gets here, and one elsewhere closed it before coming on.

        let settles_focus = at.settles_focus();
        let press_stands = self.press_work_stands(at, (x, y));

        // ── Phase 0: render surface detection ────────────────────────
        // Check if the click lands on a render surface. If so, dispatch
        // the event, set focus, and return early.
        if (press_stands || settles_focus)
            && self.press_render_surface(doc, x, y, button, (press_stands, settles_focus))
        {
            actions.push(AppAction::RequestRedraw);
            return actions;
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
        // disabled control takes neither: a press on it goes on below like one
        // on any element that takes no focus, and blurs what had it, or
        // focuses a focusable element around it (Chrome 159). Returning
        // skips nothing these presses need: the focus move below has already
        // blurred an editor or committed a field, as phase 2 and 3 would,
        // and a right or middle press dispatches no `data-rid` (#1093).
        //
        // In a draggable a mouse's press focuses the control and its release
        // opens the list, if the control still has the keyboard.
        if press_stands || settles_focus {
            let select_hit = {
                let d = doc.borrow();
                self.shared_hit(&d, x, y)
                    .and_then(|hid| Self::select_ancestor(&d.tree, hid))
                    .filter(|&id| !Self::node_is_disabled_in_tree(&d.tree, id))
            };
            if let Some(select_id) = select_hit {
                let opens = press_stands
                    && button == MouseButton::Left
                    && self.select_closed_by_press != Some(select_id)
                    && (settles_focus || self.focus_target == FocusTarget::Node(select_id));
                if opens {
                    self.open_select_popup(select_id, viewport_width, viewport_height);
                } else if settles_focus {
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
            /// The press settled the focus already.
            Settled,
        }

        let click_focus = {
            let d = doc.borrow();
            if !settles_focus {
                ClickFocus::Settled
            } else if let Some(hit_id) = self.shared_hit(&d, x, y) {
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
                // area) is not a blur, nor is one in a component its node views
                // draw — only blur when the click landed outside its container.
                // A field, button or surface in such a component has taken the
                // keyboard by now, or takes it below. (Left clicks in the
                // editor's own content never reach here: they short-circuit in
                // `try_new_editor_click`.)
                #[cfg(feature = "windowing")]
                if let FocusTarget::Editor(focused) = self.focus_target
                    && !self.point_is_in_editor(x, y, focused)
                {
                    self.set_focus_target(FocusTarget::None);
                }
            }
            ClickFocus::Settled => {}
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
        // leaves the selection, and a selection drag in progress, alone. So
        // does one on a `<button>` (Chrome 159: it starts none), and one
        // in a `data-nofocus` region while a field or editor has the keyboard
        // (`selection_owner`).
        let mut started_selection = false;
        self.held_link_click = None;
        let text_sel_action = if button != MouseButton::Left || at == ClickAt::HeldPress {
            TextSelAction::Keep
        } else {
            let d = doc.borrow();
            let pressed = self.shared_target(&d, x, y);
            let in_button = Self::in_unselectable_button(&d.tree, pressed);
            let kept_out = self.selection_is_the_holders()
                && Self::resolve_click_focus(&d.tree, pressed) == PressFocus::Preserve;
            // A press on a picture starts no selection: Chrome drags the
            // image from there, selecting nothing (#2259).
            let on_picture = |hit: u64| {
                !self.modifier_state().shift
                    && d.tree
                        .get(hit)
                        .is_some_and(|n| matches!(n.tag(), Some("img")))
            };
            if in_button || kept_out {
                TextSelAction::Keep
            } else if press_stands
                && let Some(hit_id) = self.shared_hit(&d, x, y)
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
        if settles_focus {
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
        // From the element pressed, as the claim walked (#2648). Never a
        // scrollbar: a press on one does not come here.
        let pressed = self.shared_target(&d, x, y).unwrap_or(hit_id);
        let press_keeps_claim = match Self::resolve_click_focus(&d.tree, Some(pressed)) {
            PressFocus::Preserve => true,
            PressFocus::Node(nid) => self.focus_target == FocusTarget::Node(nid),
            PressFocus::Control(_) | PressFocus::Release => false,
        };

        // Pre-resolve the click's claim (data-rid / data-drag-window) BEFORE
        // any focus change below: a blurred input's `data-onchange` commit
        // (issue #226) is user code that may re-render the clicked subtree, and
        // node ids are recycled slab indices — walking with the stale `hit_id`
        // after the commit dispatched an unrelated element's handler in the
        // #244 review's empirical probe. The claim is re-verified against the
        // post-commit tree before dispatching.
        //
        // `click_target.rs` has the walk. A click held for the release starts
        // from the element the release clicks, which may be none.
        let click_start = match at {
            ClickAt::Press => Some(self.shared_event_target(&d, x, y).unwrap_or(hit_id)),
            ClickAt::HeldPress => None,
            ClickAt::Release { target, .. } => target,
        };
        let (click_claim, click_link) =
            click_start.map_or((None, None), |start| click_claim(&d.tree, start, at));

        // A left press on a `<label>` (issue #866) activates the label's
        // control once the press's own click has run — resolved here, on the
        // tree as pressed, and re-checked after that click
        // (`activate_label_control`).
        let label_press = if button == MouseButton::Left {
            let on = match at {
                ClickAt::Press => Some(hit_id),
                ClickAt::HeldPress => None,
                ClickAt::Release { target, .. } => target,
            };
            on.and_then(|on| Self::pressed_label(&d.tree, on))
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
        } else if settles_focus
            && !press_keeps_claim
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
        if started_selection {
            // A double click or Shift+click has selected something already.
            self.claim_selection_for_page();
        }

        if at == ClickAt::HeldPress {
            // The pointer is the draggable's: a field focused in it starts no
            // drag-select.
            self.release_field_select();
            return actions;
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
            Some(ClickClaim::Rid {
                backdrop: false, ..
            }) if button != MouseButton::Left => return actions,
            claim => claim,
        };

        // Dispatch the pre-resolved click claim. For a data-rid claim the node
        // is re-verified against the (possibly commit-mutated) tree: it must
        // still carry the SAME handler id, still live — a re-rendered or
        // recycled slot fails the check and the click lands nowhere, exactly
        // like a browser click on an element that was removed under the
        // pointer.
        match click_claim {
            Some(ClickClaim::Rid {
                node: node_id,
                handler: handler_id,
                ..
            }) => {
                let d = doc.borrow();
                let still_valid = d
                    .tree
                    .get(node_id)
                    .and_then(|n| n.attributes().get("data-rid"))
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_some_and(|h| {
                        h == handler_id
                            && events::has_click_handler(events::EventHandlerId(handler_id))
                    })
                    // The commit may have disabled the control the press
                    // was on (a submit button a field's `onchange`
                    // disables), or one between it and the handler.
                    && !click_start
                        .is_some_and(|s| rinch_dom::click_is_kept_from(&d.tree, s, node_id));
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
                            text_hit,
                            at: (x, y),
                            viewport: (viewport_width, viewport_height),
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
}

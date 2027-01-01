//! A pointer press, primary or other button. Routed here from
//! `handle_event_inner`, after its preamble has healed a missed release and
//! given the press to an open popup or menu.

use super::click_target::ClickAt;
use super::event_dispatch::EventCx;
use super::*;

impl RinchApp {
    /// A primary-button press (`PlatformEvent::MouseDown` with the left
    /// button): `data-onmousedown`, a borderless window's resize edge, the
    /// scrollbar thumb and track, the editor, surfaces and the click logic.
    pub(super) fn on_primary_press(
        &mut self,
        x: f32,
        y: f32,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) {
        let EventCx { vp_w, vp_h, .. } = cx;
        // A missed release was already healed at the top of
        // `handle_event`, ahead of the text menu (issue #381).

        // The scrollbar the press is on, looked up once and before any
        // handler of this press: the press is its scroller's, for the
        // handler, the focus and the scroll alike.
        let mut scrollbar_hit = self.scrollbar_at(x, y);
        let bar = scrollbar_hit.as_ref().map(|hit| hit.node_id);

        // What a click held for the release is on, before any handler of
        // this press can remove it.
        self.arm_press_target(x, y, bar);
        let pressed = self.press_target();
        let was_on_draggable = self.draggable_at(x, y).is_some();

        // Additive: fire data-onmousedown before the resize/drag/scroll/
        // click logic below (which can early-return).
        let handled = self.dispatch_mouse_attr(
            "data-onmousedown",
            bar,
            (x, y),
            events::MouseButton::Left,
            (vp_w, vp_h),
        );
        if handled && let Some(hit) = &scrollbar_hit {
            scrollbar_hit = self.scrollbar_after_handler(hit, (x, y));
            if scrollbar_hit.is_none() {
                self.click_count = 0;
                self.dblclick_press = None;
                self.forget_press_target();
                actions.push(AppAction::RequestRedraw);
                return;
            }
            // Moved, it is still what the release is for.
            self.arm_press_target(x, y, bar);
        }
        let rebuilt = handled && self.press_was_rebuilt(pressed, (x, y));

        // Check resize edge for borderless windows
        if let Some(ref props) = self.window_props {
            if props.borderless && props.resizable {
                if let Some(inset) = props.resize_inset {
                    // One unit — logical; see the `MouseMove` twin above.
                    if let Some(dir) = detect_resize_edge(x, y, vp_w, vp_h, inset)
                        && !self.scrollbar_thumb_beats_resize(dir, x, y)
                    {
                        actions.push(AppAction::DragResizeWindow(dir));
                        return;
                    }
                }
            }
        }

        // Multi-click detection, on rinch's clock (#2842): the
        // virtual one under the test harness, so a second click
        // `advance_time` puts 501 ms on is a single click.
        let now = rinch_core::timer::now();
        let elapsed = now.duration_since(self.last_click_time);
        let (last_x, last_y) = self.last_click_pos;
        let distance = ((x - last_x).powi(2) + (y - last_y).powi(2)).sqrt();

        const DOUBLE_CLICK_TIMEOUT: rinch_platform::Duration =
            rinch_platform::Duration::from_millis(500);
        // A finger does not come down twice on the same spot.
        const DOUBLE_CLICK_DISTANCE: f32 = if cfg!(target_os = "ios") { 24.0 } else { 5.0 };

        if elapsed < DOUBLE_CLICK_TIMEOUT && distance < DOUBLE_CLICK_DISTANCE {
            self.click_count = (self.click_count % 3) + 1;
        } else {
            self.click_count = 1;
        }

        self.last_click_time = now;
        self.last_click_pos = (x, y);
        // The second press of a run arms `data-ondblclick` for its
        // release (#3341); any other press disarms it.
        self.arm_dblclick(x, y);

        // New editor (M5): a left click inside an editor places the cursor
        // (and arms a drag-select). This MUST run in the left-button handler —
        // `on_other_press` below never sees left buttons (the cause
        // of the original "click does nothing" bug).
        //
        // Not when the press is on a scrollbar: a scroller holding an
        // editor paints its bar over the editor's edge, and a press on
        // the thumb or the track is the scroller's (as in Chrome), not a
        // click in the text. The scrollbar check below takes it. The
        // same holds for a draggable under the bar (below).
        //
        // Nothing between the lookup above and that branch lays out, so
        // the bar and its track are where they were.
        let on_scrollbar = scrollbar_hit.is_some();
        #[cfg(feature = "windowing")]
        if !on_scrollbar
            && self.try_new_editor_click(
                x,
                y,
                cx.scale_factor,
                cx.window_size,
                self.click_count,
                self.modifier_state(),
            )
        {
            actions.push(AppAction::RequestRedraw);
            return;
        }

        // A press on a native range input sets the value under it and
        // holds the pointer for the drag (#3730). Ahead of the focus
        // claim below, as Chrome fires the press's `input` before its
        // `focus`. Not on a scrollbar painted over one: that press is
        // the scroller's.
        let range_held = !on_scrollbar && self.press_range_input(x, y);

        // Update :active and :focus pseudo-class state, and move the
        // keyboard claim. Don't request redraw here — AboutToWait will
        // pick up the dirty styles and batch them into a single repaint.
        // Not on a press that reaches here with a `<select>` popup
        // still open, which is one on the list's own scrollbar
        // (`handle_open_select_press`): the list keeps the keyboard,
        // and the claim would put `:focus` on its panel.
        // Nor for a finger on a draggable, which may still pan or drag: its
        // focus is settled as it lifts (`click_target.rs`).
        let touch = crate::render_surface::current_pointer(true).kind
            == crate::render_surface::SurfacePointerKind::Touch;
        // Whether the press is on a draggable, asked before the focus moves:
        // the `onchange` of the field it blurs may rebuild what is under the
        // pointer, and what is new has no box yet.
        //
        // Not when the press is on a scrollbar: a board of draggable
        // columns paints its bar over them, and a press on the thumb
        // or the track is the scroller's, as in Chrome.
        // Nor when a range input under it took the press: its drag holds
        // the pointer. (Chrome starts the draggable's drag as well once
        // the pointer moves, so a slider in a draggable card both slides
        // and drags; rinch gives the press to the slider alone.)
        //
        // Or the press's own `onmousedown` rebuilt the draggable it was on:
        // the new one has no box yet, and is found once the pointer moves, as
        // in Chrome (#3980).
        let draggable_there = self.draggable_at(x, y).is_some();
        let on_draggable = !on_scrollbar
            && !range_held
            && (draggable_there || (was_on_draggable && self.press_target_is_gone()));
        let focus_waits = touch && on_draggable && draggable_there;
        if focus_waits {
            self.press_active(x, y);
        } else if !self.is_select_open() {
            self.claim_press_focus(x, y, true, bar);
        }

        // On a draggable the click waits for the release, and what to drag is
        // looked up once the pointer has moved far enough (`start_dom_drag`).
        if on_draggable {
            if !focus_waits {
                let at = ClickAt::HeldPress;
                actions.extend(self.handle_click((x, y), MouseButton::Left, (vp_w, vp_h), at));
            }
            self.pending_drag = Some(PendingDrag {
                mousedown_pos: (x, y),
                focus_waits,
                may_drag: true,
                clicked: false,
            });
            return;
        }

        // The scrollbar hit, searched above.
        if let Some(hit) = scrollbar_hit {
            let ScrollbarHit {
                node_id,
                axis,
                track,
            } = hit;
            let mut scroll_handler_to_fire: Option<usize> = None;
            if let Some(doc) = self.doc.clone() {
                let mut d = doc.borrow_mut();
                // Jump-to-click: a position along the track maps
                // linearly onto the scroll range, on either axis, read
                // along the one that was hit. The track is measured in
                // the container's own space — the space the painted
                // thumb lives in — so the pointer is mapped into it
                // rather than compared against a window-space origin,
                // which under a `scale()` ancestor is a different unit
                // (#203). The track itself comes from the paint pass
                // (#400), so the press and the thumb agree about where
                // the track's ends are.
                //
                // A press on the thumb itself grabs it in place (#443):
                // only the motion after it scrolls, as in every browser
                // and toolkit. Jumping there made the thumb leap so its
                // leading edge landed under the pointer before the drag
                // began. The thumb is the one paint draws at the
                // current offset — the same `thumb_contains` the resize
                // zone asks (#399, #420).
                let local = pointer_in_node(&d.tree, node_id, x, y);
                let along = axis.along(local.0, local.1) as f64;
                let current = d
                    .tree
                    .nodes
                    .get(node_id)
                    .map(|n| match axis {
                        ScrollAxis::Vertical => n.scroll_offset.1,
                        ScrollAxis::Horizontal => n.scroll_offset.0,
                    })
                    .unwrap_or(0.0);
                let on_thumb = track.thumb_contains(current, along);
                let new_scroll = if on_thumb {
                    current
                } else {
                    // On the grid `mark_scrolled` keeps (#1543), so a
                    // jump that snaps to where it is moves nothing.
                    d.tree.snap_scroll_offset(track.scroll_for_click(along))
                };

                // A press that moved nothing dirties nothing and
                // fires no `onscroll`: the first scroll is the first
                // move's. That is every grab, and a track press whose
                // jump clamps to the offset it already has — past the
                // thumb at the far end, before it at the start (#444,
                // the #1135 review's L3).
                if new_scroll != current {
                    let handler_id = d
                        .tree
                        .nodes
                        .get(node_id)
                        .and_then(|n| n.attributes().get("data-onscroll"))
                        .and_then(|s| s.parse::<usize>().ok());
                    if let Some(node) = d.tree.nodes.get_mut(node_id) {
                        match axis {
                            ScrollAxis::Vertical => node.scroll_offset.1 = new_scroll,
                            ScrollAxis::Horizontal => node.scroll_offset.0 = new_scroll,
                        }
                        // The thumb lives inside the container's own layout
                        // rect, which `compute_dirty_region` unions whole —
                        // so marking the container paint-dirty covers where
                        // the thumb was as well as where it now is, and the
                        // software renderer leaves no #173-style trail.
                        d.tree.mark_scrolled(node_id);
                    }
                    d.tree.invalidation.dirty_nodes.insert(node_id);
                    if let Some(hid) = handler_id {
                        scroll_handler_to_fire = Some(hid);
                    }
                }

                self.scrollbar_drag = Some(ScrollbarDrag {
                    node_id,
                    axis,
                    // In the container's own space, like the ratio
                    // above and like every later move.
                    start_pos: axis.along(local.0, local.1),
                    start_scroll: new_scroll,
                    track,
                });
                // A snap container settles once the scrollbar lets go
                // (`scroll_snap`).
                self.snap_owe_settle(&mut d, node_id, super::scroll_snap::Wait::Scrollbar);
            }
            let to_fire = scroll_handler_to_fire.and_then(|hid| {
                self.doc
                    .as_ref()
                    .map(|doc| (hid, Self::scroll_event_for(&doc.borrow().tree, node_id)))
            });
            if let Some((handler_id, event)) = to_fire {
                use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
                dispatch_scroll_event(EventHandlerId(handler_id), event);
            }
            actions.push(AppAction::RequestRedraw);
        } else {
            let drag_action =
                self.handle_click((x, y), MouseButton::Left, (vp_w, vp_h), ClickAt::Press);
            // What `onmousedown` built where the press was has no box yet. If
            // it is a draggable, moving on drags it, as in Chrome (#3994): it
            // is looked up then, on a laid-out page. Unless the press holds the
            // pointer for something else, or moves the window.
            let moves_window = drag_action
                .iter()
                .any(|action| matches!(action, AppAction::DragWindow));
            actions.extend(drag_action);
            if rebuilt && !moves_window && !range_held && !self.pointer_captured() {
                self.pending_drag = Some(PendingDrag {
                    mousedown_pos: (x, y),
                    focus_waits: false,
                    may_drag: true,
                    clicked: true,
                });
            }
        }
    }

    /// A press of any button but the primary one: it ends a left click run,
    /// fires `data-onmousedown`, and runs the press logic for that button.
    pub(super) fn on_other_press(
        &mut self,
        x: f32,
        y: f32,
        button: MouseButton,
        cx: EventCx,
        actions: &mut Vec<AppAction>,
    ) {
        let EventCx {
            vp_w,
            vp_h,
            scale_factor,
            ..
        } = cx;
        // Another button's press ends a left run, as Chrome counts
        // clicks per button: left, right, left is no double click
        // (#3341) and selects no word. It also disarms a double
        // click whose second left press is still held (#3362): in
        // Chrome that press's release then fires no `dblclick`.
        self.click_count = 0;
        self.dblclick_press = None;
        // A press on a scrollbar is the scroller's for every button: its
        // `data-onmousedown` hears it, it moves the focus as one on the
        // scroller does, a right one offers the scroller's
        // `data-oncontextmenu`, and the content under the bar hears no click
        // and gets no text menu, as in Chrome 159.
        let bar = self.scrollbar_at(x, y);
        let handled = self.dispatch_mouse_attr(
            "data-onmousedown",
            bar.as_ref().map(|hit| hit.node_id),
            (x, y),
            Self::core_button(button),
            (vp_w, vp_h),
        );
        if let Some(hit) = bar {
            let node_id = hit.node_id;
            if handled && self.scrollbar_after_handler(&hit, (x, y)).is_none() {
                actions.push(AppAction::RequestRedraw);
                return;
            }
            // Looked up before the focus moves: its handlers are user code
            // that may rebuild the scroller, and node ids are recycled.
            let claim = self
                .doc
                .as_ref()
                .filter(|_| button == MouseButton::Right)
                .and_then(|doc| Self::oncontextmenu_handler_at(doc, node_id));
            self.claim_press_focus(x, y, false, Some(node_id));
            if let Some(claim) = claim {
                Self::fire_oncontextmenu(claim, x, y, vp_w, vp_h, self.modifier_state());
            }
            actions.push(AppAction::RequestRedraw);
            return;
        }

        let mut handled = false;
        // An editor press is resolved on the tree as it was pressed, and
        // the app's `data-oncontextmenu` claim is looked up on it too —
        // both BEFORE the caret moves. Moving the caret re-runs the
        // editor's decorations, which can re-render the very run the
        // press landed on (a spellchecker that withdraws its squiggle
        // once the caret is inside the word), and nothing lays the
        // document out again before the next read: a claim walk would
        // start from a detached node, and a second caret resolution
        // would map `(x, y)` against a text node with no layout and
        // land at the block start (review of #836). The web backend
        // orders it the same way (`rinch-web`'s `editor_input`).
        #[cfg(feature = "windowing")]
        let editor_press = if button == MouseButton::Right {
            self.resolve_editor_context_press(x, y)
        } else {
            None
        };
        // Focus, for every button (issue #452): a browser's mousedown
        // focuses the nearest focusable ancestor of what it lands on
        // whatever the button, and before `contextmenu` fires — so the
        // claim runs ahead of both the app's `data-oncontextmenu` and
        // the built-in text menu. A press on an editor is someone
        // else's to place, whatever the button, and the claim stays
        // out of it, as `on_primary_press` hands it to
        // `try_new_editor_click` before its own claim runs. Asked of
        // the hit rather than of `editor_press`, which is resolved
        // for a right press only: a middle press in a focused editor
        // inside a `tabindex` wrapper handed the keyboard to the
        // wrapper (review of #1140). Chrome keeps it on the
        // contenteditable.
        #[cfg(feature = "windowing")]
        let editor_owns_press = editor_press.is_some()
            || matches!(
                self.text_target_at(x, y),
                Some(super::text_context_menu::TextTarget::Editor(_))
            );
        #[cfg(not(feature = "windowing"))]
        let editor_owns_press = false;
        if !editor_owns_press {
            self.claim_press_focus(x, y, false, None);
        }
        if button == MouseButton::Right {
            let mods = self.modifier_state();
            let claim = self.doc.as_ref().and_then(|doc| {
                let hit_id = {
                    let d = doc.borrow();
                    self.shared_target(&d, x, y)
                }?;
                Self::oncontextmenu_handler_at(doc, hit_id)
            });
            if let Some(claim) = claim {
                // The app claimed the press over an editor: place the
                // caret (and take the keyboard, as the web's mousedown
                // does) before its handler runs, so a handler drawing its
                // own menu — a spellchecker's suggestions — reads the
                // word under the pointer off `EditorHandle::selection`.
                #[cfg(feature = "windowing")]
                if let Some(press) = &editor_press
                    && crate::editor::editor_for_doc(self.doc_key(), press.container).is_some()
                {
                    self.set_focus_target(FocusTarget::Editor(press.container));
                    self.editor_goal_x = None;
                    self.apply_editor_context_press(press);
                    self.refresh_editor_overlays();
                }
                Self::fire_oncontextmenu(claim, x, y, vp_w, vp_h, mods);
                actions.push(AppAction::RequestRedraw);
                handled = true;
            }
        }
        // Nothing handled a right press: on a text target it is the
        // built-in Cut / Copy / Paste / Select all menu's gesture
        // (issue #813), which runs the click path itself and reports
        // so. A `data-oncontextmenu` above the field keeps winning.
        if !handled
            && button == MouseButton::Right
            && self.text_context_menu_gesture(
                x,
                y,
                vp_w,
                vp_h,
                actions,
                #[cfg(feature = "windowing")]
                editor_press,
            )
        {
            handled = true;
        }
        if !handled {
            // Non-left button clicks (or right-click with no contextmenu handler):
            // use handle_click_with_button so the surface gets focus.
            let click_actions =
                self.handle_click_with_button(x, y, scale_factor, button, vp_w, vp_h);
            actions.extend(click_actions);
        }
    }
}

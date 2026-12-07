//! Native `<select>` combobox behaviour (issue #121, PR2).
//!
//! rinch-dom renders the *closed* control (the selected label + arrow — PR1);
//! this drives the *interaction*: click to open a popup, navigate/commit with the
//! keyboard, dismiss on Escape or an outside click, and report the chosen value.
//!
//! The split mirrors native `<input>`: rinch-dom paints the box, the app owns the
//! interaction. The popup is **DOM-synthesized** — a backdrop and an option list
//! are appended to `<body>` so they reuse layout, paint, theming, scrolling and
//! hit-testing rather than being hand-painted. They live outside any reactive
//! scope (trailing `<body>` children the reconciler never touches) and are torn
//! down through the [focus arbiter](super::RinchApp::set_focus_target): the popup
//! is open exactly when `focus_target == FocusTarget::Select(_)`.

use super::*;
use rinch_core::dom::NodeId;
use rinch_dom::select::resolve_select_model;

/// Approximate popup row height (used only to estimate popup height for the
/// up/down flip decision before layout runs).
const ROW_HEIGHT_ESTIMATE: f32 = 30.0;
/// Cap on popup height; longer lists scroll.
const MAX_POPUP_HEIGHT: f32 = 260.0;
/// Type-ahead buffer resets after this idle gap.
const TYPEAHEAD_RESET_MS: u128 = 900;

/// The open native-`<select>` popup: the app-created DOM nodes plus keyboard
/// highlight/type-ahead state. Index-aligned vectors mirror the resolved options.
pub(crate) struct OpenSelect {
    /// The `<select>` element the popup belongs to.
    pub select_id: u64,
    /// Full-window click-catcher behind the panel.
    pub backdrop_id: u64,
    /// The option-list panel.
    pub panel_id: u64,
    /// Option row node ids, aligned to the option list.
    pub option_ids: Vec<u64>,
    /// Option submit values, aligned.
    pub values: Vec<String>,
    /// Option display labels, aligned (for type-ahead).
    pub labels: Vec<String>,
    /// Whether each option is disabled, aligned.
    pub disabled: Vec<bool>,
    /// Currently highlighted option index.
    pub highlighted: usize,
    /// The model's resolved selection as of the last time it was checked
    /// (popup open, or the last [`RinchApp::sync_open_select_highlight_from_dom`]
    /// call) — issue #757's "vice versa". This is the baseline a resync
    /// compares the model's *current* answer against, deliberately **not**
    /// `highlighted`: the user's own arrow-key navigation moves `highlighted`
    /// without writing anything `resolve_select_model` reads, so comparing
    /// against `highlighted` would snap the highlight back to the selection
    /// on every repaint after the very first arrow key.
    pub last_known_selected_index: usize,
    /// Accumulated type-ahead buffer.
    pub typeahead: String,
    /// When the last type-ahead key landed (buffer resets after a gap).
    pub typeahead_at: Option<Instant>,
    /// The value the closed control displayed when the popup opened — the
    /// reference for "did the pick change anything" (issue #226). The `value`
    /// attribute alone can't serve: a value-less `<select>` already displays
    /// its resolved default option, and re-picking it is not a change.
    pub initial_value: String,
}

/// The popup rows' `font-size` in `NATIVE_SELECT_CSS` (`.rinch-nsel-option`).
const POPUP_ROW_FONT_SIZE: f32 = 14.0;
/// Horizontal chrome around a popup row's label in `NATIVE_SELECT_CSS`: the
/// panel's border (1px) and padding (4px) and the row's padding (10px), each
/// side. The panel is `box-sizing: border-box`, so its `width` includes them.
const POPUP_ROW_CHROME: f32 = 2.0 * (1.0 + 4.0 + 10.0);

/// Popup stylesheet, injected once. Uses theme variables with light fallbacks so
/// it looks right with or without the theme feature.
const NATIVE_SELECT_CSS: &str = r#"
.rinch-nsel-backdrop {
    position: fixed;
    left: 0; top: 0; right: 0; bottom: 0;
    z-index: 9998;
}
.rinch-nsel-panel {
    position: fixed;
    z-index: 9999;
    box-sizing: border-box;
    padding: 4px;
    background: var(--rinch-color-body, #ffffff);
    border: 1px solid var(--rinch-color-gray-3, #dee2e6);
    border-radius: 6px;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.15);
    overflow-y: auto;
}
.rinch-nsel-option {
    padding: 6px 10px;
    border-radius: 4px;
    font-size: 14px;
    line-height: 1.4;
    color: var(--rinch-color-text, #212529);
    white-space: pre;
    letter-spacing: normal;
    word-spacing: normal;
    text-transform: none;
    cursor: pointer;
}
.rinch-nsel-option[data-selected]:not([data-highlighted]) {
    background: var(--rinch-color-gray-1, #f1f3f5);
}
.rinch-nsel-option[data-highlighted] {
    background: var(--rinch-primary-color, #228be6);
    color: #ffffff;
}
.rinch-nsel-option[data-disabled] {
    color: var(--rinch-color-gray-5, #adb5bd);
    cursor: default;
}
"#;

impl RinchApp {
    /// Whether a native-select popup is currently open.
    pub(crate) fn is_select_open(&self) -> bool {
        self.open_select.is_some()
    }

    /// Walk up from a hit node to the enclosing `<select>` element, if any.
    pub(super) fn select_ancestor(tree: &rinch_dom::NodeTree, hit_id: u64) -> Option<u64> {
        let mut cur = Some(hit_id);
        while let Some(nid) = cur {
            let node = tree.get(nid)?;
            if node.tag() == Some("select") {
                return Some(nid);
            }
            cur = node.parent;
        }
        None
    }

    /// Absolute on-screen rect `(x, y, w, h)` of a node — the box it is
    /// *painted* in, so the popup is anchored under the control the user can
    /// see rather than under an untransformed layout box (#203).
    fn absolute_rect(tree: &rinch_dom::NodeTree, node_id: u64) -> (f32, f32, f32, f32) {
        if tree.get(node_id).is_none() {
            return (0.0, 0.0, 0.0, 0.0);
        }
        painted_element_box(tree, node_id)
    }

    /// Open the popup for `select_id`, anchored to the control.
    ///
    /// A **disabled** `<select>` has no popup interaction at all, and the guard
    /// lives here because this is the one place a popup comes into existence —
    /// the mouse route (`handle_click`'s Phase 0.5), Enter/Space
    /// (`activate_focused_node`) and Alt+Down all funnel through it.
    ///
    /// It has to be a whole-interaction refusal, not a check on the last step.
    /// Phase 0.5 runs *ahead* of every focus and claim gate `disabled` added
    /// (issue #315): it hit-tests, opens, and returns. So a disabled `<select>`
    /// opened its popup, let an option be picked, and fired the app's change
    /// handler — a disabled control mutating application state. Refusing only
    /// the commit would have left the popup opening.
    ///
    /// The click is still **consumed** by Phase 0.5, deliberately: a browser
    /// does not dispatch a click on a disabled form control at all, so an
    /// enclosing card's `data-rid` must not run either. Same rule
    /// `found_input_focus` follows for a disabled `<input>`.
    pub(super) fn open_select_popup(&mut self, select_id: u64, vp_w: f32, vp_h: f32) {
        let disabled = self
            .doc
            .as_ref()
            .is_some_and(|doc| Self::node_is_disabled_in_tree(&doc.borrow().tree, select_id));
        if disabled {
            return;
        }

        // Start from a clean slate (also tears down any prior popup / focus).
        self.close_select_popup();

        // Route keyboard to the popup, tearing the previous focus owner down
        // NOW — before the option model and popup geometry are resolved. A
        // blurred input's change commit (issue #226) is user code that may
        // re-render the select or relayout the page; building the popup first
        // would snapshot pre-commit options, coordinates, and (recyclable)
        // node ids (#244 review). This also matches the browser, where
        // mousedown on a select blurs (and commits) the input before the
        // popup opens.
        self.set_focus_target(FocusTarget::Select(select_id));

        let Some(doc) = self.doc.clone() else { return };

        let (rect, model, still_select) = {
            let d = doc.borrow();
            (
                Self::absolute_rect(&d.tree, select_id),
                resolve_select_model(&d.tree, select_id),
                d.tree.get(select_id).and_then(|n| n.tag()) == Some("select"),
            )
        };
        if !still_select || model.options.is_empty() {
            // The commit unmounted/replaced the select (node ids are recycled
            // slab slots), or there is nothing to pop up: don't leave Select
            // focus pointing at a phantom popup.
            self.set_focus_target(FocusTarget::None);
            return;
        }
        let (sx, sy, sw, sh) = rect;

        if !self.select_css_injected {
            doc.borrow_mut().load_css(NATIVE_SELECT_CSS);
            self.select_css_injected = true;
        }

        // Up/down flip: prefer opening below, flip above when the popup wouldn't
        // fit below but would above. Panel geometry is a fixed on-screen rect, so
        // it needs no `--rinch-window-top-inset` (unlike a declarative top: 0).
        let count = model.options.len() as f32;
        let popup_h = (count * ROW_HEIGHT_ESTIMATE + 8.0).min(MAX_POPUP_HEIGHT);
        let space_below = vp_h - (sy + sh);
        let flip_above = space_below < popup_h && sy > space_below;
        let (top, max_h) = if flip_above {
            let mh = popup_h.min(sy - 4.0).max(60.0);
            ((sy - mh).max(0.0), mh)
        } else {
            (sy + sh, popup_h.min((space_below - 4.0).max(60.0)))
        };

        let selected = model.selected_index.unwrap_or(0);

        let mut d = doc.borrow_mut();
        let body = d.body();

        let backdrop = d.create_element("div");
        d.set_attribute(backdrop, "class", "rinch-nsel-backdrop");
        d.append_child(body, backdrop);

        let panel = d.create_element("div");
        d.set_attribute(panel, "class", "rinch-nsel-panel");
        // At least the control's width, and wide enough for the widest row, as
        // Chrome's popup is. (The width is spelled out rather than left to a
        // `width: auto` fixed block's shrink-to-fit, #893.) The control's own width is no stand-in for
        // the rows': since #1098 it is exactly its label plus 22px at the
        // select's font, with no slack for the panel's 30px of chrome, and the
        // rows are set at `POPUP_ROW_FONT_SIZE` in the body's font, which can be
        // wider than the select's.
        //
        // A row is the label as the select sets it (#1130), measured by the
        // builder the closed control is: Chrome 155's popup rows take the
        // select's `text-transform` and no `letter-spacing` or
        // `word-spacing`, so the row style is the body's at 14px with the
        // select's transform and both spacings 0, and `NATIVE_SELECT_CSS`
        // gives a row `letter-spacing: normal; word-spacing: normal;
        // text-transform: none` and holds the already-transformed text. A row
        // is `white-space: pre`, as the measure is: a `label` attribute's
        // spaces are drawn as written.
        let select_style = d
            .tree
            .get(select_id)
            .map(|n| n.computed_style.clone())
            .unwrap_or_default();
        let mut row_style = d
            .tree
            .get(body.0)
            .map(|n| rinch_dom::ComputedStyle::clone(&n.computed_style))
            .unwrap_or_default();
        row_style.font_size = POPUP_ROW_FONT_SIZE;
        row_style.letter_spacing = 0.0;
        row_style.word_spacing = 0.0;
        row_style.text_transform = select_style.text_transform;
        let label_refs: Vec<&str> = model.options.iter().map(|o| o.label.as_str()).collect();
        let widest = rinch_dom::select::widest_label_at(&mut d, &row_style, &label_refs);
        let rows_w = widest.ceil() + POPUP_ROW_CHROME;
        // Never wider than the viewport, never narrower than the control
        // (unless the control is wider than the viewport).
        let panel_w = rows_w.max(sw).min(vp_w);
        // Horizontal placement, Chrome 155's (#1132; measured): at the
        // select's left edge when the popup fits there; otherwise it ends
        // where the select ends (an 80px select at x = 900 in a 1000px
        // window opens a 464px popup whose right edge is the select's, 980);
        // and kept on screen either way. It used to stay at the select's left
        // edge and shrink to the viewport's, clipping its widest rows.
        let left = if sx + panel_w <= vp_w {
            sx
        } else {
            (sx + sw - panel_w).min(vp_w - panel_w)
        }
        .max(0.0);
        d.set_style(panel, "left", &format!("{left}px"));
        d.set_style(panel, "top", &format!("{top}px"));
        d.set_style(panel, "width", &format!("{panel_w}px"));
        d.set_style(panel, "max-height", &format!("{max_h}px"));

        let mut option_ids = Vec::with_capacity(model.options.len());
        let mut values = Vec::with_capacity(model.options.len());
        let mut labels = Vec::with_capacity(model.options.len());
        let mut disabled = Vec::with_capacity(model.options.len());
        for (i, opt) in model.options.iter().enumerate() {
            let o = d.create_element("div");
            d.set_attribute(o, "class", "rinch-nsel-option");
            d.set_attribute(o, "data-nsel-opt", &i.to_string());
            if i == selected {
                d.set_attribute(o, "data-selected", "");
                d.set_attribute(o, "data-highlighted", "");
            }
            if opt.disabled {
                d.set_attribute(o, "data-disabled", "");
            }
            // An empty label (the usual `<option value="">` "choose…"
            // placeholder) generates no line box, so its row would be only its
            // padding, a 12px sliver (#1155). A zero-width space gives it the
            // one line a labelled row has, at whatever height the row's font
            // and `line-height` make, as Chrome's popup gives it a full row.
            // Not NBSP or an ideographic space: under `white-space: normal` or
            // `nowrap` a row of either collapses to zero height, as a plain
            // space does (#1154). Only the row's text: `labels` below keeps
            // the real label.
            let set = rinch_dom::select::label_as_set(&row_style, &opt.label);
            let row_text = if opt.label.is_empty() {
                "\u{200B}"
            } else {
                set.as_ref()
            };
            let t = d.create_text(row_text);
            d.append_child(o, t);
            d.append_child(panel, o);
            option_ids.push(o.0);
            values.push(opt.value.clone());
            // Type-ahead matches the label's words, not a `label`
            // attribute's leading spaces.
            labels.push(rinch_dom::select::strip_and_collapse_ascii_whitespace(
                &opt.label,
            ));
            disabled.push(opt.disabled);
        }
        d.append_child(body, panel);
        // #474: the panel is a body portal, so it is not a descendant of an open
        // `Modal`/`Drawer`'s root and `lock_scroll` would refuse its wheel and
        // its thumb — a 40-option list inside a dialog, unscrollable, in every
        // app, since the prop defaults to `true`. Exempt it explicitly.
        // Released in `remove_select_popup_nodes`, the one place `open_select`
        // becomes `None`, beside the dismiss handle (#671) for the same reason.
        d.tree.push_scroll_lock_exempt(panel.0);
        drop(d);

        let initial_value = model
            .options
            .get(selected)
            .map(|o| o.value.clone())
            .unwrap_or_default();
        self.open_select = Some(OpenSelect {
            select_id,
            backdrop_id: backdrop.0,
            panel_id: panel.0,
            option_ids,
            values,
            labels,
            disabled,
            highlighted: selected,
            last_known_selected_index: selected,
            typeahead: String::new(),
            typeahead_at: None,
            initial_value,
        });
        // #671: join the dismiss stack, above whatever overlay is already on
        // it — the popup opens *after* the modal mounted, so LIFO puts it first
        // by exactly the rule that makes nested modals work, and no precedence
        // special case is needed anywhere.
        //
        // `unowned` so it keeps app lifetime: this is the runtime's own entry,
        // not a component's, and it must not die with whatever scope the click
        // handler that opened the popup happened to be running in.
        //
        // **No test fails if you delete it**, and that is not evidence it is
        // decorative: every path that reaches here today comes from `RinchApp`'s
        // own click handling, where `current_owner()` is already `None`. It
        // starts mattering the first time a select is opened from inside a
        // component callback.
        let doc_key = self.doc_key();
        let asked = self.select_dismiss_asked.clone();
        self.select_dismiss_handle = Some(rinch_core::reactive::unowned(move || {
            rinch_core::push_dismiss_handler(doc_key, move || {
                asked.set(true);
                true
            })
        }));

        // Select focus was installed at the top, before the popup was built.
        self.scene_dirty = true;
        self.resolve_and_repaint(vp_w, vp_h);
        self.scroll_highlight_into_view(vp_w, vp_h);
    }

    /// Remove the popup DOM nodes (idempotent). Called from the focus arbiter's
    /// teardown; does not touch `focus_target`.
    pub(crate) fn remove_select_popup_nodes(&mut self) {
        let Some(open) = self.open_select.take() else {
            return;
        };
        // The dismiss entry leaves the stack with the popup (#671). This is the
        // one place `open_select` becomes `None`, so it is the one place the
        // release has to be.
        self.select_dismiss_handle = None;
        self.select_dismiss_asked.set(false);
        if let Some(doc) = self.doc.clone() {
            let mut d = doc.borrow_mut();
            // The scroll-lock exemption leaves with the popup (#474), like the
            // dismiss entry above.
            d.tree.release_scroll_lock_exempt(open.panel_id);
            d.remove_node(NodeId(open.panel_id));
            d.remove_node(NodeId(open.backdrop_id));
        }
        self.scene_dirty = true;
    }

    /// Close the popup (via the focus arbiter, so teardown removes the nodes).
    pub(super) fn close_select_popup(&mut self) {
        if matches!(self.focus_target, FocusTarget::Select(_)) {
            self.set_focus_target(FocusTarget::None);
        } else {
            // Defensive: nodes without matching focus (shouldn't happen).
            self.remove_select_popup_nodes();
        }
    }

    /// Close the popup and return focus to the `<select>` itself — what a
    /// browser does when a combobox commits or is dismissed with Escape.
    ///
    /// Separate from [`Self::close_select_popup`] because only two of the four
    /// close paths want it: committing an option and Escape return to the
    /// control, while opening *another* popup and clicking **outside**
    /// deliberately do not — an outside click belongs to whatever it landed on.
    ///
    /// Without this the keyboard route stranded Tab (issue #437, and a
    /// regression that route introduced). `focus_element` sets both
    /// `focus_target` and the DOM `focused_node` to the select; opening the
    /// popup runs the `Node` teardown, which clears `focused_node`; and the
    /// plain close leaves `FocusTarget::None` behind while the `Select`
    /// teardown restores nothing. `handle_tab`'s fallback then found neither
    /// anchor and restarted at the top of the document. The **mouse** route
    /// never showed it: its mousedown claim leaves `focused_node` on the
    /// select, so the ancestor-walk fallback still had something to find.
    pub(super) fn close_select_popup_returning_focus(&mut self) {
        let select_id = self.open_select.as_ref().map(|o| o.select_id);
        self.close_select_popup();
        let Some(select_id) = select_id else { return };
        self.focus_select_control(select_id);
    }

    /// Put the arbiter and the DOM `:focus` back on a closed `<select>`.
    ///
    /// Refuses a control that vanished or was disabled while the popup was
    /// open — a change handler that disables the select it just committed must
    /// not be handed the keyboard back (issue #315).
    fn focus_select_control(&mut self, select_id: u64) {
        let ok = self.doc.as_ref().is_some_and(|doc| {
            let d = doc.borrow();
            d.tree.get(select_id).is_some() && !Self::node_is_disabled_in_tree(&d.tree, select_id)
        });
        if !ok {
            return;
        }
        let (changed, work) = self.set_focus_target_deferred(FocusTarget::Node(select_id));
        if let Some(doc) = &self.doc {
            doc.borrow_mut().update_focus(Some(select_id));
        }
        Self::fire_focus_work(work);
        if changed {
            self.notify_node_focus_gained(select_id);
        }
        self.scene_dirty = true;
    }

    /// Handle a click while a popup is open. Returns `true` (the click is always
    /// consumed while open — the backdrop is modal).
    ///
    /// Only the **primary** button picks an option (issue #1111): a right or
    /// middle press on the list is consumed and leaves it open, as a browser's
    /// list ignores them. A press **outside** the list dismisses it whatever the
    /// button — a browser takes a transient popup down on any press elsewhere.
    pub(super) fn handle_open_select_click(
        &mut self,
        x: f32,
        y: f32,
        button: MouseButton,
        vp_w: f32,
        vp_h: f32,
    ) -> bool {
        let Some(open) = self.open_select.as_ref() else {
            return false;
        };
        let panel_id = open.panel_id;
        let Some(doc) = self.doc.clone() else {
            return false;
        };

        enum Hit {
            Option(usize),
            InsidePanel,
            Outside,
        }
        let hit = {
            let d = doc.borrow();
            match self.shared_hit(&d, x, y) {
                Some(hid) => {
                    let mut cur = Some(hid);
                    let mut result = Hit::Outside;
                    while let Some(nid) = cur {
                        let Some(node) = d.tree.get(nid) else { break };
                        if let Some(idx) = node
                            .attributes()
                            .get("data-nsel-opt")
                            .and_then(|s| s.parse::<usize>().ok())
                        {
                            result = Hit::Option(idx);
                            break;
                        }
                        if nid == panel_id {
                            result = Hit::InsidePanel;
                            break;
                        }
                        cur = node.parent;
                    }
                    result
                }
                None => Hit::Outside,
            }
        };

        match hit {
            Hit::Option(idx) => {
                if button == MouseButton::Left && !open.disabled.get(idx).copied().unwrap_or(true) {
                    self.commit_select(idx, vp_w, vp_h);
                }
            }
            Hit::InsidePanel => {} // click on the panel's own padding — keep open
            Hit::Outside => {
                self.close_select_popup();
                self.resolve_and_repaint(vp_w, vp_h);
            }
        }
        true
    }

    /// Commit option `index`: write the value back to the `<select>`, dispatch the
    /// change handler, and close the popup.
    ///
    /// A **disabled** `<select>` commits nothing, and the guard lives here for
    /// the same reason [`Self::open_select_popup`]'s lives there: this is the
    /// one place a commit happens, so both routes to it — an option click via
    /// `handle_open_select_click` and `Enter`/`Space` via `handle_select_key`
    /// — are covered by the single check.
    ///
    /// The open-side guard cannot reach this case. It refuses to *build* a
    /// popup for a disabled control; this is the popup that was legitimately
    /// built for an enabled one and whose control went disabled underneath it
    /// — a reactive `disabled` prop re-rendering while the list is up. The
    /// only state consulted until now was `open.disabled[idx]`, the per-**option**
    /// flag snapshotted at build time, so the control's own change was invisible
    /// and it committed: wrote `value`, fired `oninput`/`onchange`. That is the
    /// second half of issue #447, and the same "a disabled control mutates
    /// application state" the first half was filed for.
    ///
    /// The orphaned popup is **dismissed** rather than left up. It can never
    /// commit again, and its backdrop is modal (`handle_click`'s Phase -1
    /// consumes every click while open), so leaving it would trap the pointer
    /// against a control that is no longer listening. Focus is not handed back
    /// to the control either — [`Self::focus_select_control`] refuses a
    /// disabled one on the same rule.
    fn commit_select(&mut self, index: usize, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let select_id = open.select_id;
        let Some(value) = open.values.get(index).cloned() else {
            return;
        };
        let Some(doc) = self.doc.clone() else {
            return;
        };

        if Self::node_is_disabled_in_tree(&doc.borrow().tree, select_id) {
            self.close_select_popup();
            self.resolve_and_repaint(vp_w, vp_h);
            return;
        }

        let initial_value = open.initial_value.clone();
        let (input_handler_id, change_handler_id, value_changed) = {
            let mut d = doc.borrow_mut();
            // Did the pick change the value? Compared BEFORE the write, against
            // the `value` attribute when present, else against the option the
            // control displayed when the popup opened — a value-less `<select>`
            // already displays its resolved default, and re-picking it is not
            // a change (HTML fires no change event for it).
            let value_changed = d
                .tree
                .get(select_id)
                .and_then(|n| n.attributes().get("value"))
                .map_or(initial_value != value, |v| v != value);
            // The resolver reads `value` back, so the closed control repaints with
            // the new label; mark the control dirty so paint re-runs.
            d.set_attribute(NodeId(select_id), "value", &value);
            d.mark_dirty(NodeId(select_id));
            // Handlers may sit on an ancestor: `input`/`change` bubble on the
            // web, so the desktop walk matches the browser's delegation.
            (
                Self::input_attr_handler_up(&d.tree, select_id, "data-oninput"),
                Self::input_attr_handler_up(&d.tree, select_id, "data-onchange"),
                value_changed,
            )
        };

        self.close_select_popup();

        // Report the chosen value to the app's handlers, `Fn(String)` exactly
        // like `<input>`: `oninput` on every commit, then `onchange` — the
        // commit boundary (issue #226) — only when the selection actually
        // changed the value, matching HTML `<select>` semantics. Dispatched
        // with no doc borrow held, since the handlers may mutate the DOM.
        if let Some(hid) = input_handler_id {
            events::dispatch_input_event(events::EventHandlerId(hid), value.clone());
        }
        if value_changed && let Some(hid) = change_handler_id {
            events::dispatch_input_event(events::EventHandlerId(hid), value);
        }
        // Focus returns to the closed control (issue #437) — *after* the
        // handlers, so a change handler that disables the select it just
        // committed is respected rather than raced.
        self.focus_select_control(select_id);
        self.scene_dirty = true;
        self.resolve_and_repaint(vp_w, vp_h);
    }

    /// Route a key to the open popup. Returns `true` if the key was consumed
    /// (every key is consumed while the popup is open, so typing doesn't leak to
    /// the global handlers).
    pub(super) fn handle_select_key(
        &mut self,
        key: KeyCode,
        text: Option<&str>,
        vp_w: f32,
        vp_h: f32,
    ) -> bool {
        if self.open_select.is_none() {
            return false;
        }
        match key {
            KeyCode::Escape => {
                // Escape returns to the closed control, browser-style — and
                // gives Tab its anchor back (issue #437).
                self.close_select_popup_returning_focus();
                self.resolve_and_repaint(vp_w, vp_h);
            }
            KeyCode::Enter | KeyCode::Space => {
                if let Some(open) = self.open_select.as_ref() {
                    let idx = open.highlighted;
                    if !open.disabled.get(idx).copied().unwrap_or(true) {
                        self.commit_select(idx, vp_w, vp_h);
                    }
                }
            }
            KeyCode::ArrowDown => self.step_select_highlight(1, vp_w, vp_h),
            KeyCode::ArrowUp => self.step_select_highlight(-1, vp_w, vp_h),
            KeyCode::Home => self.jump_select_highlight(true, vp_w, vp_h),
            KeyCode::End => self.jump_select_highlight(false, vp_w, vp_h),
            _ => {
                if let Some(t) = text
                    && !t.is_empty()
                    && t.chars().all(|c| !c.is_control())
                {
                    self.select_typeahead(t, vp_w, vp_h);
                }
                // Consume all other keys while open.
            }
        }
        true
    }

    /// Move the highlight by `dir` (+1 down / -1 up) to the next enabled option.
    fn step_select_highlight(&mut self, dir: isize, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let n = open.option_ids.len() as isize;
        let mut i = open.highlighted as isize;
        loop {
            let next = i + dir;
            if next < 0 || next >= n {
                return; // no wrap — stay put at the ends
            }
            i = next;
            if !open.disabled.get(i as usize).copied().unwrap_or(false) {
                break;
            }
        }
        self.set_select_highlight(i as usize, vp_w, vp_h);
    }

    /// Highlight the first (`home`) or last enabled option.
    fn jump_select_highlight(&mut self, home: bool, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let n = open.option_ids.len();
        let target = if home {
            (0..n).find(|&i| !open.disabled[i])
        } else {
            (0..n).rev().find(|&i| !open.disabled[i])
        };
        if let Some(i) = target {
            self.set_select_highlight(i, vp_w, vp_h);
        }
    }

    /// Type-ahead: extend the buffer and jump to the first enabled option whose
    /// label starts with it (case-insensitive). A single repeated letter cycles
    /// through the options that start with that letter.
    fn select_typeahead(&mut self, ch: &str, vp_w: f32, vp_h: f32) {
        let now = rinch_core::timer::now();
        let Some(open) = self.open_select.as_mut() else {
            return;
        };
        let expired = open
            .typeahead_at
            .map(|t| now.duration_since(t).as_millis() > TYPEAHEAD_RESET_MS)
            .unwrap_or(true);
        if expired {
            open.typeahead.clear();
        }
        open.typeahead.push_str(&ch.to_lowercase());
        open.typeahead_at = Some(now);

        let query = open.typeahead.clone();
        let start = open.highlighted;
        let n = open.labels.len();

        // If the buffer is a single repeated char, advance to the next match;
        // otherwise match from the current position.
        let single_repeat =
            query.len() >= 2 && query.chars().all(|c| c == query.chars().next().unwrap());
        let (needle, from) = if single_repeat {
            (query[..1].to_string(), (start + 1) % n)
        } else {
            (query.clone(), start)
        };

        let mut found = None;
        for k in 0..n {
            let i = (from + k) % n;
            if open.disabled[i] {
                continue;
            }
            if open.labels[i].to_lowercase().starts_with(&needle) {
                found = Some(i);
                break;
            }
        }
        if let Some(i) = found {
            self.set_select_highlight(i, vp_w, vp_h);
        }
    }

    /// Move the highlight to option `index`, swapping the `data-highlighted`
    /// attribute and scrolling it into view.
    fn set_select_highlight(&mut self, index: usize, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_mut() else {
            return;
        };
        if index == open.highlighted || index >= open.option_ids.len() {
            return;
        }
        let prev = open.option_ids[open.highlighted];
        let next = open.option_ids[index];
        open.highlighted = index;

        if let Some(doc) = self.doc.clone() {
            let mut d = doc.borrow_mut();
            d.remove_attribute(NodeId(prev), "data-highlighted");
            d.set_attribute(NodeId(next), "data-highlighted", "");
        }
        self.scene_dirty = true;
        self.resolve_and_repaint(vp_w, vp_h);
        self.scroll_highlight_into_view(vp_w, vp_h);
    }

    /// Scroll the panel so the highlighted option is visible.
    fn scroll_highlight_into_view(&mut self, vp_w: f32, vp_h: f32) {
        let Some(open) = self.open_select.as_ref() else {
            return;
        };
        let (panel_id, opt_id) = (open.panel_id, open.option_ids[open.highlighted]);
        let Some(doc) = self.doc.clone() else {
            return;
        };

        let new_scroll = {
            let d = doc.borrow();
            let (Some(panel), Some(opt)) = (d.tree.get(panel_id), d.tree.get(opt_id)) else {
                return;
            };
            // Option y is relative to the panel's content box; the panel clips to
            // its own height minus padding.
            let pad_top = panel.computed_style.padding_top.to_px();
            let pad_bottom = panel.computed_style.padding_bottom.to_px();
            let visible = panel.layout.height - pad_top - pad_bottom;
            let scroll = panel.scroll_offset.1 as f32;
            let opt_top = opt.layout.y;
            let opt_bottom = opt_top + opt.layout.height;
            if opt_top < scroll {
                Some(opt_top)
            } else if opt_bottom > scroll + visible {
                Some(opt_bottom - visible)
            } else {
                None
            }
        };

        if let Some(s) = new_scroll {
            doc.borrow_mut()
                .set_scroll_top(NodeId(panel_id), s.max(0.0) as f64);
            self.scene_dirty = true;
            self.resolve_and_repaint(vp_w, vp_h);
        }
    }

    /// Re-sync the open popup's highlight with the model's resolved selection
    /// (issue #757's "vice versa"). A script that writes an option's
    /// `selected` attribute, or the select's own `value`, while the popup is
    /// still open moves `resolve_select_model`'s answer; this is what makes
    /// the popup follow it rather than freezing at whatever was selected when
    /// it opened. Compares against [`OpenSelect::last_known_selected_index`],
    /// not `highlighted` — see that field's doc for why.
    ///
    /// Called from the top of [`RinchApp::resolve_and_repaint`], ahead of its
    /// short-circuit, so it runs on the next repaint after any such write —
    /// including the one *within* `resolve_and_repaint` that a changed
    /// `data-highlighted`/`data-selected` attribute itself triggers here,
    /// which is why this function never calls `resolve_and_repaint` (or
    /// anything that does): it just writes the attributes and marks the
    /// scene dirty, the way `set_select_highlight`'s own writes would be
    /// picked up by the *caller's* next repaint.
    pub(super) fn sync_open_select_highlight_from_dom(&mut self) {
        let Some((select_id, baseline)) = self
            .open_select
            .as_ref()
            .map(|o| (o.select_id, o.last_known_selected_index))
        else {
            return;
        };
        let Some(doc) = self.doc.clone() else {
            return;
        };
        let resolved = {
            let d = doc.borrow();
            resolve_select_model(&d.tree, select_id).selected_index
        };
        let Some(new_idx) = resolved else {
            return;
        };
        if new_idx == baseline {
            return;
        }
        let Some(open) = self.open_select.as_mut() else {
            return;
        };
        open.last_known_selected_index = new_idx;
        if new_idx >= open.option_ids.len() {
            return;
        }
        let old_highlighted_id = open.option_ids[open.highlighted];
        let old_selected_id = open.option_ids.get(baseline).copied();
        let new_id = open.option_ids[new_idx];
        open.highlighted = new_idx;

        let mut d = doc.borrow_mut();
        if old_highlighted_id != new_id {
            d.remove_attribute(NodeId(old_highlighted_id), "data-highlighted");
        }
        if let Some(old_sel) = old_selected_id
            && old_sel != new_id
        {
            d.remove_attribute(NodeId(old_sel), "data-selected");
        }
        d.set_attribute(NodeId(new_id), "data-highlighted", "");
        d.set_attribute(NodeId(new_id), "data-selected", "");
        drop(d);
        self.scene_dirty = true;
    }
}

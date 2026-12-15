//! The text context menu's DOM panel: built once per app and kept, opened at
//! a point with the rows' states at that moment, the spelling rows shown above
//! the edit rows, and hidden again on close.

use super::text_context_menu::*;
use super::*;
use rinch_core::dom::NodeId;

impl RinchApp {
    // ── The DOM menu ─────────────────────────────────────────────────────────

    /// Open the DOM menu for the text target holding the keyboard, at `(x, y)`
    /// — the press point, pulled back inside the viewport once its laid-out
    /// size is known. Returns whether a menu opened; `false` when no text
    /// target holds the keyboard.
    ///
    /// Replaces an open menu. The nodes are built once per app, appended to
    /// `<body>` outside every reactive scope like the `<select>` popup's, and
    /// **kept**: an open shows the same panel again with its position, each
    /// row's `data-disabled` and the highlight rewritten, and a close hides it
    /// with `display: none` — out of layout, paint, hit testing and the Tab
    /// order (the rows carry no `tabindex` in any case).
    ///
    /// `display: none` costs every later layout pass a little: text under it
    /// is laid out again each pass (#826; +0.05 ms a pass, release, measured
    /// on a themed page). `visibility: hidden` would not, and was tried: set
    /// through `set_style` it does not reach the rows (#508), and set by a
    /// stylesheet rule it hid the rows but not their text, which paint drew
    /// whatever the IFC root's visibility until #829 fixed that half. Not
    /// exempted from the scroll lock (#474): the panel declares no `overflow`,
    /// so it is no scroll container and the lock has nothing to refuse on it.
    pub fn open_text_context_menu(&mut self, x: f32, y: f32, vp_w: f32, vp_h: f32) -> bool {
        let Some(state) = self.text_edit_state() else {
            return false;
        };
        self.close_text_context_menu();
        let target = self.focus_target;
        let Some(doc) = self.doc.clone() else {
            return false;
        };

        if !self.text_menu_css_injected {
            doc.borrow_mut().load_css(TEXT_CONTEXT_MENU_CSS);
            self.text_menu_css_injected = true;
        }
        if self.text_menu_panel.is_none() {
            self.text_menu_panel = Some(Self::build_text_menu_panel(&mut doc.borrow_mut()));
        }
        let (panel_id, rows) = {
            let p = self.text_menu_panel.as_ref().expect("built above");
            (p.panel_id, p.rows.clone())
        };
        let panel = NodeId(panel_id);

        let mut d = doc.borrow_mut();
        d.set_style(panel, "left", &format!("{x}px"));
        d.set_style(panel, "top", &format!("{y}px"));
        let mut items = Vec::with_capacity(rows.len());
        // The spelling rows first (#2862), when the selection is a
        // misspelled word; hidden again when it is not.
        let spell_request = state
            .spelling
            .as_ref()
            .and_then(|_| self.text_spell.as_ref().map(|t| t.request));
        if let Some(p) = self.text_menu_panel.as_mut() {
            Self::show_spell_rows(&mut d, p, state.spelling.as_ref(), &mut items);
        }
        for (action, node_id) in rows {
            let enabled = action.enabled_in(&state);
            let row = NodeId(node_id);
            if enabled {
                d.remove_attribute(row, "data-disabled");
            } else {
                d.set_attribute(row, "data-disabled", "");
            }
            d.remove_attribute(row, "data-highlighted");
            items.push(TextMenuRow {
                action,
                node_id,
                enabled,
            });
        }
        d.set_style(panel, "display", "block");
        drop(d);

        self.open_text_menu = Some(OpenTextMenu {
            target,
            panel_id,
            items,
            highlighted: None,
            at: (x, y),
            viewport: (vp_w, vp_h),
            spell_request,
        });

        // Join the dismiss stack at open time (#671), above whatever overlay
        // the field sits in. `unowned`, so the entry keeps app lifetime rather
        // than dying with whatever scope the press happened to run under. The
        // handler can only *ask* — closing needs `&mut RinchApp` — and the
        // Escape path drains the flag the moment the dispatch returns, next to
        // the `<select>` popup's.
        let doc_key = self.doc_key();
        let asked = self.text_menu_dismiss_asked.clone();
        self.text_menu_dismiss_handle = Some(rinch_core::reactive::unowned(move || {
            rinch_core::push_dismiss_handler(doc_key, move || {
                asked.set(true);
                true
            })
        }));

        self.scene_dirty = true;
        self.resolve_and_repaint(vp_w, vp_h);

        // Now the panel has a size: keep it inside the window, as a native
        // menu flips or slides rather than hanging off the edge.
        let placed = {
            let d = doc.borrow();
            d.tree
                .get(panel_id)
                .map(|n| (n.layout.width, n.layout.height))
        };
        if let Some((w, h)) = placed {
            let left = if x + w > vp_w { (vp_w - w).max(0.0) } else { x };
            let top = if y + h > vp_h { (vp_h - h).max(0.0) } else { y };
            if left != x || top != y {
                let mut d = doc.borrow_mut();
                d.set_style(panel, "left", &format!("{left}px"));
                d.set_style(panel, "top", &format!("{top}px"));
                drop(d);
                self.scene_dirty = true;
                self.resolve_and_repaint(vp_w, vp_h);
            }
        }
        true
    }

    /// Close the DOM menu (idempotent): hide its panel and release its
    /// dismiss entry. This is the one place `open_text_menu` becomes `None`,
    /// so it is the one place the release has to be. Does not touch focus.
    pub fn close_text_context_menu(&mut self) {
        let Some(open) = self.open_text_menu.take() else {
            return;
        };
        self.text_menu_dismiss_handle = None;
        self.text_menu_dismiss_asked.set(false);
        if let Some(doc) = self.doc.clone() {
            doc.borrow_mut()
                .set_style(NodeId(open.panel_id), "display", "none");
        }
        self.scene_dirty = true;
    }

    /// Build the panel once: rows with their labels and chord hints, hidden
    /// until the first open shows it.
    pub(super) fn build_text_menu_panel(d: &mut RinchDocument) -> TextMenuPanel {
        let chord_prefix = if cfg!(target_os = "macos") {
            "\u{2318}"
        } else {
            "Ctrl+"
        };
        let body = d.body();
        let panel = d.create_element("div");
        d.set_attribute(panel, "class", "rinch-tcm-panel");
        d.set_style(panel, "display", "none");
        let mut rows = Vec::with_capacity(TextEditAction::ALL.len());
        for (i, action) in TextEditAction::ALL.into_iter().enumerate() {
            if action == TextEditAction::SelectAll {
                let sep = d.create_element("div");
                d.set_attribute(sep, "class", "rinch-tcm-sep");
                let line = d.create_element("div");
                d.set_attribute(line, "class", "rinch-tcm-sep-line");
                d.append_child(sep, line);
                d.append_child(panel, sep);
            }
            let row = d.create_element("div");
            d.set_attribute(row, "class", "rinch-tcm-item");
            d.set_attribute(row, "data-tcm-item", &i.to_string());
            let label = d.create_element("span");
            d.set_attribute(label, "class", "rinch-tcm-label");
            let label_text = d.create_text(action.label());
            d.append_child(label, label_text);
            d.append_child(row, label);
            let hint = d.create_element("span");
            d.set_attribute(hint, "class", "rinch-tcm-hint");
            let hint_text = d.create_text(&format!("{chord_prefix}{}", action.chord_letter()));
            d.append_child(hint, hint_text);
            d.append_child(row, hint);
            d.append_child(panel, row);
            rows.push((action, row.0));
        }
        d.append_child(body, panel);
        TextMenuPanel {
            panel_id: panel.0,
            rows,
            spell: None,
        }
    }

    /// One plain row, `label` in a `rinch-tcm-label`, hidden.
    pub(super) fn build_spell_row(
        d: &mut RinchDocument,
        class: &str,
        label: &str,
    ) -> (NodeId, NodeId) {
        let row = d.create_element("div");
        d.set_attribute(row, "class", class);
        d.set_style(row, "display", "none");
        let span = d.create_element("span");
        d.set_attribute(span, "class", "rinch-tcm-label");
        let text = d.create_text(label);
        d.append_child(span, text);
        d.append_child(row, span);
        (row, text)
    }

    pub(super) fn build_spell_sep(d: &mut RinchDocument) -> NodeId {
        let sep = d.create_element("div");
        d.set_attribute(sep, "class", "rinch-tcm-sep");
        d.set_style(sep, "display", "none");
        let line = d.create_element("div");
        d.set_attribute(line, "class", "rinch-tcm-sep-line");
        d.append_child(sep, line);
        sep
    }

    /// Show the spelling rows for `spelling` (or hide them for `None`), adding
    /// the enabled ones to `items` in menu order. Built at the first word
    /// that needs them; a suggestion row is added when a list is longer than
    /// any before it, and kept.
    pub(super) fn show_spell_rows(
        d: &mut RinchDocument,
        panel: &mut TextMenuPanel,
        spelling: Option<&TextSpelling>,
        items: &mut Vec<TextMenuRow>,
    ) {
        let Some(spelling) = spelling else {
            if let Some(rows) = panel.spell.as_mut().filter(|r| r.shown) {
                let all = rows.suggestions.iter().map(|&(row, _)| row).chain([
                    rows.none_row,
                    rows.sep_top,
                    rows.add_row,
                    rows.sep_bottom,
                ]);
                for id in all {
                    d.set_style(NodeId(id), "display", "none");
                }
                rows.shown = false;
            }
            return;
        };
        let pid = NodeId(panel.panel_id);
        let first_edit = NodeId(panel.rows[0].1);
        let rows = panel.spell.get_or_insert_with(|| {
            let (none_row, _) = Self::build_spell_row(
                d,
                "rinch-tcm-item rinch-tcm-no-suggestions",
                NO_SUGGESTIONS_LABEL,
            );
            d.set_attribute(none_row, "data-disabled", "");
            let sep_top = Self::build_spell_sep(d);
            let (add_row, _) = Self::build_spell_row(
                d,
                "rinch-tcm-item rinch-tcm-add-to-dictionary",
                ADD_TO_DICTIONARY_LABEL,
            );
            d.set_attribute(add_row, "data-tcm-item", "add");
            let sep_bottom = Self::build_spell_sep(d);
            for id in [none_row, sep_top, add_row, sep_bottom] {
                d.insert_before(pid, id, first_edit);
            }
            SpellRows {
                suggestions: Vec::new(),
                none_row: none_row.0,
                sep_top: sep_top.0,
                add_row: add_row.0,
                sep_bottom: sep_bottom.0,
                shown: false,
            }
        });
        while rows.suggestions.len() < spelling.suggestions.len() {
            let (row, text) = Self::build_spell_row(d, "rinch-tcm-item rinch-tcm-suggestion", "");
            d.set_attribute(row, "data-tcm-item", "suggestion");
            d.insert_before(pid, row, NodeId(rows.none_row));
            rows.suggestions.push((row.0, text.0));
        }
        let show = |d: &mut RinchDocument, id: u64, on: bool, display: &str| {
            d.set_style(NodeId(id), "display", if on { display } else { "none" });
        };
        for (i, &(row, text)) in rows.suggestions.iter().enumerate() {
            match spelling.suggestions.get(i) {
                Some(word) => {
                    d.set_text_content(NodeId(text), word);
                    d.remove_attribute(NodeId(row), "data-highlighted");
                    show(d, row, true, "flex");
                    items.push(TextMenuRow {
                        action: TextEditAction::Suggestion(i),
                        node_id: row,
                        enabled: true,
                    });
                }
                None => show(d, row, false, "flex"),
            }
        }
        let none = spelling.suggestions.is_empty()
            && !spelling.suggestions_pending
            && spelling.show_no_suggestions;
        show(d, rows.none_row, none, "flex");
        let above = none || !spelling.suggestions.is_empty();
        let add = spelling.can_add_to_dictionary;
        show(d, rows.sep_top, above && add, "block");
        show(d, rows.add_row, add, "flex");
        if add {
            d.remove_attribute(NodeId(rows.add_row), "data-highlighted");
            items.push(TextMenuRow {
                action: TextEditAction::AddToDictionary,
                node_id: rows.add_row,
                enabled: true,
            });
        }
        show(d, rows.sep_bottom, above || add, "block");
        rows.shown = true;
    }
}

/// Menu stylesheet, injected once. Theme variables with light fallbacks, like
/// the `<select>` popup's, so it looks right with or without the theme feature
/// and follows the palette when there is one.
const TEXT_CONTEXT_MENU_CSS: &str = r#"
.rinch-tcm-panel {
    position: fixed;
    z-index: 9999;
    box-sizing: border-box;
    /* Explicit (the `<select>` popup sizes itself the same way): a `width:
       auto` fixed block shrinks to fit its rows since #893, and the fixed
       width is kept so the panel does not change size. */
    width: 200px;
    padding: 4px;
    background: var(--rinch-color-body, #ffffff);
    border: 1px solid var(--rinch-color-gray-3, #dee2e6);
    border-radius: 6px;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.15);
}
.rinch-tcm-item {
    display: flex;
    justify-content: space-between;
    gap: 24px;
    padding: 6px 10px;
    border-radius: 4px;
    font-size: 14px;
    line-height: 1.4;
    color: var(--rinch-color-text, #212529);
    white-space: nowrap;
    cursor: default;
}
.rinch-tcm-hint {
    color: var(--rinch-color-dimmed, #868e96);
}
.rinch-tcm-item[data-highlighted] {
    background: var(--rinch-primary-color, #228be6);
    color: #ffffff;
}
.rinch-tcm-item[data-highlighted] .rinch-tcm-hint {
    color: #ffffff;
}
.rinch-tcm-item[data-disabled] {
    color: var(--rinch-color-gray-5, #adb5bd);
}
.rinch-tcm-item[data-disabled] .rinch-tcm-hint {
    color: var(--rinch-color-gray-5, #adb5bd);
}
.rinch-tcm-sep {
    padding: 4px 0;
}
.rinch-tcm-sep-line {
    height: 1px;
    background: var(--rinch-color-gray-3, #dee2e6);
}
"#;

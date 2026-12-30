//! The text context menu's contents, whatever draws and drives them: its rows
//! and their order, the DOM panel, and what is offered for a misspelled word.
//!
//! The desktop's menu (`app/text_context_menu.rs`, #813, #2862) and the one
//! rinch-web shows over a misspelled word in the editor (#3067) are both this.
//! Not app API: public for rinch-web, and what an app sees of it is re-exported
//! from `rinch::app`.

use rinch_core::dom::{DomDocument, NodeId};

/// A misspelled word the text context menu offers corrections for (#2862):
/// the spelling half of `TextEditState`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextSpelling {
    /// The word, as the field or editor holds it.
    pub word: String,
    /// The corrections, best first, at most
    /// [`SpellcheckConfig::menu_suggestions`](rinch_spell::runtime::SpellcheckConfig::menu_suggestions).
    /// [`TextEditAction::Suggestion`]`(i)` puts `suggestions[i]` in the
    /// word's place.
    pub suggestions: Vec<String>,
    /// The suggestions are still being computed: `suggestions` is empty for
    /// now and fills in when they arrive (the DOM menu redraws itself; a
    /// shell reads the state again).
    pub suggestions_pending: bool,
    /// Whether "Add to dictionary" is offered
    /// ([`SpellcheckConfig::menu_add_to_dictionary`](rinch_spell::runtime::SpellcheckConfig::menu_add_to_dictionary)).
    pub can_add_to_dictionary: bool,
    /// Whether a disabled "No spelling suggestions" row stands in for an
    /// empty list
    /// ([`SpellcheckConfig::menu_no_suggestions_row`](rinch_spell::runtime::SpellcheckConfig::menu_no_suggestions_row)).
    pub show_no_suggestions: bool,
}

/// The label of the disabled row that stands in for no suggestions, Chrome's
/// wording (`IDS_CONTENT_CONTEXT_NO_SPELLING_SUGGESTIONS`).
pub const NO_SUGGESTIONS_LABEL: &str = "No spelling suggestions";

/// The label of the "Add to dictionary" row, Chrome's.
pub const ADD_TO_DICTIONARY_LABEL: &str = "Add to dictionary";

/// One of the built-in text-editing operations: the four edit rows, and the
/// two spelling rows a misspelled word adds (#2862).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextEditAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
    /// Replace the misspelled word with suggestion `i` of
    /// [`TextSpelling::suggestions`], as one edit the user can undo, through the
    /// path typing takes (so `oninput` fires, and the editor's `on_change`).
    Suggestion(usize),
    /// Add the misspelled word to the personal dictionary
    /// ([`rinch_spell::runtime::add_to_dictionary`]): the app's dictionary
    /// listener hears of it, and every mark of it goes, in every field and
    /// editor.
    AddToDictionary,
}

impl TextEditAction {
    /// The menu rows, in the order the menu shows them.
    const ALL: [TextEditAction; 4] = [
        TextEditAction::Cut,
        TextEditAction::Copy,
        TextEditAction::Paste,
        TextEditAction::SelectAll,
    ];

    /// An edit row's label (the spelling rows are labelled as
    /// they are shown).
    fn label(self) -> &'static str {
        match self {
            TextEditAction::Cut => "Cut",
            TextEditAction::Copy => "Copy",
            TextEditAction::Paste => "Paste",
            TextEditAction::SelectAll => "Select all",
            TextEditAction::Suggestion(_) => "",
            TextEditAction::AddToDictionary => ADD_TO_DICTIONARY_LABEL,
        }
    }

    /// The letter of the item's chord, shown as its hint.
    fn chord_letter(self) -> &'static str {
        match self {
            TextEditAction::Cut => "X",
            TextEditAction::Copy => "C",
            TextEditAction::Paste => "V",
            TextEditAction::SelectAll => "A",
            TextEditAction::Suggestion(_) | TextEditAction::AddToDictionary => "",
        }
    }
}

/// The menu's nodes, built once per app and kept on the desktop: a trailing
/// `<body>` child hidden with `display: none` between opens. Rebuilding per open leaked 22
/// slab entries per right-click for the session — `rinch-dom` frees nothing on
/// `remove_node` (#723) — and every later layout walked the dead panels
/// (measured by #817's review: 37x on the layout pass after 1000 opens).
pub struct TextMenuPanel {
    pub panel_id: u64,
    /// `(action, row node id)` in menu order.
    pub rows: Vec<(TextEditAction, u64)>,
    /// The spelling rows, built at the first open on a misspelled word (an
    /// app that never has one never builds them), kept and hidden like the
    /// panel.
    pub spell: Option<SpellRows>,
}

/// The spelling rows above the edit rows: the suggestions (one row per
/// suggestion, grown as needed), the "No spelling suggestions" row, a
/// separator, "Add to dictionary", and the separator above the edit rows.
pub struct SpellRows {
    /// `(row, its label's text node)`, in order.
    suggestions: Vec<(u64, u64)>,
    none_row: u64,
    sep_top: u64,
    add_row: u64,
    sep_bottom: u64,
    /// Whether any of them is showing (a menu with no spelling hides them
    /// only once).
    shown: bool,
}

/// A row of the open menu.
pub struct TextMenuRow {
    pub action: TextEditAction,
    pub node_id: u64,
    pub enabled: bool,
}

impl TextMenuPanel {
    /// Build the panel once: rows with their labels and chord hints, hidden
    /// until the first open shows it, the last child of `parent`. `mac` writes
    /// the hints as macOS does.
    pub fn build(d: &mut dyn DomDocument, parent: NodeId, mac: bool) -> TextMenuPanel {
        let chord_prefix = if mac { "\u{2318}" } else { "Ctrl+" };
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
        d.append_child(parent, panel);
        TextMenuPanel {
            panel_id: panel.0,
            rows,
            spell: None,
        }
    }

    /// Fill the rows in and show the panel at `at`: the spelling rows for
    /// `spelling`, then the edit rows, each enabled as `enabled` says. Answers
    /// the rows showing, in menu order, none highlighted.
    pub fn show(
        &mut self,
        d: &mut dyn DomDocument,
        at: (f32, f32),
        enabled: impl Fn(TextEditAction) -> bool,
        spelling: Option<&TextSpelling>,
    ) -> Vec<TextMenuRow> {
        let panel = NodeId(self.panel_id);
        d.set_style(panel, "left", &format!("{}px", at.0));
        d.set_style(panel, "top", &format!("{}px", at.1));
        let mut items = Vec::with_capacity(self.rows.len());
        self.show_spell_rows(d, spelling, &mut items);
        for &(action, node_id) in &self.rows {
            let enabled = enabled(action);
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
        items
    }

    /// Show the spelling rows for `spelling` (or hide them for `None`), adding
    /// the enabled ones to `items` in menu order. Built at the first word
    /// that needs them; a suggestion row is added when a list is longer than
    /// any before it, and kept.
    fn show_spell_rows(
        &mut self,
        d: &mut dyn DomDocument,
        spelling: Option<&TextSpelling>,
        items: &mut Vec<TextMenuRow>,
    ) {
        let Some(spelling) = spelling else {
            if let Some(rows) = self.spell.as_mut().filter(|r| r.shown) {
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
        let pid = NodeId(self.panel_id);
        let first_edit = NodeId(self.rows[0].1);
        let rows = self.spell.get_or_insert_with(|| {
            let (none_row, _) = build_spell_row(
                d,
                "rinch-tcm-item rinch-tcm-no-suggestions",
                NO_SUGGESTIONS_LABEL,
            );
            d.set_attribute(none_row, "data-disabled", "");
            let sep_top = build_spell_sep(d);
            let (add_row, _) = build_spell_row(
                d,
                "rinch-tcm-item rinch-tcm-add-to-dictionary",
                ADD_TO_DICTIONARY_LABEL,
            );
            d.set_attribute(add_row, "data-tcm-item", "add");
            let sep_bottom = build_spell_sep(d);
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
            let (row, text) = build_spell_row(d, "rinch-tcm-item rinch-tcm-suggestion", "");
            d.set_attribute(row, "data-tcm-item", "suggestion");
            d.insert_before(pid, row, NodeId(rows.none_row));
            rows.suggestions.push((row.0, text.0));
        }
        let show = |d: &mut dyn DomDocument, id: u64, on: bool, display: &str| {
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

/// One plain row, `label` in a `rinch-tcm-label`, hidden.
fn build_spell_row(d: &mut dyn DomDocument, class: &str, label: &str) -> (NodeId, NodeId) {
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

fn build_spell_sep(d: &mut dyn DomDocument) -> NodeId {
    let sep = d.create_element("div");
    d.set_attribute(sep, "class", "rinch-tcm-sep");
    d.set_style(sep, "display", "none");
    let line = d.create_element("div");
    d.set_attribute(line, "class", "rinch-tcm-sep-line");
    d.append_child(sep, line);
    sep
}

/// The next enabled row from `from` in direction `dir` (1 down, -1 up),
/// wrapping; from `None`, the first or the last one.
pub fn next_row(items: &[TextMenuRow], from: Option<usize>, dir: isize) -> Option<usize> {
    let count = items.len() as isize;
    let mut i = from.map_or(if dir > 0 { -1 } else { count }, |i| i as isize);
    for _ in 0..count {
        i = (i + dir).rem_euclid(count);
        if items[i as usize].enabled {
            return Some(i as usize);
        }
    }
    None
}

/// Move the highlight from row `*highlighted` to row `to`; answers whether it
/// moved.
pub fn move_highlight(
    d: &mut dyn DomDocument,
    items: &[TextMenuRow],
    highlighted: &mut Option<usize>,
    to: Option<usize>,
) -> bool {
    if to == *highlighted {
        return false;
    }
    let node = |i: Option<usize>| i.and_then(|i| items.get(i)).map(|r| NodeId(r.node_id));
    if let Some(row) = node(*highlighted) {
        d.remove_attribute(row, "data-highlighted");
    }
    if let Some(row) = node(to) {
        d.set_attribute(row, "data-highlighted", "");
    }
    *highlighted = to;
    true
}

/// Where a panel of `size` opened at `at` goes to stay inside `viewport`, as a
/// native menu slides rather than hanging off the edge.
pub fn keep_inside(at: (f32, f32), size: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    let slide = |at: f32, size: f32, room: f32| {
        if at + size > room {
            (room - size).max(0.0)
        } else {
            at
        }
    };
    (
        slide(at.0, size.0, viewport.0),
        slide(at.1, size.1, viewport.1),
    )
}

/// What the menu offers for the misspelled `word`, its suggestions asked for.
/// They are computed on the one suggestion thread
/// ([`rinch_spell::runtime::suggest`], which drops a request a newer one
/// supersedes, so repeated presses never pile up), and this waits up to
/// [`menu_suggest_wait_ms`](rinch_spell::runtime::SpellcheckConfig::menu_suggest_wait_ms)
/// for them; `found` also hears them whenever they come. Under inline jobs
/// (tests, wasm) they are computed here. `None` with spellcheck off.
pub fn spelling_for(
    word: String,
    found: impl FnOnce(Vec<String>) + Send + 'static,
) -> Option<TextSpelling> {
    use std::sync::mpsc::{RecvTimeoutError, TryRecvError, channel};
    let session = rinch_spell::runtime::session()?;
    let max = session.menu_suggestions();
    let checker = session.loaded_checker().filter(|_| max > 0);
    let (suggestions, suggestions_pending) = match checker {
        None => (Vec::new(), false),
        Some(checker) => {
            let (tx, rx) = channel();
            rinch_spell::runtime::suggest(checker, word.clone(), max, move |list| {
                let _ = tx.send(list.clone());
                found(list);
            });
            let wait = std::time::Duration::from_millis(u64::from(session.menu_suggest_wait_ms()));
            // Asked without waiting first: a browser's page has no clock for
            // `recv_timeout`, and its suggestions are already here.
            let answer = match rx.try_recv() {
                Err(TryRecvError::Empty) => rx.recv_timeout(wait),
                answer => answer.map_err(|_| RecvTimeoutError::Disconnected),
            };
            match answer {
                Ok(list) => (list, false),
                Err(RecvTimeoutError::Timeout) => (Vec::new(), true),
                // Superseded unrun (another window's press): none.
                Err(RecvTimeoutError::Disconnected) => (Vec::new(), false),
            }
        }
    };
    Some(TextSpelling {
        word,
        suggestions,
        suggestions_pending,
        can_add_to_dictionary: session.menu_add_to_dictionary(),
        show_no_suggestions: session.menu_no_suggestions_row(),
    })
}

/// Menu stylesheet, injected once. Theme variables with light fallbacks, like
/// the `<select>` popup's, so it looks right with or without the theme feature
/// and follows the palette when there is one.
pub const TEXT_CONTEXT_MENU_CSS: &str = r#"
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

//! The built-in text context menu (issue #813): a right-press on a text
//! target — an `<input>` of a text-like type, a `<textarea>`, or the rich-text
//! `Editor` — opens **Cut / Copy / Paste / Select all**, and each item runs the
//! exact code its keyboard chord runs.
//!
//! Two halves, and the split is the point:
//!
//! - **The seam** — [`TextEditState`], [`TextEditAction`],
//!   [`RinchApp::text_edit_state`], [`RinchApp::perform_text_edit`] and
//!   [`RinchApp::prepare_text_context_target`] — is platform-neutral. It knows
//!   what the focused text target can do, where its selection is, and how to do
//!   each thing, and it knows nothing about how the choice is presented.
//! - **The presentation** is a runtime-built DOM overlay on desktop
//!   ([`RinchApp::open_text_context_menu`]), the same shape as the native
//!   `<select>` popup (`select_widget.rs`): body-portal nodes outside every
//!   reactive scope, an entry on the dismiss stack pushed at *open* time
//!   (#671), and a close on any press outside it. A shell that has a native
//!   text toolbar of its own — Android's — asks for
//!   [`TextContextMenuPresentation::Shell`] and receives
//!   [`AppAction::ShowTextContextMenu`] instead, with the caret and selection
//!   already prepared, and drives the toolbar's items through
//!   [`RinchApp::perform_text_edit`].
//!
//! Precedence is the existing one: a live `data-oncontextmenu` on the pressed
//! node or an ancestor wins, and the built-in menu is consulted only when
//! nothing handled the press.
//!
//! **Spelling (#2862, stage 3).** A right press on a word the spellchecker
//! marked selects the word (Chrome's rule, measured in Chrome 158) and the
//! menu opens with its suggestions on top (up to
//! [`SpellcheckConfig::menu_suggestions`](rinch_spell::runtime::SpellcheckConfig::menu_suggestions),
//! Chrome's three), then "Add to dictionary", then the edit rows.
//! [`TextEditState::spelling`] carries them to a shell, and
//! [`TextEditAction::Suggestion`] / [`TextEditAction::AddToDictionary`] run
//! them. The suggestions are computed at the press on the suggestion thread:
//! the press waits up to
//! [`menu_suggest_wait_ms`](rinch_spell::runtime::SpellcheckConfig::menu_suggest_wait_ms)
//! for them, and if they come later the open menu is filled in when they
//! arrive.
//!
//! This module holds the types and the seam's state and edits. Where a press
//! lands and the caret it makes is `text_menu_target`; the DOM panel is
//! `text_menu_panel`, its pointer and key input `text_menu_input`, and the
//! spelling rows `text_menu_spelling`.

use super::*;

/// What the text target holding the keyboard can do right now, and where a
/// toolbar anchors.
///
/// `None` from [`RinchApp::text_edit_state`] means no text target holds the
/// keyboard. The four `can_*` flags are the enabled states of the four
/// [`TextEditAction`]s:
///
/// - `can_cut`: a non-empty selection, in a writable, non-`password` field.
/// - `can_copy`: a non-empty selection, not in a `password` field.
/// - `can_paste`: the field is writable. **The clipboard is not read to decide
///   this** — a read can block for up to four seconds on X11 (issue #149) — so
///   Paste stays enabled over an empty clipboard, where a native menu would
///   grey it out. Pasting nothing then does nothing.
/// - `can_select_all`: the field has content.
///
/// **All three clipboard flags are `false` when `rinch` was built without the
/// `clipboard` feature**: there is no clipboard for Copy or Paste to reach, and
/// an enabled Cut would delete text it never copied. The chord and
/// [`RinchApp::perform_text_edit`] agree: without the feature, Cut on an
/// `<input>`/`<textarea>` does nothing (issue #823), as it does in the editor.
///
/// A `disabled` field never takes the keyboard (issue #315), so it never
/// reaches here; a `readonly` one does, with `can_cut` and `can_paste` off —
/// and so does a read-only editor (`EditorHandle::set_read_only`), the same way.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextEditState {
    pub can_cut: bool,
    pub can_copy: bool,
    pub can_paste: bool,
    pub can_select_all: bool,
    /// The selection's — or, collapsed, the caret's — rect in **logical window
    /// px** as `(x, y, w, h)`: where a floating toolbar anchors. A collapsed
    /// caret is a 1px-wide rect at the caret; a selection on one line is the
    /// rect from its start caret to its end caret over that line; a selection
    /// spanning lines (a `<textarea>`, a multi-block editor selection) is the
    /// **bounding box of the two caret rects** — left and right from the two
    /// carets, top of the first line to the bottom of the last — rather than
    /// the union of the full line boxes. The field's own text layout is
    /// measured for it (a `password` field through its bullets), which is why
    /// [`RinchApp::text_edit_state`] takes `&mut self`.
    pub anchor: (f32, f32, f32, f32),
    /// The misspelled word the selection is, when a context gesture landed
    /// on a word the spellchecker marked (and selected it), with what the
    /// menu offers for it. `None` otherwise, and again once the selection or
    /// the word changes.
    pub spelling: Option<TextSpelling>,
}

/// A misspelled word the text context menu offers corrections for (#2862):
/// the spelling half of [`TextEditState`].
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

/// The misspelled word a context gesture landed on: what
/// [`TextEditState::spelling`] reports while the word stays selected.
pub(crate) struct SpellTarget {
    pub target: FocusTarget,
    /// The word's byte range in a field's value, or its document range in
    /// the editor.
    pub range: std::ops::Range<usize>,
    pub word: String,
    pub suggestions: Vec<String>,
    pub pending: bool,
    pub request: u64,
    pub add: bool,
    pub no_row: bool,
}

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
    /// [`TextEditState::spelling`], as one edit the user can undo, through the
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
    pub(super) const ALL: [TextEditAction; 4] = [
        TextEditAction::Cut,
        TextEditAction::Copy,
        TextEditAction::Paste,
        TextEditAction::SelectAll,
    ];

    /// An edit row's label (the spelling rows are labelled by
    /// [`RinchApp::open_text_context_menu`]).
    pub(super) fn label(self) -> &'static str {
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
    pub(super) fn chord_letter(self) -> &'static str {
        match self {
            TextEditAction::Cut => "X",
            TextEditAction::Copy => "C",
            TextEditAction::Paste => "V",
            TextEditAction::SelectAll => "A",
            TextEditAction::Suggestion(_) | TextEditAction::AddToDictionary => "",
        }
    }

    pub(super) fn enabled_in(self, state: &TextEditState) -> bool {
        match self {
            TextEditAction::Cut => state.can_cut,
            TextEditAction::Copy => state.can_copy,
            TextEditAction::Paste => state.can_paste,
            TextEditAction::SelectAll => state.can_select_all,
            TextEditAction::Suggestion(i) => state
                .spelling
                .as_ref()
                .is_some_and(|s| i < s.suggestions.len()),
            TextEditAction::AddToDictionary => state
                .spelling
                .as_ref()
                .is_some_and(|s| s.can_add_to_dictionary),
        }
    }
}

/// Who presents the menu once a context-menu gesture has landed on a text
/// target and the caret has been placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum TextContextMenuPresentation {
    /// The runtime opens its own DOM menu. The default, and what desktop uses.
    #[default]
    Dom,
    /// The runtime emits [`AppAction::ShowTextContextMenu`] and opens nothing;
    /// the shell reads [`RinchApp::text_edit_state`] and shows its own
    /// toolbar, driving each item through [`RinchApp::perform_text_edit`].
    Shell,
}

/// The menu's nodes, built once per app and kept: a trailing `<body>` child
/// hidden with `display: none` between opens. Rebuilding per open leaked 22
/// slab entries per right-click for the session — `rinch-dom` frees nothing on
/// `remove_node` (#723) — and every later layout walked the dead panels
/// (measured by #817's review: 37x on the layout pass after 1000 opens).
pub(crate) struct TextMenuPanel {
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
pub(crate) struct SpellRows {
    /// `(row, its label's text node)`, in order.
    pub(super) suggestions: Vec<(u64, u64)>,
    pub(super) none_row: u64,
    pub(super) sep_top: u64,
    pub(super) add_row: u64,
    pub(super) sep_bottom: u64,
    /// Whether any of them is showing (a menu with no spelling hides them
    /// only once).
    pub(super) shown: bool,
}

/// The open DOM menu: which target, the rows' states at open, the highlight.
pub(crate) struct OpenTextMenu {
    /// The text target the menu was opened for. The menu lives exactly as long
    /// as this target holds the keyboard.
    pub target: FocusTarget,
    /// The panel showing — [`TextMenuPanel::panel_id`], copied for the readers.
    pub panel_id: u64,
    /// The item rows, in menu order.
    pub items: Vec<TextMenuRow>,
    /// The highlighted row, if any. None until the pointer or an arrow key
    /// picks one, as a native menu opens with nothing highlighted.
    pub highlighted: Option<usize>,
    /// Where it was opened, and in what viewport: suggestions that arrive
    /// after the menu opened redraw it there.
    pub at: (f32, f32),
    pub viewport: (f32, f32),
    /// The suggestion request its spelling rows show, if any.
    pub spell_request: Option<u64>,
}

pub(crate) struct TextMenuRow {
    pub action: TextEditAction,
    pub node_id: u64,
    pub enabled: bool,
}

/// A text target under a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextTarget {
    /// A text-like `<input>` or a `<textarea>`.
    Input(u64),
    /// A rich-text editor, by container node id.
    #[cfg(feature = "windowing")]
    Editor(u64),
}

/// An editor context press resolved on the tree as it was pressed — see
/// [`RinchApp::resolve_editor_context_press`].
#[cfg(feature = "windowing")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EditorContextPress {
    /// The editor's container node id.
    pub(crate) container: u64,
    /// What the press pointed at; `None` when it missed every textblock.
    pub(crate) at: Option<EditorPressAt>,
}

/// What an [`EditorContextPress`] pointed at.
#[cfg(feature = "windowing")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EditorPressAt {
    /// An image or rule: the node selection a press on it makes.
    Node(rinch_editor_core::Selection),
    /// A document position in a textblock.
    Pos(rinch_editor_core::Pos),
}

impl RinchApp {
    // ── The seam ─────────────────────────────────────────────────────────────

    /// Choose who presents the menu after a context-menu gesture on a text
    /// target. Desktop leaves the default, [`TextContextMenuPresentation::Dom`].
    pub fn set_text_context_menu_presentation(
        &mut self,
        presentation: TextContextMenuPresentation,
    ) {
        self.text_menu_presentation = presentation;
    }

    /// What the text target holding the keyboard can do right now, or `None`
    /// when no text target holds it.
    ///
    /// Read, not cached: it answers for the state as it is at the call, so a
    /// shell may poll it to keep a toolbar's items current — it is cheap
    /// enough for that (no serialization, no document walk; the field's text
    /// layout is rebuilt for the anchor, which is what `&mut self` is for).
    pub fn text_edit_state(&mut self) -> Option<TextEditState> {
        match self.focus_target {
            FocusTarget::Input(node_id) => {
                // An app write since the last frame (a timer, a drained
                // `Signal::send`) is in the DOM's `value` but not yet in the
                // editable state, whose offsets would then index the old text
                // while the layout below is built from the new one — slicing a
                // password value at them panicked. Adopt first, as a frame does.
                self.adopt_focused_input_value_from_dom();
                let doc = self.doc.clone()?;
                let state = self.focused_input_state.as_ref()?;
                let (has_selection, writable, password, has_content) = {
                    let d = doc.borrow();
                    let node = d.tree.get(node_id)?;
                    if !Self::is_text_like_field(node) {
                        return None;
                    }
                    (
                        !state.selection.is_cursor(),
                        !Self::node_is_readonly(node),
                        Self::is_password_field(node),
                        !state.document.to_text().is_empty(),
                    )
                };
                let (start, end) = (state.selection.start().0, state.selection.end().0);
                let head = state.selection.head.0;
                let anchor = {
                    let d = doc.borrow();
                    // The head is drawn with its affinity: an upstream caret
                    // at a soft wrap ends the upper line (#941).
                    let head_affinity = d
                        .tree
                        .get(node_id)
                        .map(rinch_dom::form_control::caret_affinity)
                        .unwrap_or_default();
                    let mut caret = |offset: usize| {
                        Self::input_caret_rect_with_affinity(
                            &d.tree,
                            &mut self.hit_test_font_cx,
                            &mut self.hit_test_layout_cx,
                            node_id,
                            offset,
                            if offset == head {
                                head_affinity
                            } else {
                                rinch_core::dom::CaretAffinity::Downstream
                            },
                        )
                    };
                    // Clipped to the field's own box. Paint does not clip there:
                    // it draws a `<textarea>`'s first-line caret 1px above the
                    // box (measured: caret top y 24, box top 25), and a
                    // `<textarea>`'s text can overflow it (#827). A toolbar
                    // anchored to the field should not overhang it.
                    match (caret(start), caret(end)) {
                        (Some(a), Some(b)) => Some(clip_rect(
                            union_of_caret_rects(a, b),
                            painted_element_box(&d.tree, node_id),
                        )),
                        _ => None,
                    }
                };
                // An empty field has no layout to measure: the IME candidate
                // box's old approximation (the text origin, full height) stands in.
                let anchor = anchor
                    .or_else(|| self.input_text_origin_area(node_id))
                    .unwrap_or_else(|| painted_element_box(&doc.borrow().tree, node_id));
                // None of the three is ever decided by reading the clipboard —
                // see the type's doc — and all three are off without one.
                let clipboard = cfg!(feature = "clipboard");
                Some(TextEditState {
                    can_cut: has_selection && writable && !password && clipboard,
                    can_copy: has_selection && !password && clipboard,
                    can_paste: writable && clipboard,
                    can_select_all: has_content,
                    anchor,
                    spelling: self.live_spelling(),
                })
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                let handle = crate::editor::editor_for_doc(self.doc_key(), container)?;
                let selection = handle.selection();
                // A non-empty selection is what `editor_copy` serializes; the
                // serialization itself is not repeated here (this is polled).
                let can_copy = !selection.is_empty() && cfg!(feature = "clipboard");
                let anchor = self
                    .editor_selection_anchor(&handle, &selection)
                    .or_else(|| {
                        let doc = self.doc.as_ref()?;
                        Some(painted_element_box(&doc.borrow().tree, container))
                    })?;
                // `content_size` is a stored count, not a walk: an empty editor
                // is one empty paragraph, size 2, so anything larger holds a
                // character, an atom or a further block to select.
                let can_select_all = handle.doc().content_size() > 2;
                // A read-only editor (`EditorHandle::set_read_only`) is a
                // `readonly` field: it copies and selects, and offers neither
                // Cut (copy plus a delete it would refuse) nor Paste.
                let writable = !handle.refuses_edits();
                Some(TextEditState {
                    can_cut: can_copy && writable,
                    can_copy,
                    can_paste: writable && cfg!(feature = "clipboard"),
                    can_select_all,
                    anchor,
                    spelling: self.live_spelling(),
                })
            }
            _ => None,
        }
    }

    /// Run `action` on the text target holding the keyboard, through **the
    /// same code its chord runs**: `handle_cut` / `handle_copy` /
    /// `handle_paste` / `handle_select_all` for an `<input>`/`<textarea>`, and
    /// `editor_cut` / `editor_copy` / the asynchronous anchored paste (#149) /
    /// the `selectAll` command for the editor. A no-op, returning no actions,
    /// when no text target holds the keyboard.
    ///
    /// The enabled state is **not** re-checked here: a disabled item is never
    /// dispatched by the menu, and a shell driving its own toolbar is expected
    /// to grey its items from [`Self::text_edit_state`] the same way. Running
    /// an action its state forbids is harmless anyway — a read-only field
    /// refuses the mutation at the command level, and cutting nothing cuts
    /// nothing — which is exactly what the chord does in the same state.
    ///
    /// [`TextEditAction::Suggestion`] and [`TextEditAction::AddToDictionary`]
    /// act on [`TextEditState::spelling`]'s word, and do nothing when there is
    /// none (the word is no longer selected, or no longer marked).
    pub fn perform_text_edit(&mut self, action: TextEditAction) -> Vec<AppAction> {
        match action {
            TextEditAction::Suggestion(i) => return self.replace_misspelling(i),
            TextEditAction::AddToDictionary => return self.add_misspelling_to_dictionary(),
            _ => {}
        }
        match self.focus_target {
            FocusTarget::Input(_) => {
                match action {
                    TextEditAction::Cut => {
                        self.handle_cut();
                    }
                    TextEditAction::Copy => {
                        self.handle_copy();
                    }
                    TextEditAction::Paste => {
                        self.handle_paste();
                    }
                    TextEditAction::SelectAll => {
                        self.handle_select_all();
                    }
                    TextEditAction::Suggestion(_) | TextEditAction::AddToDictionary => {}
                }
                self.scene_dirty = true;
                vec![AppAction::RequestRedraw]
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(container) => {
                let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), container) else {
                    return Vec::new();
                };
                match action {
                    #[cfg(feature = "clipboard")]
                    TextEditAction::Cut => {
                        self.editor_cut(&handle);
                    }
                    #[cfg(feature = "clipboard")]
                    TextEditAction::Copy => self.editor_copy(&handle),
                    #[cfg(feature = "clipboard")]
                    TextEditAction::Paste => {
                        self.editor_paste(&handle);
                    }
                    // Without a clipboard the chord path has nothing to bind
                    // these to either (its clipboard block is compiled out and
                    // the keymap never binds them), so they do nothing here too.
                    #[cfg(not(feature = "clipboard"))]
                    TextEditAction::Cut | TextEditAction::Copy | TextEditAction::Paste => {}
                    // `Mod-a` resolves to this same command through the keymap.
                    TextEditAction::SelectAll => {
                        handle.command("selectAll");
                    }
                    TextEditAction::Suggestion(_) | TextEditAction::AddToDictionary => {}
                }
                self.refresh_editor_overlays();
                self.scene_dirty = true;
                vec![AppAction::RequestRedraw]
            }
            _ => Vec::new(),
        }
    }
}

/// `r` intersected with `bounds`, both `(x, y, w, h)`; a rect entirely outside
/// collapses to a 1px-wide, 0-high rect at the nearest edge.
fn clip_rect(r: (f32, f32, f32, f32), bounds: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let left = r.0.max(bounds.0).min(bounds.0 + bounds.2);
    let top = r.1.max(bounds.1).min(bounds.1 + bounds.3);
    let right = (r.0 + r.2).min(bounds.0 + bounds.2).max(left);
    let bottom = (r.1 + r.3).min(bounds.1 + bounds.3).max(top);
    (left, top, (right - left).max(1.0), bottom - top)
}

/// The bounding box of two caret rects `(x, y, w, h)`: on one line, the rect
/// from the first caret to the second; across lines, left and right from the
/// two carets and top of the first to the bottom of the last.
fn union_of_caret_rects(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let left = a.0.min(b.0);
    let top = a.1.min(b.1);
    let right = (a.0 + a.2).max(b.0 + b.2);
    let bottom = (a.1 + a.3).max(b.1 + b.3);
    (left, top, (right - left).max(1.0), bottom - top)
}

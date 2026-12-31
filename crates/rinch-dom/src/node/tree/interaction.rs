//! [`Interaction`], the `NodeTree::interaction` group of per-document state.

use crate::node::RawNodeId;
use std::collections::HashMap;
use std::collections::HashSet;

/// Which nodes the user is interacting with: hover, focus, the keyboard editor,
/// `:active`, and form-control selection state.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.interaction`.
pub struct Interaction {
    /// Currently hovered node ID (for CSS :hover).
    pub hovered_node: Option<RawNodeId>,
    /// Currently focused node ID (for CSS :focus).
    pub focused_node: Option<RawNodeId>,
    /// Whether [`Self::focused_node`] is editable by its computed
    /// `-webkit-user-modify`, as `:focus-visible` last read it (#3768,
    /// `node::focus_ring`). A copy, because the element's own style is
    /// borrowed while Stylo matches it: set when the focus moves, and brought
    /// up to date after each style resolve (`sync_focused_editable`), so
    /// between a style write and the next resolve it holds the old answer.
    pub focused_editable: bool,
    /// The `focusVisible` the focus of [`Self::focused_node`] asked for
    /// (`FocusOptions::focus_visible`, #3767): `Some` decides
    /// `:focus-visible` outright while the node keeps the focus. A focus
    /// move clears it. Here, not on `Node`, as only one node has the focus.
    pub focus_visible_forced: Option<bool>,
    /// The container of the rich-text editor holding the keyboard, when one
    /// does (issue #1126). Kept by the runtime's focus arbiter; an editor takes
    /// no CSS `:focus`, so it is not [`Self::focused_node`]. What
    /// `DomFocus::active_element` answers for it, so an overlay opened from
    /// an editor remembers the editor as its opener.
    pub keyboard_editor: Option<RawNodeId>,
    /// The id (`data-render-surface`) of the render surface holding the
    /// keyboard, when one does. Kept as [`Self::keyboard_editor`] is, and like
    /// an editor it takes no `:focus`. `DomFocus::keyboard_holder` answers its
    /// element (#3090); `active_element` does not name it.
    pub keyboard_surface: Option<usize>,
    /// Currently active (mouse-pressed) node ID (for CSS :active).
    pub active_node: Option<RawNodeId>,
    /// The element the primary button is held down on, for the click its
    /// release makes. The runtime sets it at the press and clears it at the
    /// release. The document clears it when the element, or one it is in,
    /// leaves its parent: removed, or moved, even back to where it was. No
    /// click follows then, as in Chrome 158 (#3873).
    pub press_target: Option<RawNodeId>,
    /// The element last pressed, if no element has taken the keyboard since:
    /// where Tab starts when nothing is focused (HTML's sequential focus
    /// navigation starting point). The runtime sets it at a press and clears
    /// it when something takes the keyboard. It is no focus: nothing matches
    /// `:focus` for it, and `DomFocus::active_element` does not answer it.
    pub tab_start: Option<RawNodeId>,
    /// The element last pressed, while nothing has the focus because that press
    /// was on nothing focusable (`DomFocus::unfocused_press`). Unlike
    /// `tab_start`, never set by a press that kept the focus where it was. When
    /// the element leaves its parent (its click redrew it), that parent stands
    /// for it: the press was in there.
    pub unfocused_press: Option<RawNodeId>,
    /// `<select>` elements whose own `value` attribute is currently the
    /// *freshest* selection write — the one `resolve_selected_index`'s step 1
    /// should answer from (issue #757).
    ///
    /// A `<select>`'s `value` attribute is rinch's own invention (HTML has no
    /// such content attribute); the desktop popup's pick writes it
    /// (`app/select_widget.rs`'s `commit_select`), and so does the `value:`
    /// rsx prop. A live `<option selected>` write is the other way to move
    /// the selection. Chrome and rinch-web have only the second mechanism, so
    /// whichever happens most recently is "the" selection there; desktop used
    /// to let the `value` attribute win unconditionally once present, which
    /// meant a user's pick could never be overtaken by a later script write —
    /// the opposite of every other browser-matched behaviour in this file.
    ///
    /// A select's id is inserted here by every live `value` attribute write
    /// (`RinchDocument::set_attribute`) and removed by
    /// `crate::select::set_option_selectedness` whenever one of ITS options'
    /// selectedness is set to `true` through a **live** write — so the most
    /// recent of the two kinds of write wins, matching a browser's single
    /// "last write wins" model despite rinch tracking the two as separate
    /// mechanisms. `crate::select::options_inserted` — which re-applies an
    /// already-decided selectedness when a detached option (built with its
    /// `selected` attribute already present, the common `rsx!` construction
    /// order) is attached to its select — deliberately does **not** clear an
    /// entry here: that call is materializing state decided earlier while
    /// detached, not a new write, and must not let attachment order override
    /// a `value:` prop set at the same time
    /// (`select_value_attribute_wins_over_selected_attribute` in
    /// `select_tests.rs` pins this half). Removed outright when the `value`
    /// attribute is removed, and when the select node itself is freed.
    pub select_value_fresh: HashSet<RawNodeId>,
    /// The selection each text control had when it last lost the keyboard,
    /// or the one stashed for its next focus — `(start, end, direction)` in
    /// UTF-16 code units, written by the desktop runtime — so
    /// `DomFocus::text_selection_range` answers for an unfocused control as
    /// a browser does (issue #1678). Dropped with the node.
    pub text_selections: HashMap<RawNodeId, (usize, usize, rinch_core::dom::SelectionDirection)>,
}

impl crate::NodeTree {
    /// `child` is leaving `parent`: forget [`Interaction::press_target`] if it
    /// is `child` or inside it, and let `parent` stand for an
    /// [`Interaction::unfocused_press`] that is. Called while the nodes inside
    /// `child` still name their parents.
    pub(crate) fn forget_press_in(&mut self, parent: RawNodeId, child: RawNodeId) {
        if self.is_in(self.interaction.press_target, child) {
            self.interaction.press_target = None;
        }
        if self.is_in(self.interaction.unfocused_press, child) {
            self.interaction.unfocused_press = Some(parent);
        }
    }

    /// Whether `node` is `top` or inside it.
    fn is_in(&self, node: Option<RawNodeId>, top: RawNodeId) -> bool {
        std::iter::successors(node, |&id| self.get(id)?.parent).any(|id| id == top)
    }
}

impl Interaction {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            hovered_node: None,
            focused_node: None,
            focused_editable: false,
            focus_visible_forced: None,
            keyboard_editor: None,
            keyboard_surface: None,
            active_node: None,
            press_target: None,
            tab_start: None,
            unfocused_press: None,
            select_value_fresh: HashSet::new(),
            text_selections: HashMap::new(),
        }
    }
}

impl Default for Interaction {
    fn default() -> Self {
        Self::new()
    }
}

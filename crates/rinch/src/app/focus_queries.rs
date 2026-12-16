//! What holds focus, as the shells and embedders ask it: a focused field,
//! node, key consumer, contenteditable or editor, the blinking caret's
//! editor, and who owns a key (`key_owner`, `windowing` only), which menu
//! shortcuts are matched against.

use super::*;

impl RinchApp {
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
    /// set `true` by Tab/`request_focus`/programmatic
    /// [`NodeHandle::focus`](rinch_core::dom::NodeHandle::focus)
    /// (`RinchApp::focus_element_with_ring`, `focus_requests.rs`, which Tab
    /// handling reaches too) and by a key that reaches rinch while the node
    /// has the focus (`ring_focus_after_key`, Chrome's live `:focus-visible`,
    /// #3749), and **not** by a mouse press claiming the node —
    /// `claim_press_focus` (`press_targets.rs`) never sets it, and a press
    /// drops it only by moving the focus (#3750). So:
    ///
    /// - A **mouse-clicked** plain `<button>`/`<a href>` (no `tabindex`
    ///   needed, issue #252): `is_focus_visible` is `false` and nothing is
    ///   registered ⇒ `false`, until a key reaches rinch while it has the
    ///   focus (that rings it, as in Chrome). This is #548's actual repro, and the one case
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

    /// Whether `node_id` currently matches `:focus-visible` as the input
    /// modality and the element decide it
    /// ([`rinch_dom::node::rings_unforced`]; a `focusVisible` option, #3767,
    /// moves the ring only, not where keys go): the ring
    /// [`Node::is_focus_visible`](rinch_dom::node::Node::is_focus_visible)
    /// keyboard and programmatic focus set, which a mouse press claiming
    /// `FocusTarget::Node` never sets, or a focus on an element Chrome rings
    /// on any focus (#3758). Of those, a closed `<select>` and a focusable
    /// element inside editable content are held as a `FocusTarget::Node`
    /// (a text field is an `Input`), and both take keys: a clicked
    /// `<select>` steps through its options on the arrows. See
    /// [`Self::has_focused_key_consumer`].
    fn node_is_focus_visible(&self, node_id: u64) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|doc| rinch_dom::node::rings_unforced(&doc.borrow().tree, node_id))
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

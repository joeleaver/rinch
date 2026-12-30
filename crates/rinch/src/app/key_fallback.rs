//! Keys nothing else claimed: a focused registered widget's first refusal,
//! then the default actions (Tab, caret keys, Enter, characters).

use super::*;

impl RinchApp {
    /// Whether the node that has the keyboard, a focused render surface's
    /// included, is `root` or inside it.
    pub(super) fn key_holder_is_inside(&self, root: &rinch_core::dom::NodeHandle) -> bool {
        let Some(doc) = self
            .doc
            .as_ref()
            .filter(|_| root.doc_key() == self.doc_key())
        else {
            return false;
        };
        let tree = &doc.borrow().tree;
        let mut cur = match self.focus_target {
            FocusTarget::Node(id) => Some(id),
            FocusTarget::Surface(surface) => {
                let surface = surface.to_string();
                tree.nodes
                    .iter()
                    .find(|(_, n)| n.attributes().get("data-render-surface") == Some(&surface))
                    .map(|(id, _)| id)
            }
            _ => None,
        };
        while let Some(id) = cur {
            if id == root.node_id().0 {
                return true;
            }
            cur = tree.get(id).and_then(|n| n.parent);
        }
        false
    }

    /// Offer a press to the keyboard's holder when it answers keys itself: a
    /// focused render surface, or a registered widget
    /// ([`Self::offer_registered_node_key`]). Answers whether it consumed.
    pub(super) fn offer_key_to_holder(
        &mut self,
        key: KeyCode,
        key_str: Option<&String>,
        text: Option<&String>,
        modifiers: Modifiers,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        let (ctrl, shift, alt) = (modifiers.primary(), modifiers.shift, modifiers.alt);
        let FocusTarget::Surface(surface_id) = self.focus_target else {
            return self.offer_registered_node_key(
                key,
                key_str,
                ctrl,
                shift,
                alt,
                modifiers.meta,
                actions,
            );
        };
        let surface_key_data = crate::render_surface::SurfaceKeyData {
            key: key_str.cloned().unwrap_or_default(),
            code: self.code_of(key),
            ctrl,
            shift,
            alt,
            meta: modifiers.meta,
        };
        // KeyDown and text input are always delivered, whatever the key turns
        // out to be claimed by below: `set_event_handler` is the input path,
        // and issue #482's claim does not touch it.
        crate::render_surface::dispatch_surface_event(
            surface_id,
            crate::render_surface::SurfaceEvent::KeyDown(surface_key_data.clone()),
        );
        if let Some(t) = text
            && !t.is_empty()
            && t.chars().all(|c| !c.is_control())
        {
            crate::render_surface::dispatch_surface_event(
                surface_id,
                crate::render_surface::SurfaceEvent::TextInput(t.clone()),
            );
        }
        // Issue #482: a focused surface used to swallow every key, deafening a
        // host's own keybindings and rinch's DevTools and Tab handling the
        // moment a user clicked the canvas. It stops here only for a key the
        // surface's own `set_key_handler` claims (default: none). A claimed
        // key is the surface's, release and all (issue #1784): the app-wide
        // listeners did not hear this press, so its release reaches only one
        // that heard the key go down before (a repeat of a key held into the
        // surface).
        let claimed =
            crate::render_surface::dispatch_surface_key_event(surface_id, &surface_key_data);
        if claimed {
            actions.push(AppAction::RequestRedraw);
        }
        claimed
    }

    /// Self-heal a stale `FocusTarget::Node` claim, then give a focused
    /// registered widget (`register_focus_target`'s `on_key`) first refusal on
    /// the key. Runs ahead of the app-wide key listeners (#1784) and of
    /// [`Self::handle_unclaimed_key_fallback`]. Answers whether it consumed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn offer_registered_node_key(
        &mut self,
        key: KeyCode,
        key_str: Option<&String>,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        // Self-heal a stale Node claim before routing, exactly like the
        // Editor arm's unmount handling in `handle_event`: node ids are
        // recycled slab indices (see `live_focused_input_handler`), so a
        // claim whose node was unmounted must not swallow Enter/Space, anchor
        // Tab, or — worst — activate whatever unrelated node reused the slot.
        if let FocusTarget::Node(id) = self.focus_target
            && !self.node_target_is_live(id)
        {
            self.set_focus_target(FocusTarget::None);
        }

        // A registered custom widget (issue #147) gets first refusal on its
        // own keys, ahead of every global handler below — that is what "owns
        // the keyboard" means. `true` consumes; `false` falls through to
        // DevTools / Tab / Enter-Space activation exactly as
        // before, so registering costs an unregistered node nothing.
        //
        // The `key` string matches the document-level interceptor's spelling
        // (`hook_key_str`), which names every key rinch has a `KeyCode` for
        // regardless of the modifiers held (issue #336). A key nothing names
        // is `"Unidentified"`, as in a browser, so a widget always sees a
        // non-empty key.
        if let FocusTarget::Node(id) = self.focus_target {
            let key_data = events::KeyEventData::new(
                key_str
                    .cloned()
                    .unwrap_or_else(|| "Unidentified".to_string()),
                self.code_of(key),
            )
            .with_modifiers(ctrl, shift, alt, meta);
            if crate::focus_registry::offer_key(self.doc_key(), id, &key_data) {
                actions.push(AppAction::RequestRedraw);
                return true;
            }
        }
        false
    }

    /// The global `KeyDown` fallback — DevTools (F12) /
    /// Tab navigation / clipboard chords / Enter-Space activation / the
    /// catch-all text-input path.
    ///
    /// Shared by two callers of the focus arbiter's match in
    /// [`Self::handle_event`]: `FocusTarget::Input/None/Node`, where it always
    /// ran, and — since issue #482 — `FocusTarget::Surface` once the surface
    /// itself has declined the key (`set_key_handler`, default: declines
    /// everything). A focused `RenderSurface` used to swallow every key
    /// unconditionally; routing an unclaimed one through here instead means a
    /// game canvas with focus still lets DevTools, Tab and the
    /// rest work, exactly as an unfocused canvas always did.
    ///
    /// `focus_target` reads inside this function (the `FocusTarget::Node`
    /// guards) correctly do nothing when called from the `Surface` arm, since
    /// `self.focus_target` is `Surface(_)` there — no caller-specific branching
    /// needed.
    ///
    /// Returns `true` if the caller should return `actions` immediately
    /// (an action already fully answers this key); `false` if the key fell
    /// through everything (including plain text input, already attempted),
    /// in which case the caller's match arm ends normally.
    ///
    /// Each default action below answers whether it did anything, and a key
    /// none of them used sets `key_down_unused` (#3062): Tab with nowhere to
    /// go, a caret key with no field or selection, Enter with no field to
    /// commit or on a focused node with nothing to click, a chord with no field
    /// or selected text to act on, a character with no field.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_unclaimed_key_fallback(
        &mut self,
        key: KeyCode,
        text: Option<&String>,
        shift: bool,
        ctrl: bool,
        alt: bool,
        modifiers: Modifiers,
        repeat: KeyRepeat,
        vp_w: f32,
        vp_h: f32,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        // The registered widget's `on_key` (issue #147) was offered by the
        // caller, ahead of the app-wide key listeners (#1784):
        // `offer_registered_node_key`.

        // F12, the DevTools key, unless the app turned it off (#2689): off,
        // it is not consumed and goes on below like any other key. It is the
        // only app-level shortcut rinch claims for itself, and only in a
        // debug build by default; inspect mode has no key (#3062), it is the
        // DevTools window's Inspect button.
        #[cfg(feature = "windowing")]
        if self.devtools_enabled() && key == KeyCode::F12 {
            actions.push(AppAction::ToggleDevTools);
            return true;
        }

        // The menu key and Shift+F10 (#3342): `contextmenu` at the focused
        // element, or the built-in text menu in a text control.
        if self.keyboard_context_menu(key, modifiers, (vp_w, vp_h), actions) {
            return true;
        }

        // A focused range input takes its arrows, Page Up / Down and Home /
        // End, ahead of keyboard scrolling, as Chrome's default action does
        // (#3714).
        if self.step_focused_range(key) {
            actions.push(AppAction::RequestRedraw);
            return true;
        }

        // Keyboard scrolling (#2977): with no text field holding the keyboard,
        // an arrow, Page Up / Down, Home / End or Space scrolls, as Chrome's
        // default action does, after every handler has had the key. Space on
        // a focused activation target keeps its activation below (a focused
        // box that is not one scrolls, as in Chrome), and a focused
        // `<select>` keeps its keys.
        if !(key == KeyCode::Space && self.focused_node_activates())
            && !self.focused_node_is_select()
            && self.live_focused_input_handler().is_none()
            && self.keyboard_scroll(key, modifiers)
        {
            actions.push(AppAction::RequestRedraw);
            return true;
        }

        let used = match key {
            KeyCode::Tab => self.handle_tab(shift),
            // The caret and delete keys follow the platform's text keymap
            // (issue #951): on macOS Cmd+Left is the line's start and Option
            // the word modifier, not Ctrl. ArrowUp/ArrowDown go the same way
            // below, after Alt+Down has had its chance to open a `<select>`.
            KeyCode::Backspace
            | KeyCode::Delete
            | KeyCode::ArrowLeft
            | KeyCode::ArrowRight
            | KeyCode::Home
            | KeyCode::End => self.handle_text_key(key, modifiers),
            // The clipboard and select-all chords (Cmd on macOS — `ctrl` is
            // `Modifiers::primary`), and undo / redo on a focused
            // `<input>`/`<textarea>` (issue #288), the browser's chords:
            // Ctrl+Z, Ctrl+Shift+Z and, off macOS, Ctrl+Y (on macOS Cmd+Y is
            // Chrome's History, and redo is Cmd+Shift+Z only; #3062, keyed on
            // the app's text keymap so a Linux test can ask for macOS's).
            // None of them with Alt: Windows
            // reports AltGr as Ctrl+Alt, and AltGr+C, +X, +A, +Z type
            // characters on some layouts (Polish `ć`, `ź`, `ą`, `ż`; #934) —
            // the `_` arm below inserts them.
            //
            // A focused field owns them, whether or not there was anything to
            // copy or undo; with none, only copy and select-all can act, on
            // selected read-only text (#3075).
            KeyCode::KeyA if ctrl && !alt => self.handle_select_all(),
            KeyCode::KeyC if ctrl && !alt => self.handle_copy(),
            KeyCode::KeyV if ctrl && !alt => {
                let field = self.live_focused_input_handler().is_some();
                self.handle_paste();
                field
            }
            KeyCode::KeyX if ctrl && !alt => self.handle_cut(),
            KeyCode::KeyZ if ctrl && !alt && shift => self.handle_redo(),
            KeyCode::KeyZ if ctrl && !alt => self.handle_undo(),
            KeyCode::KeyY if ctrl && !alt && self.text_keymap != TextKeymap::MacOs => {
                self.handle_redo()
            }
            // Once per physical press (issue #228): a repeat does nothing, and
            // is used or not as its press was (`note_key_use`).
            KeyCode::Enter | KeyCode::Space
                if !ctrl && matches!(self.focus_target, FocusTarget::Node(_)) =>
            {
                let mut activated = false;
                if let FocusTarget::Node(id) = self.focus_target
                    && self.press_is_fresh(key, repeat)
                {
                    self.node_activation_held = Some(key);
                    activated = self.activate_focused_node(id, vp_w, vp_h);
                    actions.push(AppAction::RequestRedraw);
                }
                activated
            }
            KeyCode::Enter if !ctrl => self.handle_enter(shift),
            // Space with no Node target falls through to the `_` arm below —
            // the one text-input path (pre-#228), so a future change to that
            // gate can't miss Space. Alt+Down on a focused `<select>` opens
            // its popup, the browser's third way in beside Enter and Space
            // (issue #314). Anything else falls through.
            KeyCode::ArrowDown
                if alt
                    && matches!(self.focus_target, FocusTarget::Node(_))
                    && self.focused_node_is_select() =>
            {
                let mut opened = false;
                if let FocusTarget::Node(id) = self.focus_target {
                    opened = self.open_select_popup(id, vp_w, vp_h);
                    actions.push(AppAction::RequestRedraw);
                }
                opened
            }
            // A number input steps its value on ArrowUp / ArrowDown (#3714);
            // a key it does not take moves no caret either.
            KeyCode::ArrowUp | KeyCode::ArrowDown if self.focused_input_is_number() => {
                self.step_focused_number(key == KeyCode::ArrowUp, alt)
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown => self.handle_text_key(key, modifiers),
            _ => {
                // Never with the primary modifier — except AltGr text, which
                // Windows reports as Ctrl+Alt and a backend passes on only
                // when AltGr typed it (#934). Typing needs a text field to
                // type into (`handle_text_input` does nothing without one).
                let field = self.focused_input_state.is_some()
                    || matches!(self.live_focused_input_handler(), Some(Some(_)));
                if (!ctrl
                    || rinch_platform::is_alt_graph_text(
                        rinch_platform::alt_graph_is_ctrl_alt(),
                        modifiers,
                        text.map(String::as_str),
                        None,
                    ))
                    && field
                    && let Some(t) = text
                    && !t.is_empty()
                {
                    self.handle_text_input(t);
                    true
                } else {
                    false
                }
            }
        };
        // The end of rinch's key handling: with nothing done, the shell may
        // give the key back to the platform.
        if !used {
            self.key_down_unused = true;
        }
        false
    }
}

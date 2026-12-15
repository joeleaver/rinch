//! Input to the open text context menu: whether it is still live, where a
//! press lands on it, the pointer and key handling, and running a row.

use super::*;
use rinch_core::dom::NodeId;

impl RinchApp {
    /// Whether the built-in DOM menu is open.
    pub fn is_text_context_menu_open(&self) -> bool {
        self.open_text_menu.is_some()
    }

    /// Whether the open menu's target still holds the keyboard and is still in
    /// the document. Checked at the top of every event: a field removed under
    /// an open menu, or a claim moved by something other than a press, would
    /// otherwise leave a menu whose items act on nothing (the #189/#463 shape
    /// — armed by one event, cleared only by another that may never come).
    pub(crate) fn text_menu_target_is_live(&self) -> bool {
        let Some(open) = &self.open_text_menu else {
            return true;
        };
        if self.focus_target != open.target {
            return false;
        }
        let Some(doc) = &self.doc else {
            return false;
        };
        let d = doc.borrow();
        let in_document = |id: u64| {
            let mut cur = Some(id);
            while let Some(nid) = cur {
                if nid == d.tree.root_id {
                    return true;
                }
                cur = d.tree.get(nid).and_then(|n| n.parent);
            }
            false
        };
        match open.target {
            // A field disabled under the menu closes it: its rows would act
            // on a control that refuses them (#822).
            FocusTarget::Input(id) => {
                d.tree.get(id).is_some_and(Self::is_text_like_field)
                    && in_document(id)
                    && !Self::node_is_disabled_in_tree(&d.tree, id)
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => {
                in_document(id) && crate::editor::editor_for_doc(self.doc_key(), id).is_some()
            }
            _ => false,
        }
    }

    /// Where a press lands relative to the open menu.
    fn text_menu_hit(&self, x: f32, y: f32) -> MenuHit {
        let Some(open) = &self.open_text_menu else {
            return MenuHit::Outside;
        };
        let Some(doc) = &self.doc else {
            return MenuHit::Outside;
        };
        let d = doc.borrow();
        let mut cur = self.shared_hit(&d, x, y);
        // A row is a `data-tcm-item` **inside the panel**: one anywhere else
        // (pasted into a document, an app's own markup) is no row of this menu.
        // It is found by its node among the open rows (the spelling rows
        // shift the edit rows' places, #2862).
        let mut row = None;
        while let Some(nid) = cur {
            let Some(node) = d.tree.get(nid) else { break };
            if row.is_none() && node.attributes().contains_key("data-tcm-item") {
                row = Some(nid);
            }
            if nid == open.panel_id {
                return row
                    .and_then(|r| open.items.iter().position(|i| i.node_id == r))
                    .map_or(MenuHit::InsidePanel, MenuHit::Item);
            }
            cur = node.parent;
        }
        MenuHit::Outside
    }

    /// What an open **runtime popup** — this menu, or the native `<select>`
    /// popup — does with the events that are neither a pointer event nor a
    /// key (issue #822). The rule, decided once for both: a popup owns the
    /// input while it is open, as a native popup menu does, and closes when
    /// the window changes under it.
    ///
    /// - **A resize closes it** (Chrome closes its menus and its `<select>`
    ///   popup on a bounds change): its panel was placed against the old
    ///   window, and would otherwise hang off the new edge until closed. The
    ///   `<select>` hands the keyboard back to its control, as Escape does.
    /// - **An OS file drag closes it**, and goes on to the page: the user is
    ///   doing something else now, and dropping their file silently would be
    ///   worse than a closed menu.
    /// - **Composition is the menu's while it is open**: the input method is
    ///   off ([`Self::ime_state`]), and a preedit or commit that was already
    ///   on its way is swallowed, as every plain key is. `Enabled`/`Disabled`
    ///   and surrounding-text edits pass, so the field's composition state is
    ///   still cleared.
    ///
    /// Returns `true` when the event is consumed.
    pub(crate) fn runtime_popup_intercept(
        &mut self,
        event: &PlatformEvent,
        vp_w: f32,
        vp_h: f32,
        actions: &mut Vec<AppAction>,
    ) -> bool {
        let menu = self.open_text_menu.is_some();
        let select = self.is_select_open();
        if !menu && !select {
            return false;
        }
        match event {
            PlatformEvent::Resized { .. }
            | PlatformEvent::FileHoverEnter { .. }
            | PlatformEvent::FileDropped { .. } => {
                self.close_text_context_menu();
                if select {
                    self.close_select_popup_returning_focus();
                }
                self.resolve_and_repaint(vp_w, vp_h);
                actions.push(AppAction::RequestRedraw);
                false
            }
            PlatformEvent::Ime(ImeEvent::Preedit { .. } | ImeEvent::Commit(_)) => menu,
            _ => false,
        }
    }

    /// Pointer events while the menu is open, ahead of every other pointer
    /// arm: a press on an enabled item runs it, a press anywhere else closes
    /// the menu **without acting** and is swallowed — the page under a menu
    /// sees neither the press nor the pointer, as under a native menu. `None`
    /// for an event that is not a pointer event, or when no menu is open.
    pub(crate) fn text_menu_intercept_pointer(
        &mut self,
        event: &PlatformEvent,
        vp_w: f32,
        vp_h: f32,
    ) -> Option<Vec<AppAction>> {
        self.open_text_menu.as_ref()?;
        match *event {
            // A **secondary** press outside closes this menu and goes on, so
            // it opens the context menu of whatever it landed on — this one
            // again at the new point on a field — as GTK and Chrome do (#822).
            // Other presses outside are swallowed.
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Right,
            } if matches!(self.text_menu_hit(x, y), MenuHit::Outside) => {
                self.close_text_context_menu();
                self.resolve_and_repaint(vp_w, vp_h);
                None
            }
            PlatformEvent::MouseDown { x, y, .. } => {
                match self.text_menu_hit(x, y) {
                    MenuHit::Item(idx) => self.run_text_menu_item(idx),
                    MenuHit::InsidePanel => {}
                    MenuHit::Outside => self.close_text_context_menu(),
                }
                self.resolve_and_repaint(vp_w, vp_h);
                Some(vec![AppAction::RequestRedraw])
            }
            // The release of the press that opened the menu arrives here, and
            // must not close it; items run on the press.
            PlatformEvent::MouseUp { .. } => Some(Vec::new()),
            PlatformEvent::MouseMove { x, y } => {
                // A disabled row is not highlighted by hover, as in a native
                // menu; an enabled one is.
                let hovered = match self.text_menu_hit(x, y) {
                    MenuHit::Item(idx)
                        if self
                            .open_text_menu
                            .as_ref()
                            .is_some_and(|m| m.items.get(idx).is_some_and(|r| r.enabled)) =>
                    {
                        Some(idx)
                    }
                    _ => None,
                };
                let mut actions = vec![AppAction::SetCursor(rinch_platform::CursorStyle::Default)];
                if let Some(idx) = hovered
                    && self.set_text_menu_highlight(Some(idx))
                {
                    self.resolve_and_repaint(vp_w, vp_h);
                    actions.push(AppAction::RequestRedraw);
                }
                Some(actions)
            }
            // The menu is anchored to the field; scrolling would move the
            // field out from under it. Close, and let nothing else scroll.
            PlatformEvent::MouseWheel { .. } => {
                self.close_text_context_menu();
                self.resolve_and_repaint(vp_w, vp_h);
                Some(vec![AppAction::RequestRedraw])
            }
            _ => None,
        }
    }

    /// Keys while the menu is open. Every key is consumed, as by the `<select>`
    /// popup: Up/Down/Home/End move the highlight over the enabled items,
    /// Enter/Space run it, Escape closes it. Asked ahead of the app's key hooks
    /// (#3062), as a native menu takes the keyboard before the page; the
    /// menu's dismiss entry answers a `dispatch_dismiss` from app code.
    pub(crate) fn handle_text_menu_key(&mut self, key: KeyCode, vp_w: f32, vp_h: f32) -> bool {
        let Some(open) = self.open_text_menu.as_ref() else {
            return false;
        };
        let count = open.items.len();
        let enabled = |i: usize| open.items.get(i).is_some_and(|r| r.enabled);
        let next = |from: Option<usize>, dir: isize| -> Option<usize> {
            let mut i = from.map_or(if dir > 0 { -1 } else { count as isize }, |i| i as isize);
            for _ in 0..count {
                i = (i + dir).rem_euclid(count as isize);
                if enabled(i as usize) {
                    return Some(i as usize);
                }
            }
            None
        };
        let highlighted = open.highlighted;
        match key {
            KeyCode::ArrowDown => {
                let target = next(highlighted, 1);
                self.set_text_menu_highlight(target);
            }
            KeyCode::ArrowUp => {
                let target = next(highlighted, -1);
                self.set_text_menu_highlight(target);
            }
            KeyCode::Home => {
                let target = next(None, 1);
                self.set_text_menu_highlight(target);
            }
            KeyCode::End => {
                let target = next(None, -1);
                self.set_text_menu_highlight(target);
            }
            KeyCode::Enter | KeyCode::Space => {
                if let Some(idx) = highlighted {
                    self.run_text_menu_item(idx);
                }
            }
            KeyCode::Escape => self.close_text_context_menu(),
            _ => {}
        }
        self.resolve_and_repaint(vp_w, vp_h);
        true
    }

    /// Run item `idx` if it is enabled: close the menu first, then perform the
    /// action on the target, which still holds the keyboard.
    pub(super) fn run_text_menu_item(&mut self, idx: usize) {
        let Some(open) = self.open_text_menu.as_ref() else {
            return;
        };
        let Some(row) = open.items.get(idx) else {
            return;
        };
        if !row.enabled {
            return;
        }
        let action = row.action;
        self.close_text_context_menu();
        self.perform_text_edit(action);
    }

    /// Move the highlight; returns whether it moved.
    pub(super) fn set_text_menu_highlight(&mut self, index: Option<usize>) -> bool {
        let Some(open) = self.open_text_menu.as_mut() else {
            return false;
        };
        if index == open.highlighted {
            return false;
        }
        let prev = open
            .highlighted
            .and_then(|i| open.items.get(i))
            .map(|r| r.node_id);
        let next = index.and_then(|i| open.items.get(i)).map(|r| r.node_id);
        open.highlighted = index;
        if let Some(doc) = self.doc.clone() {
            let mut d = doc.borrow_mut();
            if let Some(p) = prev {
                d.remove_attribute(NodeId(p), "data-highlighted");
            }
            if let Some(n) = next {
                d.set_attribute(NodeId(n), "data-highlighted", "");
            }
        }
        self.scene_dirty = true;
        true
    }
}

/// Where a press lands relative to the open menu.
enum MenuHit {
    Item(usize),
    InsidePanel,
    Outside,
}

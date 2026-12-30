//! The text context menu's DOM panel: built once per app and kept, opened at
//! a point with the rows' states at that moment, and hidden again on close.
//! What the panel is made of is `crate::text_menu`, shared with rinch-web.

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
            self.text_menu_panel = {
                let mut d = doc.borrow_mut();
                let body = d.body();
                Some(TextMenuPanel::build(
                    &mut *d,
                    body,
                    cfg!(target_os = "macos"),
                ))
            };
        }
        // The spelling rows first (#2862), when the selection is a
        // misspelled word; hidden again when it is not.
        let spell_request = state
            .spelling
            .as_ref()
            .and_then(|_| self.text_spell.as_ref().map(|t| t.request));
        let p = self.text_menu_panel.as_mut().expect("built above");
        let panel_id = p.panel_id;
        let panel = NodeId(panel_id);
        let items = p.show(
            &mut *doc.borrow_mut(),
            (x, y),
            |action| state.allows(action),
            state.spelling.as_ref(),
        );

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
            let (left, top) = keep_inside((x, y), (w, h), (vp_w, vp_h));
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
}

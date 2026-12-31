//! `NodeHandle`: Focus and selection: focus requests, text selection and caret queries.

use crate::dom::*;

impl NodeHandle {
    /// Let go of any keyboard focus inside this subtree before a caller that
    /// holds the document itself takes it out ([`release_focus_within`]): the
    /// web's `RootHandle::unmount`. Every `NodeHandle` verb that removes or
    /// moves a node does this itself.
    #[doc(hidden)]
    pub fn release_focus_before_detach(&self) {
        if let Some(doc) = self.doc.upgrade() {
            release_focus_within(&doc, self.node_id, false, |_| true);
        }
    }

    /// Focus this element programmatically.
    ///
    /// This sets the element as the currently focused element, allowing it to
    /// receive keyboard input. For input/textarea elements, this enables text input.
    pub fn focus(&self) {
        self.focus_op(|doc, id| doc.focus_element(id));
    }

    /// [`focus`](Self::focus) with options: HTML's `el.focus(options)`
    /// (#3767). `FocusOptions::new().focus_visible(false)` focuses a text
    /// field without its `:focus-visible` ring; `focus_visible(true)` rings
    /// an element a click would leave unringed. See [`FocusOptions`] for the
    /// rules, measured in Chrome. With no options set it is exactly
    /// [`focus`](Self::focus).
    pub fn focus_with(&self, options: FocusOptions) {
        self.focus_op(|doc, id| doc.focus_element_with(id, options));
    }

    /// Run a focus-moving backend call, then whatever it left to run once the
    /// document is no longer borrowed ([`DomFocus::take_after_borrow`]).
    ///
    /// A browser runs its focus listeners synchronously inside `focus()`, and
    /// those listeners touch the document; run under the borrow, they panic.
    fn focus_op(&self, op: impl FnOnce(&mut dyn DomDocument, NodeId)) {
        let Some(doc) = self.accessed_doc() else {
            return;
        };
        let after = {
            let mut doc = doc.borrow_mut();
            op(&mut *doc, self.node_id);
            doc.take_after_borrow()
        };
        if let Some(after) = after {
            after();
        }
    }

    /// Select a `[start, end)` range of this text control's text, in
    /// **UTF-16 code units** — matching the DOM's
    /// `HTMLInputElement.setSelectionRange(start, end, direction)` exactly
    /// (issue #552), so one offset pair means the same thing whether this
    /// handle's document is the desktop backend or `rinch-web`.
    ///
    /// Applied now if this node already holds the keyboard; otherwise stashed
    /// for the next time it gains it — a `setSelectionRange()` call on an
    /// unfocused control works the same way in a browser. A no-op before this
    /// handle is mounted, like [`focus`](Self::focus).
    ///
    /// ```ignore
    /// // A rename box that opens with its text selected, so the first
    /// // keystroke replaces it rather than appending to it:
    /// input.focus();
    /// input.set_selection_range(0, name.encode_utf16().count(), SelectionDirection::Forward);
    /// ```
    ///
    /// See [`DomFocus::set_selection_range`] for the backend contract.
    pub fn set_selection_range(&self, start: usize, end: usize, direction: SelectionDirection) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut()
                .set_selection_range(self.node_id, start, end, direction);
        }
    }

    /// This text control's selection, `(start, end, direction)` in **UTF-16
    /// code units** with `start <= end` — the DOM's `selectionStart` /
    /// `selectionEnd` / `selectionDirection` (issue #1678), and the read half
    /// of [`set_selection_range`](Self::set_selection_range): what it sets is
    /// what this reads back, on both backends, before the control is focused
    /// as well as after.
    ///
    /// `None` for a node that is not an `<input>`/`<textarea>`, or before this
    /// handle is mounted. See [`DomFocus::text_selection_range`].
    pub fn selection_range(&self) -> Option<(usize, usize, SelectionDirection)> {
        let doc = self.accessed_doc()?;
        doc.borrow().text_selection_range(self.node_id)
    }

    /// Where this text control's caret is drawn: a rect of width 0 at the
    /// selection's head, in logical window px on desktop and client px on the
    /// web — the space `EditorHandle::caret_rect` answers in (issue #1678).
    /// What a popup anchored at the caret (a `[[` link picker, an `@` list)
    /// is placed from.
    ///
    /// Ask after layout — from an effect, a timer, or a key handler for a
    /// caret that the key did not move — since the desktop answer is the
    /// layout the field was last painted with. See
    /// [`DomFocus::text_caret_rect`].
    pub fn caret_rect(&self) -> Option<crate::reactive::ElementBounds> {
        let doc = self.accessed_doc()?;
        doc.borrow_mut().text_caret_rect(self.node_id, None)
    }

    /// [`caret_rect`](Self::caret_rect) for a caret at UTF-16 offset `offset`
    /// of the control's value rather than at the selection's head — the start
    /// of a `[[` trigger, say, so the popup does not follow the caret as the
    /// query is typed. An offset past the value is clamped to its end.
    pub fn caret_rect_at(&self, offset: usize) -> Option<crate::reactive::ElementBounds> {
        let doc = self.accessed_doc()?;
        doc.borrow_mut().text_caret_rect(self.node_id, Some(offset))
    }

    /// Select this text control's **entire** text — the DOM's
    /// `HTMLInputElement.select()` (issue #552). Equivalent to
    /// `set_selection_range(0, <the control's UTF-16 length>,
    /// SelectionDirection::Forward)`, and subject to the same "applied now or
    /// stashed for the next focus" rule.
    ///
    /// See [`DomFocus::select_text`] for the backend contract.
    pub fn select(&self) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().select_text(self.node_id);
        }
    }

    /// The element currently holding keyboard focus **in this node's document**
    /// (issue #695).
    ///
    /// A document-level question reached through a node handle, because a
    /// [`RenderScope`] is not available inside the effect that needs to ask it —
    /// the same shape as [`set_scroll_locked`](Self::set_scroll_locked), which
    /// is a document-level action spelled on the node it acts *for*.
    ///
    /// `None` means *unknown or outside this document*, not *nothing is
    /// focused*: on the web an element rinch did not create (and so carries no
    /// `__nid`) cannot be named here. See [`DomFocus::active_element`].
    pub fn active_element(&self) -> Option<NodeHandle> {
        let doc = self.accessed_doc()?;
        let id = doc.borrow().active_element()?;
        Some(NodeHandle::new(id, self.doc.clone()))
    }

    /// The element last pressed in this node's document, while nothing has the
    /// focus because that press was on nothing focusable (#3996). See
    /// [`DomFocus::unfocused_press`].
    pub fn unfocused_press(&self) -> Option<NodeHandle> {
        let doc = self.accessed_doc()?;
        let id = doc.borrow().unfocused_press()?;
        Some(NodeHandle::new(id, self.doc.clone()))
    }

    /// Who has the keyboard that this node's document hears: the
    /// [`active_element`](Self::active_element), a focused render surface's
    /// element, or, on a page with several rinch roots, a node of **another
    /// root** (its [`doc_key`](Self::doc_key) differs from this node's). For a
    /// popup that takes keys wherever the focus is, to tell a holder inside it
    /// from one over it or elsewhere (#3090).
    ///
    /// `None` as for `active_element`: nobody, or an element rinch did not
    /// create ([`foreign_text_field_focused`](Self::foreign_text_field_focused)
    /// tells a text field among those). Runs no pending effects.
    pub fn keyboard_holder(&self) -> Option<NodeHandle> {
        self.doc.upgrade()?.borrow().keyboard_holder(self)
    }

    /// Whether the keyboard is with a text field that rinch did not make, so
    /// [`keyboard_holder`](Self::keyboard_holder) is `None`: an `<input>` of
    /// the page around a web root. Always `false` on desktop. See
    /// [`DomFocus::foreign_text_field_focused`]. Runs no pending effects.
    pub fn foreign_text_field_focused(&self) -> bool {
        self.doc
            .upgrade()
            .is_some_and(|doc| doc.borrow().foreign_text_field_focused())
    }

    /// The node `id` of this node's document.
    ///
    /// `id` must be one of this document's own: ids are only unique within a
    /// document, so another document's names an unrelated node here, or none,
    /// and nothing checks it.
    pub fn in_same_document(&self, id: NodeId) -> NodeHandle {
        NodeHandle::new(id, self.doc.clone())
    }

    /// Whether this node is on screen as far as CSS is concerned — connected,
    /// no `display: none` on it or an ancestor, and not `visibility: hidden` /
    /// `collapse`. See [`DomFocus::is_rendered`]; `false` once the document
    /// is gone.
    pub fn is_rendered(&self) -> bool {
        match self.accessed_doc() {
            Some(doc) => doc.borrow().is_rendered(self.node_id),
            None => false,
        }
    }

    /// Move keyboard focus into this subtree the way a browser's `showModal()`
    /// does (issue #695): the `autofocus` descendant if there is one, else —
    /// under [`FocusIntoPolicy::FirstFocusable`] — the first focusable one.
    ///
    /// See [`DomFocus::focus_into`], including why desktop applies it after
    /// the next layout rather than immediately.
    pub fn focus_into(&self, policy: FocusIntoPolicy) {
        self.focus_op(|doc, id| doc.focus_into(id, policy));
    }

    /// Give the keyboard back now that this overlay has closed, or let it go
    /// (issue #695) — with **this node as the closing overlay's root**.
    ///
    /// The backend decides which, because neither answer is knowable at the
    /// moment an effect calls this: see [`DomFocus::restore_focus`] for the
    /// three questions and why a `blur()` verb would not have been enough.
    pub fn restore_focus(&self, opener: Option<&NodeHandle>) {
        let opener = opener.map(|o| o.node_id);
        self.focus_op(|doc, id| doc.restore_focus(opener, id));
    }

    /// Lock or unlock document-level scrolling, with **this node as the locking
    /// overlay's root** (issue #474).
    ///
    /// A `Modal`/`Drawer` with `lock_scroll` calls this on its own root when it
    /// opens and again when it closes or unmounts. The node matters: desktop
    /// keeps this subtree scrollable while rejecting a gesture anywhere else, so
    /// the dialog's own `overflow: auto` body still works. See
    /// [`DomScroll::set_scroll_locked`] for what each backend does and why the
    /// count is the backend's job.
    ///
    /// Every lock must be paired with an unlock. Do **not** reach for
    /// [`RenderScope::body_handle`](crate::dom::RenderScope::body_handle) instead:
    /// on the web that is `<div id="rinch-body">`, not the page.
    pub fn set_scroll_locked(&self, locked: bool) {
        if let Some(doc) = self.accessed_doc() {
            doc.borrow_mut().set_scroll_locked(locked, self.node_id);
        }
    }
}

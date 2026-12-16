//! The caret, drop-caret and IME composition overlays, and how an overlay is
//! placed in container space.

use super::*;

impl RinchDomEditorView {
    /// Show the drop caret at `at` — a model position and the side of a soft
    /// wrap to draw it on — or hide it (`None`). It is the caret bar drawn at
    /// that position (the geometry the caret overlay uses), in its own
    /// element (`data-pm-drop-caret`): the selection, the caret and the
    /// caret's blink are untouched. A position with no geometry yet (a block
    /// edited since the last layout) hides it.
    ///
    /// Answers whether anything was written, which the caller turns into a
    /// layout and a repaint; it does not set [`Self::overlay_dirty`], which
    /// the caret pass reads as "the caret moved".
    pub(crate) fn show_drop_caret(&mut self, doc: &Node, at: Option<(Pos, CaretAffinity)>) -> bool {
        let geometry = at.and_then(|(pos, affinity)| {
            let pos = Pos(pos.0.min(doc.content_size()));
            let host = self.doc.upgrade()?;
            let d = host.try_borrow().ok()?;
            let (block, byte) = self.caret_target(doc, pos)?;
            self.caret_geometry(
                &*d,
                doc,
                pos,
                block.node_id().0,
                byte,
                affinity,
                None,
                false,
            )
        });
        let Some((x, y, height)) = geometry else {
            if self.last_drop_caret.take().is_none() {
                return false;
            }
            if let Some(bar) = &self.drop_caret {
                bar.set_style("visibility", "hidden");
            }
            return true;
        };
        let key = (x.round() as i32, y.round() as i32, height.round() as i32);
        if self.last_drop_caret == Some(key) {
            return false;
        }
        self.last_drop_caret = Some(key);
        if self.drop_caret.is_none() {
            let Some(bar) = create_element(&self.doc, "div") else {
                return false;
            };
            bar.set_attribute("data-pm-drop-caret", "true");
            bar.set_attribute("aria-hidden", "true");
            bar.set_styles(&[
                ("position", "absolute"),
                // Placed by `transform`, as the caret is (`overlay_translate`).
                ("left", "0"),
                ("top", "0"),
                // The width a caret query keeps inside its block (#1041).
                ("width", &format!("{}px", rinch_core::dom::CARET_WIDTH)),
                // The caret's colour (#2210), as Chrome draws the drop point
                // with an ordinary caret.
                ("background-color", DROP_CARET_COLOR),
                ("pointer-events", "none"),
                ("z-index", "1"),
            ]);
            self.root.dom.append_child(&bar);
            self.drop_caret = Some(bar);
        }
        if let Some(bar) = &self.drop_caret {
            let transform = overlay_translate(x, y);
            let h = format!("{}px", overlay_size(x, y, 0.0, height).1);
            bar.set_styles(&[
                ("transform", &transform),
                ("height", &h),
                ("visibility", "visible"),
            ]);
        }
        true
    }

    /// Caret geometry for an *empty* textblock (which has no Parley layout, so
    /// [`DomLayout::query_caret_position`](rinch_core::dom::DomLayout::query_caret_position) returns `None`): the block's content
    /// origin in container space ([`DomLayout::content_box_inset`](rinch_core::dom::DomLayout::content_box_inset)), one
    /// line ([`DomLayout::line_box_height`](rinch_core::dom::DomLayout::line_box_height)) tall. `None` if the block at `pos` is *not* actually empty (a non-empty
    /// block that merely failed to measure — leave the caret hidden rather than
    /// misplace it) or has no host box yet.
    ///
    /// A box that is 0 wide **and** 0 tall has not been laid out: the empty
    /// paragraph Enter just made is a fresh element whose box is the default
    /// until the next layout, and its "origin" is the top of the editor. A
    /// caret placed there was the scroll anchor the input path's caret pass
    /// fulfils the caret scroll with, so Enter at the end of a paragraph in a
    /// scrolled pane jumped the pane to the editor's top (desktop). `None`
    /// keeps the scroll owed until a pass after the layout has the real box,
    /// as for a textblock whose text was edited since the last layout.
    pub(super) fn empty_block_caret(
        &self,
        d: &dyn DomDocument,
        doc: &Node,
        pos: Pos,
        block_id: u64,
    ) -> Option<(f32, f32, f32)> {
        let r = doc.resolve(pos).ok()?;
        if r.parent().content().size() != 0 {
            return None;
        }
        let (_, _, bw, bh) = d.query_node_layout(block_id)?;
        if bw == 0.0 && bh == 0.0 {
            return None;
        }
        let (ox, oy) = self.block_offset_in_container(d, block_id);
        // Its content box, not its border box: an empty code block is padded,
        // and its caret goes where its text would start (#1667).
        let (l, t, _, b) = d.content_box_inset(block_id);
        // One line box tall: the block's line height, else its content height
        // (its box need not be one line plus its padding: desktop sizes
        // `min-height: 1lh` as a border box, #1278); clamp to a sane range and
        // fall back to a default when it has collapsed to zero.
        let ch = d.line_box_height(block_id).unwrap_or(bh - t - b);
        let h = if (4.0..=80.0).contains(&ch) { ch } else { 18.0 };
        Some((ox + l, oy + t, h))
    }

    /// Take and clear the "an overlay moved" flag. The runtime re-resolves layout
    /// and schedules a repaint when set, so the caret / selection / node-outline
    /// overlays are drawn at their new boxes (see [`Self::overlay_dirty`]).
    pub(crate) fn take_overlay_dirty(&mut self) -> bool {
        std::mem::take(&mut self.overlay_dirty)
    }

    /// The host element a [`ViewRequest::ScrollSelectionIntoView`] should bring into
    /// view: the overlay the *current* selection is drawn with. (Unrelated to
    /// [`SelectionAnchor`](crate::SelectionAnchor), which captures a *position* for
    /// a later async edit.) Which element to scroll to is the view's knowledge, not
    /// the runtime's — the runtime only calls
    /// [`NodeHandle::scroll_into_view`] on whatever comes back (see
    /// [`EditorHandle::update_caret`](crate::EditorHandle::update_caret)).
    ///
    /// - collapsed cursor → the caret bar,
    /// - [`Selection::Node`] → the node outline,
    /// - [`Selection::Cell`] → the wash rectangle over the *head* cell.
    ///
    /// `None` when nothing is drawn (no overlay yet, or the selection has no
    /// geometry). The overlays are container children positioned in container
    /// space, so scrolling one is scrolling the selection.
    ///
    /// [`Selection::Node`]: rinch_editor_core::Selection::Node
    /// [`Selection::Cell`]: rinch_editor_core::Selection::Cell
    pub(crate) fn scroll_anchor(&self) -> Option<&NodeHandle> {
        if self.last_caret.is_some() {
            return self.caret.as_ref();
        }
        if self.last_node_outline.is_some() {
            return self.node_outline.as_ref();
        }
        let idx = self.cell_anchor_rect?;
        self.selection_rects.get(idx)
    }

    /// Position the caret overlay at `(x, y)` in **container space** with `height`.
    /// The caret is a child of the container (created lazily), so it never disrupts
    /// a textblock's inline layout.
    ///
    /// Returns whether the caret actually **moved** (i.e. the geometry key changed
    /// and the writes below ran), which [`EditorView::update_caret`] reports as a
    /// `ScrollSelectionIntoView` hint. It is also what keeps a repeat pass from
    /// re-dirtying the tree.
    pub(super) fn position_caret(&mut self, x: f32, y: f32, height: f32) -> bool {
        let key = (x.round() as i32, y.round() as i32, height.round() as i32);
        // Nothing changed since last frame — skip the writes so the caret doesn't
        // re-dirty itself and spin the repaint loop.
        if self.last_caret == Some(key) {
            return false;
        }
        self.overlay_dirty = true;
        self.last_caret = Some(key);
        // The caret moved (edit/cursor move) — restart the blink phase so the
        // caret is solid immediately after the interaction. Scope the reset to
        // the *focused* (blink-target) editor: with several editors mounted,
        // `update_all_carets` sweeps every one, and a programmatic caret move in
        // an unfocused editor must not stomp the focused editor's phase. The
        // clock is per document (#1149), so another document's caret is never
        // reached from here. (A focus change resets the phase separately, in
        // `caret_blink_tick`.)
        if crate::blink::target(self.doc_key()) == Some(self.container_id()) {
            crate::blink::reset(self.doc_key());
        }
        // The `visibility: visible` written below always puts this caret in the
        // "shown" phase, so a moved caret is never left mid-blink (hidden).
        self.blink_shown = Some(true);
        if self.caret.is_none() {
            let Some(caret) = create_element(&self.doc, "div") else {
                return false;
            };
            caret.set_attribute("data-pm-caret", "true");
            caret.set_styles(&[
                ("position", "absolute"),
                // Anchored at the container's padding-box origin and moved by
                // `transform` (`overlay_translate`): see there for why.
                ("left", "0"),
                ("top", "0"),
                // The width a caret query keeps inside its block (#1041).
                ("width", &format!("{}px", rinch_core::dom::CARET_WIDTH)),
                // The text colour unless the app names one (#2210), as
                // Chrome's `caret-color: auto`.
                ("background-color", CARET_COLOR),
                ("pointer-events", "none"),
                // In front of the in-flow text and the selection highlight.
                ("z-index", "1"),
            ]);
            self.root.dom.append_child(&caret);
            self.caret = Some(caret);
        }
        if let Some(caret) = &self.caret {
            let transform = overlay_translate(x, y);
            let h = format!("{}px", overlay_size(x, y, 0.0, height).1);
            caret.set_styles(&[
                ("transform", &transform),
                ("height", &h),
                ("visibility", "visible"),
            ]);
        }
        true
    }

    /// Hide all overlays — the caret and the selection highlight. Used when the
    /// editor loses focus, so a blurred editor shows neither (the runtime's
    /// focus-aware caret pass calls this for every non-focused editor).
    pub(crate) fn hide_overlays(&mut self) {
        self.hide_caret();
        self.clear_selection_rects();
        self.clear_node_selection();
        self.hide_preedit();
    }

    /// Hide the caret (no collapsed cursor in a textblock).
    pub(super) fn hide_caret(&mut self) {
        if self.last_caret.is_none() {
            return;
        }
        self.overlay_dirty = true;
        self.last_caret = None;
        self.blink_shown = None;
        // `visibility`, not `display`: see `set_caret_blink_visible`.
        if let Some(caret) = &self.caret {
            caret.set_style("visibility", "hidden");
        }
    }

    /// Apply a blink phase to the caret: show it (`visible == true`) or hide it.
    /// Returns `None` when there is no active caret to blink (no collapsed cursor),
    /// `Some(true)` when the caret's `visibility` actually toggled (the caller should
    /// repaint), and `Some(false)` when the phase was already applied (no write —
    /// so a blink tick that doesn't change the phase never re-dirties the tree).
    ///
    /// Toggles only `visibility`; the caret's *position* is owned by
    /// [`Self::position_caret`], which always leaves it in the shown phase.
    ///
    /// The caret and the node outline are hidden with
    /// `visibility`, never `display`. On the desktop a `display` change is a
    /// structural change to rinch-dom: it sets `ifc_dirty`, which drops every
    /// cached text measure and reshapes every inline formatting context in the
    /// window, and a caret hidden and shown within one update runs that twice.
    /// Measured in an app window with a 9,500-word document: 300-400 ms per pass,
    /// two passes per keystroke; a blink tick made the same change. `visibility`
    /// is paint-only. (The
    /// IME composition span still uses `display`: it is toggled once per
    /// composition rather than per keystroke, and a `visibility: hidden` span
    /// would keep its inline box in the line; #874.)
    pub(crate) fn set_caret_blink_visible(&mut self, visible: bool) -> Option<bool> {
        // No collapsed-cursor caret present → nothing to blink.
        self.last_caret?;
        if self.blink_shown == Some(visible) {
            return Some(false);
        }
        self.blink_shown = Some(visible);
        if let Some(caret) = &self.caret {
            caret.set_style("visibility", if visible { "visible" } else { "hidden" });
        }
        Some(true)
    }

    // ── IME composition (preedit) overlay ────────────────────────────────────

    /// Set the IME composition (preedit) string, shown as a transient overlay at
    /// the caret on the next [`EditorView::update_caret`] pass. The composition is
    /// **never** part of the document (design A5) — it is discarded on commit or
    /// clear. An empty `text` clears it.
    pub(crate) fn set_preedit(&mut self, text: &str) {
        self.preedit = if text.is_empty() {
            None
        } else {
            Some(text.to_string())
        };
    }

    /// Position the IME composition overlay at `(x, y)` in container space — a span
    /// carrying the composing `text`, underlined, with an opaque background so it
    /// reads cleanly over any in-flow text it overlaps (the composition is an
    /// overlay, not part of the document). `height` is the caret line height, used
    /// to size the overlay box. Reuses one span (created lazily) and skips the
    /// writes when the composition and caret are unchanged (mirrors
    /// [`Self::position_caret`]).
    pub(super) fn position_preedit(
        &mut self,
        x: f32,
        y: f32,
        height: f32,
        text: &str,
        font: Option<&NodeFont>,
    ) {
        let key = (x.round() as i32, y.round() as i32, text.to_string());
        if self.last_preedit.as_ref() == Some(&key) {
            return;
        }
        self.overlay_dirty = true;
        self.last_preedit = Some(key);
        if self.preedit_node.is_none() {
            let Some(span) = create_element(&self.doc, "span") else {
                return;
            };
            span.set_attribute("data-pm-preedit", "true");
            span.set_styles(&[
                ("position", "absolute"),
                // Preserve composition spacing; size to the content.
                ("white-space", "pre"),
                // Opaque so the composition reads cleanly over any text
                // underneath: the editor's own background (#2210), so a dark
                // editor's composition is not a white box.
                ("background-color", PREEDIT_BG),
                // Underline marks it as an in-progress composition, in the
                // text colour as Chrome draws it (#2210).
                ("border-bottom", PREEDIT_UNDERLINE),
                ("pointer-events", "none"),
                // Above the in-flow text, the selection highlight, and the caret.
                ("z-index", "2"),
            ]);
            let Some(t) = create_text(&self.doc, text) else {
                return;
            };
            span.append_child(&t);
            self.root.dom.append_child(&span);
            self.preedit_text = Some(t);
            self.preedit_node = Some(span);
        }
        if let Some(t) = &self.preedit_text {
            t.set_text(text);
        }
        if let Some(span) = &self.preedit_node {
            let left = format!("{x}px");
            let top = format!("{y}px");
            let lh = format!("{height}px");
            span.set_styles(&[
                ("left", &left),
                ("top", &top),
                ("height", &lh),
                ("line-height", &lh),
                ("display", "inline-block"),
            ]);
            // Match the composing block's font so the preedit reads as the text being
            // typed (a heading composes large, body text composes at body size) rather
            // than the container's default. Backends without computed-style access
            // return `None` and the overlay keeps its inherited font.
            if let Some(f) = font {
                span.set_styles(&[
                    ("font-family", &f.family),
                    ("font-size", &f.size),
                    ("font-weight", &f.weight),
                    ("font-style", &f.style),
                ]);
            }
        }
    }

    /// Hide the IME composition overlay (composition committed or cleared).
    pub(super) fn hide_preedit(&mut self) {
        if self.last_preedit.is_none() {
            return;
        }
        self.overlay_dirty = true;
        self.last_preedit = None;
        if let Some(span) = &self.preedit_node {
            span.set_style("display", "none");
        }
    }
}

/// The `transform` that places an overlay (caret, selection rect, node
/// outline) at `(x, y)` in container space. Each overlay is `position:
/// absolute` at `left: 0; top: 0` — the container's padding-box origin — and
/// is moved by this translation alone (#906).
///
/// A `transform` is paint-only. `left`/`top` are Taffy insets, so moving an
/// overlay through them was a Taffy style change, and on the desktop every
/// caret move — each arrow key, and the post-layout caret pass after each
/// keystroke — ran a root Taffy compute over the whole document. The
/// transform reaches no layout on either backend; the desktop damage still
/// names the old rect and the new one (`Node::painted` records the transform
/// the box was last painted with), `scroll_into_view` measures the painted
/// box (`painted_border_box`) and a browser's `scrollIntoView` the
/// transformed one, and every overlay already forms a stacking context of its
/// own (`position: absolute` with a `z-index`), so the transform changes
/// nothing about how it stacks or which clip it is under.
///
/// Rounded to whole pixels, because the desktop rounds a laid-out box but not
/// a transform, and a 2px caret translated by a fraction is drawn across
/// three columns, lighter. This lands **within a pixel** of where Taffy laid
/// the old insets out, not exactly on it: Taffy rounds a box's *absolute*
/// edges, and this rounds *container-relative* ones, so the two part only
/// where the container itself sits at a fractional offset. It is shared, so
/// the browser's caret is snapped to whole CSS px too, where a fractional
/// `left` used to place it exactly (up to half a CSS px off the text).
pub(super) fn overlay_translate(x: f32, y: f32) -> String {
    format!("translate({}px, {}px)", x.round(), y.round())
}

/// The size an overlay at `(x, y)` sized `w` x `h` covers, in whole pixels:
/// the distance between its rounded edges, after the rule Taffy applied to
/// the old `left`/`top` plus `width`/`height` — it rounds a box's two edges,
/// not its size, so a caret at y = 10.6 with height 20.8 covered rows 11..31,
/// 20 rows and not `round(20.8)` = 21. The edges here are container-relative
/// where Taffy's were absolute, so the result is within a pixel of the old
/// size rather than equal to it (see [`overlay_translate`]).
pub(super) fn overlay_size(x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
    ((x + w).round() - x.round(), (y + h).round() - y.round())
}

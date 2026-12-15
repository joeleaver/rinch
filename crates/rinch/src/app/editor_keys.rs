//! The rich-text editor's keyboard: a key press as an editor action, caret
//! motion and paging.

use super::key_naming::{Motion, editor_key_binding};
use super::*;

impl RinchApp {
    /// Translate a key press into an action on the focused editor's
    /// [`EditorHandle`](crate::editor::EditorHandle). Returns whether the document
    /// or selection changed (and a repaint/caret refresh is needed).
    // A key event's physical key, logical letter, insertable text, and three modifier
    // flags are all distinct inputs — passing them individually is clearer here than a
    // one-off struct.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_new_editor_key(
        &mut self,
        handle: &crate::editor::EditorHandle,
        key: KeyCode,
        logical_key: Option<&str>,
        text: Option<&str>,
        shift: bool,
        ctrl: bool,
        alt: bool,
        modifiers: Modifiers,
        viewport: (f32, f32),
    ) -> bool {
        // 1. Cursor movement / selection extension — geometry-dependent (visual lines,
        //    goal column), so it stays view-owned and never touches the keymap. Which
        //    chord is which motion is the platform's text keymap (issue #951): Ctrl =
        //    word / document on Windows and Linux; Option = word, Cmd = line /
        //    document on macOS, where Home/End leave the caret alone. Backspace and
        //    Delete are the editor keymap's below.
        let motion = match text_key_action(self.text_keymap, key, modifiers) {
            Some(TextKeyAction::Move { motion, extend }) => Some((motion, extend)),
            Some(TextKeyAction::Inert) => {
                self.editor_goal_x = None;
                return false;
            }
            // macOS Page Up / Down: a page of scroll, the caret left (#2020).
            Some(TextKeyAction::ScrollPage { down }) => {
                self.page_editor(handle, down, false, true, viewport);
                return false;
            }
            _ => None,
        };
        // The vertical "goal column" survives only a run of Up/Down and Page
        // Up/Down — any other key (typing, horizontal arrows, Home/End, edits)
        // abandons it.
        if !matches!(
            motion,
            Some((
                TextMotion::LineUp
                    | TextMotion::LineDown
                    | TextMotion::PageUp
                    | TextMotion::PageDown,
                _
            ))
        ) {
            self.editor_goal_x = None;
        }
        if let Some((motion, extend)) = motion {
            if let TextMotion::PageUp | TextMotion::PageDown = motion {
                let down = motion == TextMotion::PageDown;
                return self.page_editor(handle, down, extend, false, viewport);
            }
            let motion = match motion {
                TextMotion::CharLeft => Motion::CharLeft,
                TextMotion::CharRight => Motion::CharRight,
                TextMotion::WordLeft => Motion::WordLeft,
                TextMotion::WordRight => Motion::WordRight,
                TextMotion::LineStart => Motion::LineStart,
                TextMotion::LineEnd => Motion::LineEnd,
                TextMotion::LineUp => Motion::LineUp,
                TextMotion::LineDown => Motion::LineDown,
                TextMotion::DocStart => Motion::DocStart,
                TextMotion::DocEnd => Motion::DocEnd,
                TextMotion::PageUp | TextMotion::PageDown => unreachable!("paged above"),
            };
            return self.move_editor(handle, motion, extend);
        }
        // 2. A modified Tab (Ctrl/Alt/Meta held): navigate table cells when in a
        //    table; otherwise on to the keymap. A plain Tab or Shift+Tab never gets
        //    here: its caller offers it to `EditorHandle::tab_key` and moves the
        //    focus when the editor has no use for it (#833, #2210).
        if matches!(key, KeyCode::Tab) && handle.tab_cell(shift) {
            return true;
        }
        // 2.5. AltGr text (#934): Windows reports AltGr as Ctrl+Alt, so Polish
        //    AltGr+C (`ć`) arrives as a Ctrl+Alt+C carrying text. A backend keeps
        //    the text on a Ctrl+Alt press only when AltGr typed it, so here it is
        //    typing — ahead of the clipboard chords and the keymap's Mod-Alt
        //    bindings, which would otherwise take it.
        if rinch_platform::is_alt_graph_text(
            rinch_platform::alt_graph_is_ctrl_alt(),
            modifiers,
            text,
            None,
        ) {
            return text.is_some_and(|t| handle.insert_text(t));
        }
        // 3. Clipboard (Ctrl+C/X/V, Ctrl+Shift+V) — needs the platform clipboard, so it
        //    can't be an editor-core command. Runs before the keymap, which never binds
        //    these keys. (Ctrl+Shift+V — paste-and-match-style — precedes plain Ctrl+V.)
        #[cfg(feature = "clipboard")]
        if ctrl {
            match key {
                KeyCode::KeyC if !shift => {
                    self.editor_copy(handle);
                    return false; // copy changes neither the document nor the selection
                }
                KeyCode::KeyX if !shift => return self.editor_cut(handle),
                KeyCode::KeyV if shift => return self.editor_paste_plain(handle),
                KeyCode::KeyV => return self.editor_paste(handle),
                _ => {}
            }
        }
        // 4. THE KEYMAP — the single source of truth for every command key (marks, block
        //    types, lists, blockquote, headings, hr / hard break, enter, backspace /
        //    delete, undo / redo, select-all). A matched binding is consumed even if
        //    the command no-op'd at this position (an editor owns every chord it
        //    advertises: Ctrl+Shift+R on a right-aligned paragraph), except a
        //    fall-through one (`Plugin::fall_through_keys`: Mod+Enter in a
        //    paragraph), which goes on as an unbound key (#2993). The app's `on_key`
        //    and the interceptor heard every key before this.
        if let Some(binding) = editor_key_binding(key, logical_key, ctrl, shift, alt)
            && handle.dispatch_key(binding).is_some()
        {
            return true;
        }
        // 5. Plain text insertion (never with the primary modifier) — the resolved char,
        //    which runs the markdown input rules.
        if !ctrl
            && let Some(t) = text
            && !t.is_empty()
            && t.chars().all(|c| !c.is_control())
        {
            return handle.insert_text(t);
        }
        // No binding and no text: the editor has no use for the key, and the
        // shell may give it back to the platform (#3062, `key_down_unused`).
        self.key_down_unused = true;
        false
    }

    /// Apply a cursor [`Motion`] to the focused editor: compute the new head and
    /// either collapse the cursor there or, when `extend` (Shift), keep the anchor
    /// and move only the head (extending the selection).
    pub(crate) fn move_editor(
        &mut self,
        handle: &crate::editor::EditorHandle,
        motion: Motion,
        extend: bool,
    ) -> bool {
        use rinch_editor_core::{CursorMotion, Pos, Selection, motion as core_motion};
        // Horizontal / word / document motions resolve entirely in the shared
        // editor-core model path (identical on desktop and web — see
        // `EditorHandle::move_cursor`). Only visual-line edges and vertical motion
        // need the renderer's laid-out geometry, handled below.
        let model_motion = match motion {
            Motion::CharLeft => Some(CursorMotion::CharLeft),
            Motion::CharRight => Some(CursorMotion::CharRight),
            Motion::WordLeft => Some(CursorMotion::WordLeft),
            Motion::WordRight => Some(CursorMotion::WordRight),
            Motion::DocStart => Some(CursorMotion::DocStart),
            Motion::DocEnd => Some(CursorMotion::DocEnd),
            Motion::LineStart | Motion::LineEnd | Motion::LineUp | Motion::LineDown => None,
        };
        if let Some(cm) = model_motion {
            return handle.move_cursor(cm, extend);
        }
        let state = handle.state();
        let vertical = match motion {
            Motion::LineUp => Some(-1),
            Motion::LineDown => Some(1),
            _ => None,
        };
        // Shift+Up/Down over a cell selection steps its head cell (#1847).
        if extend
            && let Some(dir) = vertical
            && matches!(state.selection, Selection::Cell(_))
        {
            return handle.shift_arrow_cells(rinch_editor_core::Axis::Vert, dir, None);
        }
        let doc = state.doc.clone();
        let head = state.selection.head();
        use rinch_core::dom::CaretAffinity;
        let new_head: Option<(Pos, CaretAffinity)> = match motion {
            // Visual-line edge for wrapped paragraphs (geometry), falling back to
            // the block edge when the caret has no Parley layout (an empty block).
            // Home's edge is drawn at the start of its line (downstream, the
            // default); End's at the end of its line, upstream when it is a soft
            // wrap point — the same model position as the next line's start
            // (#301).
            Motion::LineStart => self
                .visual_line_bound(handle, head, false)
                .or_else(|| core_motion::line_boundary(&doc, head, false))
                .map(|p| (p, CaretAffinity::Downstream)),
            Motion::LineEnd => self
                .visual_line_bound(handle, head, true)
                .map(|p| {
                    let wrap = matches!(
                        (
                            self.editor_caret_point(handle, head),
                            self.editor_caret_point_with(handle, p, CaretAffinity::Downstream),
                        ),
                        (Some((_, hy, hh)), Some((_, py, _))) if py > hy + hh * 0.5
                    );
                    let affinity = if wrap {
                        CaretAffinity::Upstream
                    } else {
                        CaretAffinity::Downstream
                    };
                    (p, affinity)
                })
                .or_else(|| {
                    core_motion::line_boundary(&doc, head, true)
                        .map(|p| (p, CaretAffinity::Downstream))
                }),
            Motion::LineUp | Motion::LineDown => {
                // Establish the goal column from the current caret on the first
                // vertical step, then reuse it so the cursor keeps its horizontal
                // position through short lines instead of drifting to line ends.
                let goal_x = self
                    .editor_goal_x
                    .or_else(|| self.editor_caret_point(handle, head).map(|(x, _, _)| x));
                self.editor_goal_x = goal_x;
                self.vertical_step(handle, head, matches!(motion, Motion::LineDown), goal_x)
                    .map(|(sel, affinity)| (sel.head(), affinity))
            }
            // The model motions returned early via `handle.move_cursor` above.
            _ => None,
        };
        // Shift+Up/Down at a cell's top or bottom line selects cells, as
        // prosemirror-tables' `shiftArrow` does (#1847).
        if extend
            && let Some(dir) = vertical
            && handle.shift_arrow_cells(
                rinch_editor_core::Axis::Vert,
                dir,
                new_head.map(|(p, _)| p),
            )
        {
            return true;
        }
        // Up or Down leaving the caret's textblock (or a selected node) must not
        // step over a node an app draws with a node view: it is node-selected and
        // offered the caret (`NodeViewSpec::on_caret_enter`), as Left and Right
        // do. Horizontal rules are still stepped over.
        if !extend && matches!(motion, Motion::LineUp | Motion::LineDown) {
            let down = matches!(motion, Motion::LineDown);
            let leaves = match new_head {
                Some((nh, _)) => {
                    handle.caret_address(nh).map(|(t, _)| t)
                        != handle.caret_address(head).map(|(t, _)| t)
                }
                None => true,
            };
            if leaves && let Some(sel) = handle.vertical_node_view(down) {
                let from = if down {
                    crate::editor::CaretFrom::Above
                } else {
                    crate::editor::CaretFrom::Below
                };
                handle.select_from_arrow(sel, from);
                return true;
            }
        }
        match new_head {
            Some((nh, affinity)) => {
                let sel = if extend {
                    Selection::text(state.selection.anchor(), nh)
                } else {
                    Selection::cursor(nh)
                };
                handle.set_selection_with_affinity(sel, affinity);
                true
            }
            None => false,
        }
    }

    /// Page Up (`down = false`) or Page Down in the focused editor (#2020).
    ///
    /// The page is Chrome's: 0.875 of the scrollport's height
    /// (`ScrollableArea::MinFractionToStepWhenPaging`), the scrollport being
    /// the editor's nearest scroll container's padding box — the editor's own
    /// when it scrolls — at most the viewport, or the viewport when nothing
    /// scrolls. Chrome measures the focused editable element instead; for an
    /// editor inside a taller scroller that pages past what is on screen, and
    /// Firefox (like this) measures the scroller.
    ///
    /// The scroller is [`page_scroller`]'s: one a `lock_scroll` overlay
    /// leaves alone is skipped, and the walk stops at a `position: fixed` box
    /// (a modal), whose place no scroller outside it changes.
    ///
    /// The scroller moves a page first and is laid out — so a virtualized
    /// editor materializes the blocks the page lands in — and the caret goes
    /// to the point a page below (above) where it is now, measured after the
    /// scroll, at the goal column Up/Down keep: with the caret in view it
    /// keeps its place on screen, as in Firefox and native text views. The
    /// target is a page from the caret, not from the view: when the user has
    /// scrolled away from the caret (the wheel), the point a page from it is
    /// outside the scrollport, and the scroller is moved again to bring that
    /// point in before it is hit-tested — Chrome 155 and Firefox 155 both
    /// move the caret a page from where it is, wherever the view is, and the
    /// caret's reveal then shows it. Only a page that reaches the document's
    /// last (first) line, or runs past the editor, puts the caret at the
    /// document's end (start), as Chrome does. `extend` (Shift) keeps the
    /// anchor.
    ///
    /// `scroll_only` (macOS's plain Page Up / Down), a read-only editor (as
    /// Chrome's read-only `<textarea>`) and a caret with no geometry scroll a
    /// page and leave the selection. Returns whether the selection changed.
    pub(super) fn page_editor(
        &mut self,
        handle: &crate::editor::EditorHandle,
        down: bool,
        extend: bool,
        scroll_only: bool,
        (vp_w, vp_h): (f32, f32),
    ) -> bool {
        use rinch_core::dom::NodeId;
        use rinch_editor_core::{CursorMotion, Selection};
        let FocusTarget::Editor(container) = self.focus_target else {
            return false;
        };
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        // The scroller, its scrollport's height (the page is 0.875 of it) and
        // the scrollport's band in window space, inside the viewport: where a
        // point must be for the hit test to find what is there.
        let (scroller, page, band) = {
            let d = doc.borrow();
            let scroller = page_scroller(&d.tree, container);
            let view = (0.0, vp_h);
            let (port, band) = scroller.map_or((f64::from(vp_h), view), |s| {
                // `clientHeight`: the padding box (#3212).
                let port = d.client_height(NodeId(s));
                if s == d.tree.body_id {
                    return (port, view);
                }
                let (_, top, _, _) = painted_element_box(&d.tree, s);
                let top = top + d.client_top(NodeId(s)) as f32;
                (port, (top.max(0.0), (top + port as f32).min(vp_h)))
            });
            (scroller, (port.min(f64::from(vp_h)) * 0.875).max(1.0), band)
        };
        let step = if down { page } else { -page };
        let head = handle.selection().head();
        let from = if scroll_only || handle.refuses_edits() {
            None
        } else {
            self.editor_caret_point(handle, head)
        };
        // A page of scroll, with the scroller's `onscroll`, as the wheel.
        let scrolled = scroller.map_or(0.0, |s| self.page_scroll_by(&doc, s, step));
        let Some((cx, cy, ch)) = from else {
            return false;
        };
        // Lay the scrolled content out: the hit test below reads it, and a
        // virtualized editor materializes the blocks now on screen.
        self.resolve_and_repaint(vp_w, vp_h);
        let goal_x = self.editor_goal_x.unwrap_or(cx);
        self.editor_goal_x = Some(goal_x);
        // A page from the caret's middle, where the caret is drawn now —
        // measured, so a scroller that did not carry the editor moves nothing.
        let now_y = self
            .editor_caret_point(handle, head)
            .map_or(f64::from(cy) - scrolled, |(_, y, _)| f64::from(y));
        let mut ty = (now_y + f64::from(ch * 0.5) + step) as f32;
        // The caret scrolled out of view (#2028 review F1): the point a page
        // from it is outside the scrollport too, where the hit test finds
        // nothing. Bring the point inside first — half a caret in from the
        // edge it is past — and lay out again.
        let (lo, hi) = (band.0 + ch * 0.5, band.1 - ch * 0.5);
        let over = if ty < lo {
            ty - lo
        } else if ty > hi {
            ty - hi
        } else {
            0.0
        };
        if over != 0.0
            && lo <= hi
            && let Some(s) = scroller
        {
            let moved = self.page_scroll_by(&doc, s, f64::from(over));
            if moved != 0.0 {
                self.resolve_and_repaint(vp_w, vp_h);
                ty -= moved as f32;
            }
        }
        let edge = || {
            let doc = handle.doc();
            if down {
                Selection::at_end(&doc).head()
            } else {
                Selection::at_start(&doc).head()
            }
        };
        // What is there: the hit test first. A point the hit test does not
        // find in this editor — off screen where no scroller could bring it
        // in (past the window's edge, on a locked page), under a box that
        // covers it, or past the editor's end (start), where a neighbouring
        // editor or a modal's backdrop is — is resolved from the layout;
        // past the end (start) that is the last (first) line, which the rule
        // below turns into the end (start).
        let target = self
            .editor_point(goal_x, ty)
            .filter(|hit| hit.container == container)
            .or_else(|| self.editor_point_by_geometry(container, goal_x, ty))
            .and_then(|hit| hit.pos(handle))
            .map(|p| {
                let (affinity, rect) = self.editor_hit_affinity(handle, p, ty);
                (p, affinity, rect)
            })
            // On the document's last (first) line: Chrome goes to its end.
            .filter(|&(_, _, rect)| {
                let end = self.editor_caret_point(handle, edge());
                !matches!((rect, end), (Some((_, py, ph)), Some((_, ey, _)))
                    if (py - ey).abs() < ph * 0.5)
            });
        let Some((p, affinity, _)) = target else {
            let motion = if down {
                CursorMotion::DocEnd
            } else {
                CursorMotion::DocStart
            };
            return handle.move_cursor(motion, extend);
        };
        let sel = if extend {
            Selection::text(handle.selection().anchor(), p)
        } else {
            Selection::cursor(p)
        };
        handle.set_selection_with_affinity(sel, affinity);
        true
    }
}

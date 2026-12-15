//! Moving the caret in the focused text field: arrows, Home/End, and the
//! visual lines a `<textarea>`'s vertical motion walks.

use super::*;

impl RinchApp {
    /// Whether the focused text field is an `<input type="password">`.
    pub(super) fn focused_input_is_password(&self) -> bool {
        let Some(node_id) = self.focused_input_node_id else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        d.tree.get(node_id).is_some_and(|n| {
            n.tag() == Some("input")
                && n.attributes()
                    .get("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("password"))
        })
    }
    /// Move the focused field's caret; `extend` (Shift) keeps the anchor.
    pub(super) fn move_input_caret(&mut self, motion: TextMotion, extend: bool) {
        let command = |select, mv| if extend { select } else { mv };
        match motion {
            TextMotion::CharLeft => self
                .handle_input_edit_command(command(EditCommand::SelectLeft, EditCommand::MoveLeft)),
            TextMotion::CharRight => self.handle_input_edit_command(command(
                EditCommand::SelectRight,
                EditCommand::MoveRight,
            )),
            TextMotion::WordLeft => self.handle_input_edit_command(command(
                EditCommand::SelectWordLeft,
                EditCommand::MoveWordLeft,
            )),
            TextMotion::WordRight => self.handle_input_edit_command(command(
                EditCommand::SelectWordRight,
                EditCommand::MoveWordRight,
            )),
            TextMotion::LineStart => self.handle_line_edge(false, extend, false),
            TextMotion::LineEnd => self.handle_line_edge(true, extend, false),
            TextMotion::DocStart => self.handle_line_edge(false, extend, true),
            TextMotion::DocEnd => self.handle_line_edge(true, extend, true),
            TextMotion::LineUp => self.handle_vertical_arrow(false, extend),
            TextMotion::LineDown => self.handle_vertical_arrow(true, extend),
            // A field is not routed Page Up / Down (`handle_text_key`'s
            // callers name its keys); only the rich editor pages (#2020).
            TextMotion::PageUp | TextMotion::PageDown => {}
        }
    }
    /// ArrowUp / ArrowDown in the focused text field (issue #307).
    ///
    /// A `<textarea>` moves one **visual** line — a soft-wrapped line counts,
    /// as in a browser — over the Parley layout the field is hit-tested and
    /// painted with ([`Self::input_text_layout`], the one builder a click and
    /// the caret rect share; a third would be free to disagree with them, which
    /// is #320). The caret aims at a horizontal goal kept across consecutive
    /// vertical moves ([`Self::input_vertical_goal`]). Off the first line
    /// ArrowUp goes to the start of the text and off the last line ArrowDown to
    /// its end, which is also all a single-line `<input>` does — Chrome on Linux
    /// and Windows. Shift moves the head and keeps the anchor; without it a
    /// selection collapses and moves from its start (up) or its end (down), as
    /// Blink's `SelectionModifier` does.
    ///
    /// `type="number"` is left alone: a browser steps the value there, and a
    /// caret jump would be a third meaning rather than either one.
    ///
    /// Not an [`EditCommand`]: `EditableState`'s `MoveUp`/`MoveDown` count
    /// logical (`\n`) lines in columns, and the question here is geometric.
    /// The outcome goes through the same adopt → move → sync sequence
    /// [`Self::handle_input_edit_command`] runs for a caret move.
    pub(super) fn handle_vertical_arrow(&mut self, down: bool, shift: bool) {
        if self.live_focused_input_handler().is_none() {
            return;
        }
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(doc) = self.doc.clone() else { return };
        let (is_textarea, is_number) = {
            let d = doc.borrow();
            let node = d.tree.get(node_id);
            (
                node.and_then(|n| n.tag()) == Some("textarea"),
                node.and_then(|n| n.attributes().get("type"))
                    .is_some_and(|t| t.eq_ignore_ascii_case("number")),
            )
        };
        if is_number {
            return;
        }
        // Move within what the field displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        let Some(state) = self.focused_input_state.as_ref() else {
            return;
        };
        let selection = state.selection.clone();
        let len = state.document.text_length();
        let origin = if shift || selection.is_cursor() {
            selection.head.0
        } else if down {
            selection.end().0
        } else {
            selection.start().0
        };
        // The head's affinity places it on its line; a move from the other
        // end of a selection measures that end downstream.
        let origin_affinity = if origin == selection.head.0 {
            self.focused_input_caret_affinity(node_id)
        } else {
            rinch_core::dom::CaretAffinity::Downstream
        };
        let past_the_edge = if down { len } else { 0 };
        let mut affinity = rinch_core::dom::CaretAffinity::Downstream;

        let mut goal_x = None;
        let target = if is_textarea {
            // The goal carries over only when nothing has touched the field's
            // caret or text since the last vertical move (read after the
            // adopt above, which bumps the generation if it took a write).
            let generation = self.input_caret_generation.get();
            let carried = self
                .input_vertical_goal
                .filter(|&(n, g, _)| n == node_id && g == generation)
                .map(|(.., x)| x);
            let d = doc.borrow();
            match Self::input_text_layout(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                node_id,
            ) {
                Some(it) => {
                    let (target, x) = Self::vertical_move_target(
                        &it.layout,
                        &it.value,
                        origin,
                        origin_affinity,
                        down,
                        carried,
                    );
                    goal_x = Some(x);
                    match target {
                        Some((offset, side)) => {
                            affinity = side;
                            offset
                        }
                        None => past_the_edge,
                    }
                }
                // An empty value: nothing to lay out, and both ends are 0.
                None => past_the_edge,
            }
        } else {
            past_the_edge
        };

        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        let target = target.min(len);
        state.selection = if shift {
            Selection::new(selection.anchor, target)
        } else {
            Selection::cursor(target)
        };
        self.pending_input_caret_affinity.set(affinity);
        self.sync_input_cursor_to_dom();
        let generation = self.input_caret_generation.get();
        self.input_vertical_goal = goal_x.map(|x| (node_id, generation, x));
    }

    /// The visual lines of `layout`: each line's block-axis extent and the
    /// byte range of text it holds. Shared by the vertical moves (#307) and
    /// Home/End (#933), so the two agree on what a line is.
    pub(super) fn input_visual_lines(
        layout: &parley::layout::Layout<peniko::Brush>,
    ) -> Vec<(f32, f32, std::ops::Range<usize>)> {
        layout
            .lines()
            .map(|l| {
                let m = l.metrics();
                (m.block_min_coord, m.block_max_coord, l.text_range())
            })
            .collect()
    }

    /// The index into `lines` of the visual line a caret at byte `origin`
    /// with `affinity` paints on, and the caret's x — as paint draws the caret
    /// (#941): at a soft-wrap point a downstream caret is at the start of the
    /// lower line, an upstream one at the end of the upper line. `None` for a
    /// layout with no lines.
    pub(super) fn input_caret_line(
        layout: &parley::layout::Layout<peniko::Brush>,
        lines: &[(f32, f32, std::ops::Range<usize>)],
        origin: usize,
        affinity: rinch_core::dom::CaretAffinity,
    ) -> (Option<usize>, f32) {
        use parley::layout::{Affinity, Cursor};
        let affinity = match affinity {
            rinch_core::dom::CaretAffinity::Downstream => Affinity::Downstream,
            rinch_core::dom::CaretAffinity::Upstream => Affinity::Upstream,
        };
        let geometry = Cursor::from_byte_index(layout, origin, affinity).geometry(layout, 0.0);
        let mid_y = ((geometry.y0 + geometry.y1) / 2.0) as f32;
        let line = lines
            .iter()
            .position(|(top, bottom, _)| mid_y >= *top && mid_y < *bottom)
            .or_else(|| lines.len().checked_sub(1));
        (line, geometry.x0 as f32)
    }

    /// Where a vertical move from byte `origin` (drawn with
    /// `origin_affinity`) lands in `layout`: the byte offset nearest `goal_x`
    /// (or `origin`'s own x) on the visual line above or below, with the
    /// affinity that draws it there, or `None` when there is no such line.
    /// Also returns the x it aimed at, which is the goal the next move keeps.
    pub(super) fn vertical_move_target(
        layout: &parley::layout::Layout<peniko::Brush>,
        text: &str,
        origin: usize,
        origin_affinity: rinch_core::dom::CaretAffinity,
        down: bool,
        goal_x: Option<f32>,
    ) -> (Option<(usize, rinch_core::dom::CaretAffinity)>, f32) {
        use parley::layout::Cursor;
        let lines = Self::input_visual_lines(layout);
        let (current, origin_x) = Self::input_caret_line(layout, &lines, origin, origin_affinity);
        let x = goal_x.unwrap_or(origin_x);
        let Some(current) = current else {
            return (None, x);
        };
        let target_line = if down {
            current + 1
        } else {
            match current.checked_sub(1) {
                Some(line) => line,
                None => return (None, x),
            }
        };
        let Some((top, bottom, range)) = lines.get(target_line) else {
            return (None, x);
        };
        let offset = Cursor::from_point(layout, x, (top + bottom) / 2.0).index();
        // Never inside a grapheme cluster (#1684).
        let offset = rinch_dom::text_query::snap_to_grapheme_boundary(layout, text, offset, x);
        // Landing on a soft-wrapped line's end — its wrap point, after any
        // space hung there, which is also the next line's start — is an
        // upstream caret, drawn at the end of this line (#941; Chrome 153).
        // (A hard break's `\n` sits between the two, so its line never meets
        // this.)
        if let Some((_, _, next)) = lines.get(target_line + 1)
            && offset >= next.start
            && next.start > range.start
        {
            return (
                Some((next.start, rinch_core::dom::CaretAffinity::Upstream)),
                x,
            );
        }
        (
            Some((offset, rinch_core::dom::CaretAffinity::Downstream)),
            x,
        )
    }

    /// The start (`end = false`) or end (`end = true`) of the visual line a
    /// caret at byte `origin` with `affinity` paints on, in `layout` (issue
    /// #933), with the affinity the caret takes there. A line's start is
    /// downstream. A line a hard break ends — decided by Parley's break
    /// reason, as [`rinch_dom::text_query::visual_line_range`] decides it for
    /// the rich editor (#1107): `\n`, U+2028, U+2029, a lone `\r`, … — ends
    /// before its break, downstream. A soft-wrapped line ends at its wrap
    /// point, after any hung space, which is the next line's start: an
    /// upstream caret, drawn at the end of this line (#941, Chrome 153). The
    /// last line ends with the text. `None` for a layout with no lines.
    ///
    /// The line is found by [`Self::input_caret_line`] (the caret's middle),
    /// not `visual_line_range`'s caret-top test: with a declared
    /// `line-height` the caret's top sits above its line box, which that test
    /// reads as the line before.
    pub(super) fn visual_line_edge(
        layout: &parley::layout::Layout<peniko::Brush>,
        origin: usize,
        affinity: rinch_core::dom::CaretAffinity,
        end: bool,
    ) -> Option<(usize, rinch_core::dom::CaretAffinity)> {
        use parley::layout::{BreakReason, Cluster};
        use rinch_core::dom::CaretAffinity::{Downstream, Upstream};
        let lines = Self::input_visual_lines(layout);
        let current = Self::input_caret_line(layout, &lines, origin, affinity).0?;
        let line = layout.get(current)?;
        let range = line.text_range();
        if !end {
            return Some((range.start, Downstream));
        }
        if line.break_reason() == BreakReason::Explicit
            && range.end > range.start
            && let Some(cluster) = Cluster::from_byte_index(layout, range.end - 1)
            && cluster.is_hard_line_break()
        {
            return Some((cluster.text_range().start.max(range.start), Downstream));
        }
        let wraps = range.end > range.start && current + 1 < lines.len();
        Some((range.end, if wraps { Upstream } else { Downstream }))
    }

    /// The affinity of the focused field `node_id`'s caret, as the last sync
    /// wrote it (#941).
    pub(super) fn focused_input_caret_affinity(
        &self,
        node_id: u64,
    ) -> rinch_core::dom::CaretAffinity {
        self.doc
            .as_ref()
            .and_then(|doc| {
                doc.borrow()
                    .tree
                    .get(node_id)
                    .map(rinch_dom::form_control::caret_affinity)
            })
            .unwrap_or(rinch_core::dom::CaretAffinity::Downstream)
    }

    /// Home / End in the focused text field (issue #933).
    ///
    /// A `<textarea>` goes to the start or end of the caret's **visual** line
    /// — a soft-wrapped line counts, as in a browser — over the same layout
    /// ArrowUp/ArrowDown use ([`Self::input_text_layout`]); with `whole` to the
    /// start or end of the whole value. Which keys mean which is the
    /// platform's text keymap ([`text_key_action`], #951): Home/End and
    /// Ctrl+Home/End on Windows and Linux; Cmd+Left/Right and Cmd+Up/Down, or
    /// Shift+Home/End, on macOS. Shift moves the head and
    /// keeps the anchor. Without it a selection collapses and moves from its
    /// **head** — not its start or end, as the vertical arrows do: that is what
    /// Chrome 153 does, measured.
    ///
    /// Moving the caret drops the vertical goal (#307): the sync bumps
    /// [`Self::input_caret_generation`]. A Home or End that moves nothing does
    /// not sync, and so keeps the goal — Chrome's behaviour too, measured.
    ///
    /// A single-line `<input>` keeps the [`EditCommand`] path, whose
    /// `StringDocument` has one line: Home/End go to the ends of the value.
    pub(super) fn handle_line_edge(&mut self, end: bool, shift: bool, whole: bool) {
        if self.live_focused_input_handler().is_none() {
            return;
        }
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(doc) = self.doc.clone() else { return };
        let is_textarea = doc.borrow().tree.get(node_id).and_then(|n| n.tag()) == Some("textarea");
        if !is_textarea {
            self.handle_input_edit_command(match (end, shift, whole) {
                (false, false, false) => EditCommand::MoveToLineStart,
                (false, true, false) => EditCommand::SelectToLineStart,
                (true, false, false) => EditCommand::MoveToLineEnd,
                (true, true, false) => EditCommand::SelectToLineEnd,
                (false, false, true) => EditCommand::MoveToDocStart,
                (false, true, true) => EditCommand::SelectToDocStart,
                (true, false, true) => EditCommand::MoveToDocEnd,
                (true, true, true) => EditCommand::SelectToDocEnd,
            });
            return;
        }
        // Move within what the field displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        let Some(state) = self.focused_input_state.as_ref() else {
            return;
        };
        let selection = state.selection.clone();
        let len = state.document.text_length();
        let text_edge = if end { len } else { 0 };
        let head_affinity = self.focused_input_caret_affinity(node_id);
        let (target, affinity) = if whole {
            (text_edge, rinch_core::dom::CaretAffinity::Downstream)
        } else {
            let d = doc.borrow();
            Self::input_text_layout(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                node_id,
            )
            .and_then(|it| Self::visual_line_edge(&it.layout, selection.head.0, head_affinity, end))
            // An empty value: nothing to lay out, and both ends are 0.
            .unwrap_or((text_edge, rinch_core::dom::CaretAffinity::Downstream))
        };
        let target = target.min(len);
        let moved = if shift {
            Selection::new(selection.anchor, target)
        } else {
            Selection::cursor(target)
        };
        if moved == selection {
            return;
        }
        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        state.selection = moved;
        self.pending_input_caret_affinity.set(affinity);
        self.sync_input_cursor_to_dom();
    }
}

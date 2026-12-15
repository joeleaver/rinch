//! The task marker of a list item flattened past the depth limit (#3467,
//! `depth.rs`) has no item to check, so it is kept as text where it stood:
//! at the start of the item's first paragraph, or as a line of its own when
//! the item starts with another block or holds nothing, as the lenient
//! reader gives back any marker the model has no place for.
//!
//! Whether the marker found in the item's source is one is decided as for a
//! kept item (`settle_task_marker`, `claim_task_marker`), because pulldown
//! reports a marker in three ways: a `TaskListMarker` event as the item's
//! first event; no event at all, before another block (`- [x] # h`), so the
//! item's first event starts after it; or an event that comes later, inside
//! the block it starts (a setext heading, `- [x] foo` over `---`), inside a
//! quote after it (`- [x] > q`), or even inside a later item's paragraph. A
//! marker is placed once: a later event for a marker already placed is
//! skipped, by its source range.

use super::*;
use std::collections::BTreeMap;

/// What the reader knows about flattened items' task markers.
#[derive(Default)]
pub(super) struct FlatTasks {
    /// The marker found in the source of the flattened item opened last,
    /// until its first event settles whether it is one.
    unsettled: Option<TaskMarker>,
    /// A marker placed from its event: a space goes between it and the text
    /// after it, if any comes.
    space: bool,
    /// The source ranges of the markers placed, start to end.
    placed: BTreeMap<usize, usize>,
}

impl MdBuilder<'_> {
    /// Note the task marker a flattened item opens with (`task`, found in
    /// its source). A bare one (`- [ ]` alone on its line) is text to
    /// pulldown already.
    pub(super) fn flatten_task_marker(&mut self, task: Option<TaskMarker>) {
        self.flat_tasks.unsettled = task.filter(|t| !t.bare);
    }

    /// Settle and place a flattened item's marker before `event` is handled.
    /// Answers `true` when `event` was the marker's own and is handled.
    pub(super) fn place_flat_marker(&mut self, event: &Event<'_>) -> Result<bool, MarkdownError> {
        let inline = is_inline_event(event);
        if std::mem::take(&mut self.flat_tasks.space) && inline {
            self.push_text(" ")?;
        }
        let Some(task) = self.flat_tasks.unsettled.take() else {
            return Ok(false);
        };
        match event {
            // The paragraph the marker would start: its first event decides.
            Event::Start(Tag::Paragraph) => {
                self.flat_tasks.unsettled = Some(task);
                Ok(false)
            }
            Event::TaskListMarker(_) => {
                self.place_marker(task.range, false)?;
                self.flat_tasks.space = true;
                Ok(true)
            }
            // Consumed with no event: the marker starts the line.
            _ if self.range.start >= task.range.end => {
                self.place_marker(task.range, !inline)?;
                if inline {
                    self.push_text(" ")?;
                }
                Ok(false)
            }
            // Something starts at or before it (an indented code block, a
            // setext heading): not a marker yet; an event may still claim it.
            _ => Ok(false),
        }
    }

    /// A `TaskListMarker` event at `range`: when it is a flattened item's
    /// marker, place it (once) and answer `true`.
    pub(super) fn claim_flat_marker(&mut self, range: Range<usize>) -> Result<bool, MarkdownError> {
        if self.is_placed(&range) {
            return Ok(true);
        }
        // Every flattened container is inside every kept one, so a flattened
        // item the marker falls in is its innermost owner.
        let flattened = self
            .flat
            .iter()
            .any(|&(name, start)| name == "list_item" && start <= range.start);
        if !flattened {
            return Ok(false);
        }
        self.place_marker(range, false)?;
        self.flat_tasks.space = true;
        Ok(true)
    }

    /// Whether `range` overlaps a marker already placed.
    fn is_placed(&self, range: &Range<usize>) -> bool {
        self.flat_tasks
            .placed
            .range(..range.end)
            .next_back()
            .is_some_and(|(_, &end)| end > range.start)
    }

    /// Put the marker at `range` into the text, ending the line after it
    /// when `own_line`.
    fn place_marker(&mut self, range: Range<usize>, own_line: bool) -> Result<(), MarkdownError> {
        let text = self.source.get(range.clone()).unwrap_or("[ ]").trim();
        self.flat_tasks.placed.insert(range.start, range.end);
        self.push_text(text)?;
        if own_line {
            self.flush_inline()?;
        }
        Ok(())
    }
}

/// Whether `event` is inline content: what continues the paragraph a task
/// marker starts.
fn is_inline_event(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Code(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_)
            | Event::Start(
                Tag::Strong
                    | Tag::Emphasis
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }
            )
    )
}

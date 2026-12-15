//! The reader's depth limit (#3467): lists, quotes and tables nest at most
//! [`MAX_DEPTH`] containers deep, the HTML reader's limit.
//!
//! Everything that walks a document recurses once or more per level: the
//! writers, `Node::rebind` on a load, the view's build and diff, a step's
//! `replace_outer`. `">".repeat(5000)` used to read into a document 5,002
//! levels deep, which overflowed a 1 or 2 MiB stack in the first of them.
//!
//! A container opened past the limit is **flattened**: it is not built, and
//! what it holds goes into the innermost container kept, so its paragraphs
//! (and those of everything inside it) are that container's blocks. No text
//! is lost, every block is still its own line, and a task marker of a
//! flattened item stays as its text; what is lost is the nesting. The
//! container that receives them always takes blocks: it is the document, a
//! quote or a list item, since a list is kept only with room for its items,
//! and a table only with room for its rows and cells.
//!
//! An HTML `<table>` block is read by the HTML reader, which limits its own
//! depth from where it starts. Placed under Markdown containers it could
//! reach past the limit, so a block that would is flattened into its
//! textblocks and leaf blocks the same way.
//!
//! Strict, the first flattening is refused (`Construct::Nesting`).

use super::*;
use crate::serialize::html_tree::MAX_DEPTH;

impl MdBuilder<'_> {
    /// How many containers are open below the document.
    fn depth(&self) -> usize {
        self.containers.len() - 1
    }

    /// Open a container that needs `levels` levels below where it opens:
    /// itself and the containers its children must be (2 for a list, which
    /// must hold items; 3 for a table). Answers whether it was kept; one that
    /// was not is flattened until its matching [`Self::close_container`].
    pub(super) fn open_container(
        &mut self,
        type_name: &'static str,
        attrs: Attrs,
        levels: usize,
    ) -> Result<bool, MarkdownError> {
        if self.flat.is_empty() && self.depth() + levels <= MAX_DEPTH {
            self.push_container(type_name, attrs);
            return Ok(true);
        }
        if self.flat.is_empty() {
            self.refuse(Construct::Nesting)?;
        }
        self.flat.push(type_name);
        Ok(false)
    }

    /// Close the innermost flattened container, if one is open. Pulldown's
    /// events nest, so a container's end closes the last one opened: a
    /// flattened one whenever any is open, since all of them are inside the
    /// kept ones.
    pub(super) fn close_flattened(&mut self) -> bool {
        self.flat.pop().is_some()
    }

    /// Close the innermost open container, flattened or kept.
    pub(super) fn close_container(&mut self) -> Result<(), MarkdownError> {
        if self.close_flattened() {
            return Ok(());
        }
        self.pop_container()
    }

    /// Keep the task marker a flattened item opens with (`task`, found in its
    /// source), to be placed as text by [`Self::place_flat_marker`]. A bare
    /// one (`- [ ]` alone on its line) is text to pulldown already.
    pub(super) fn flatten_task_marker(&mut self, task: Option<TaskMarker>) {
        self.flat_marker = task
            .filter(|t| !t.bare)
            .and_then(|t| self.source.get(t.range))
            .map(str::to_string);
    }

    /// Place a flattened item's marker as text before `event`, as the
    /// lenient reader gives back a marker that has no item to check: at the
    /// start of the item's first paragraph, or as a paragraph of its own when
    /// the item starts with another block or holds nothing. Pulldown reports
    /// the marker with a `TaskListMarker` event inside that paragraph, or,
    /// before another block (`- [x] # h`), consumes it with no event, so the
    /// marker found in the source is what is placed, and its event, which
    /// this then answers `true` for, is not handled again.
    pub(super) fn place_flat_marker(&mut self, event: &Event<'_>) -> Result<bool, MarkdownError> {
        let inline = is_inline_event(event);
        if std::mem::take(&mut self.flat_marker_space) && inline {
            self.push_text(" ")?;
        }
        let Some(marker) = self.flat_marker.take() else {
            return Ok(false);
        };
        match event {
            // The paragraph the marker starts: it comes inside it.
            Event::Start(Tag::Paragraph) => {
                self.flat_marker = Some(marker);
                Ok(false)
            }
            Event::TaskListMarker(_) => {
                self.push_text(&marker)?;
                self.flat_marker_space = true;
                Ok(true)
            }
            _ if inline => {
                self.push_text(&format!("{marker} "))?;
                Ok(false)
            }
            // Another block, or the item's end: a line of its own.
            _ => {
                self.push_text(&marker)?;
                self.flush_inline()?;
                Ok(false)
            }
        }
    }

    /// Add the blocks an HTML block was read into to the innermost container,
    /// each flattened into its leaf blocks if it would reach past the limit
    /// there.
    pub(super) fn place_html_blocks(
        &mut self,
        blocks: Vec<Node>,
        range: Range<usize>,
    ) -> Result<(), MarkdownError> {
        let room = MAX_DEPTH - self.depth().min(MAX_DEPTH);
        let mut placed = Vec::with_capacity(blocks.len());
        for block in blocks {
            if container_depth(&block) <= room {
                placed.push(block);
                continue;
            }
            self.refuse_at(Construct::Nesting, range.clone())?;
            leaf_blocks(block, &mut placed);
        }
        self.top_mut().children.extend(placed);
        Ok(())
    }
}

/// How many containers deep `node` is: 0 for a textblock or a leaf, else one
/// more than its deepest child. Recursive, over what the HTML reader built,
/// which is as deep as everything else that walks a document allows.
fn container_depth(node: &Node) -> usize {
    if node.is_textblock() || node.is_leaf() {
        return 0;
    }
    1 + node
        .content()
        .children()
        .iter()
        .map(container_depth)
        .max()
        .unwrap_or(0)
}

/// The textblocks and leaf blocks inside `node`, in document order, into
/// `out`. A container with neither inside holds no text and gives nothing.
fn leaf_blocks(node: Node, out: &mut Vec<Node>) {
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if n.is_textblock() || n.is_leaf() {
            out.push(n);
            continue;
        }
        stack.extend(n.content().children().iter().rev().cloned());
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

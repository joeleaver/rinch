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
//! A flattened quote or list item that held no block gives an empty
//! paragraph, the line a kept one shows (the schema fills it with one) and
//! the HTML reader gives a flattened empty `<li>` or `<blockquote>` (#3479).
//!
//! An HTML `<table>` block is read by the HTML reader, which limits its own
//! depth from where it starts. Placed under Markdown containers it could
//! reach past the limit, so a block that would is flattened into its
//! textblocks and leaf blocks the same way.
//!
//! Strict, the first flattening is refused (`Construct::Nesting`).

use super::*;
use crate::serialize::html_tree::MAX_DEPTH;

/// A container opened past the limit, flattened until its end.
pub(super) struct Flattened {
    /// Its node type, as it would have been built.
    pub(super) name: &'static str,
    /// Where it starts in the source.
    pub(super) start: usize,
    /// How many blocks the container it is flattened into held when it
    /// opened: when it closes with no more, it held none
    /// ([`MdBuilder::close_flattened`]).
    blocks: usize,
}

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
        let blocks = self.top_mut().children.len();
        self.flat.push(Flattened {
            name: type_name,
            start: self.range.start,
            blocks,
        });
        Ok(false)
    }

    /// Close the innermost flattened container, if one is open, and answer
    /// whether one was. Pulldown's events nest, so a container's end closes
    /// the last one opened: a flattened one whenever any is open, since all
    /// of them are inside the kept ones. One that held no block leaves an
    /// empty paragraph, where it stood (see the module doc).
    pub(super) fn close_flattened(&mut self) -> Result<bool, MarkdownError> {
        let Some(closed) = self.flat.pop() else {
            return Ok(false);
        };
        if self.top_mut().children.len() == closed.blocks {
            let empty = self.make_node("paragraph", Attrs::new(), Fragment::empty())?;
            self.top_mut().children.push(empty);
        }
        Ok(true)
    }

    /// Close the innermost open container, flattened or kept.
    pub(super) fn close_container(&mut self) -> Result<(), MarkdownError> {
        if self.close_flattened()? {
            return Ok(());
        }
        self.pop_container()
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

//! Code and lines of text: a code block pasted in a line of text is a line
//! each (`code_lines_as_blocks`), and lines of text pasted in a code block's
//! middle are lines of its code (`textblocks_as_code_text`, #3651).

use super::*;

/// `slice` with the code block open at its start turned into a line of text
/// for each of its lines, when `from` is in a textblock that is not code and
/// `from..to` is not exactly that textblock's whole content. `None` when it
/// is not, or when the lines are not valid where the block was.
///
/// Code text keeps its line ends in the text; a paragraph that took that text
/// as it is would hold them too, as one line that only looks like several,
/// and a line whose own text was taken into the code block (the fit at a
/// line's start) would be code. So the first line continues the textblock at
/// `from`, each further line is a textblock of its own (a `paragraph`, or
/// the type of the one at `from` in a schema with no paragraph), and what
/// follows the range joins the last. Decided once for the range, before any
/// candidate: a range that is exactly the whole content of one textblock (a
/// caret in an empty one) takes the code block as a block, and so does a
/// slice that is closed at its start; a target that is code takes the text.
/// A range that starts at a textblock's start and ends in a later one is
/// unfolded like any other (what it keeps of the later textblock joins the
/// last line), and a block of one line is unfolded too: its text continues
/// the textblock at `from`.
pub(crate) fn code_lines_as_blocks(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Slice> {
    if slice.open_start == 0 {
        return None;
    }
    let r = doc.resolve(Pos(from)).ok()?;
    let target = r.parent();
    if !target.is_textblock() || target.node_type().spec().code {
        return None;
    }
    if r.parent_offset() == 0 && to == from + target.content_size() {
        return None;
    }
    let line = schema
        .node_type("paragraph")
        .filter(|t| t.is_textblock() && !t.spec().code)
        .map_or(target.type_name(), NodeType::name);
    let content = unfold_first(schema, &slice.content, slice.open_start, line)?;
    Some(Slice::new(content, slice.open_start, slice.open_end))
}

/// [`code_lines_as_blocks`] for the node `levels` deep along the first
/// children of `content`.
fn unfold_first(
    schema: &crate::schema::Schema,
    content: &Fragment,
    levels: usize,
    line: &str,
) -> Option<Fragment> {
    let (first, rest) = content.children().split_first()?;
    let mut nodes = Vec::new();
    if levels > 1 {
        let inner = unfold_first(schema, first.content(), levels - 1, line)?;
        let node = first.copy_with_content(inner);
        if !content_valid(&node) {
            return None;
        }
        nodes.push(node);
    } else {
        if !first.is_textblock() || !first.node_type().spec().code {
            return None;
        }
        let mut text = String::new();
        for child in first.content().children() {
            // A code block holds text; anything else is not unfolded.
            text.push_str(child.text()?);
        }
        for l in text.split('\n') {
            let l = l.strip_suffix('\r').unwrap_or(l);
            let inline = if l.is_empty() {
                Fragment::empty()
            } else {
                Fragment::from_node(schema.text(l).ok()?)
            };
            nodes.push(schema.branch(line, inline).ok()?);
        }
    }
    nodes.extend(rest.iter().cloned());
    Some(Fragment::from_children(nodes))
}

/// `slice` as the text of a code block, when `from..to` is inside one code
/// textblock with its text on both sides, the slice is open at both ends,
/// and every block of it is a textblock, or a node that can stand where the
/// code block does (a quote) holding only those. `None` otherwise, and for
/// a slice of one line (the fit continues the code with it as it is).
///
/// Chrome's `insertHTML` keeps such a paste inside the `<pre>`:
/// `<p>1</p><p>2</p>` in `<pre>ab|cd</pre>` is `<pre>ab1<br>2cd</pre>`, one
/// block. A code block holds text, so here each textblock is a line of it,
/// a hard break a line end, and marks the code block does not allow go
/// (Chrome keeps a `<b>` inside the `<pre>`). Where the slice holds anything
/// else (a list, a rule, a picture), it is fitted as any other slice, which
/// splits the code block around it; at the code block's start or end the
/// slice's blocks go beside it, as in Chrome.
pub(crate) fn textblocks_as_code_text(
    schema: &crate::schema::Schema,
    doc: &Node,
    from: usize,
    to: usize,
    slice: &Slice,
) -> Option<Slice> {
    let (r_from, r_to) = (doc.resolve(Pos(from)).ok()?, doc.resolve(Pos(to)).ok()?);
    let depth = r_from.depth();
    let target = r_from.parent();
    if depth == 0
        || slice.open_start == 0
        || slice.open_end == 0
        || !target.is_textblock()
        || !target.node_type().spec().code
        || r_to.depth() != depth
        || r_to.start(depth) != r_from.start(depth)
        || r_from.parent_offset() == 0
        || r_to.parent_offset() >= target.content_size()
    {
        return None;
    }
    let mut lines = Lines {
        schema,
        code: target.node_type(),
        place: r_from.node(depth - 1).node_type(),
        text: Fragment::empty(),
        lines: 0,
        breaks: 0,
    };
    for node in slice.content.children() {
        lines.block(node)?;
    }
    (lines.breaks > 0).then(|| Slice::new(lines.text, 0, 0))
}

/// The text a slice becomes in a code block (`textblocks_as_code_text`).
struct Lines<'a> {
    schema: &'a crate::schema::Schema,
    /// The code block's type, whose marks the text keeps.
    code: &'a NodeType,
    /// The type of the code block's parent: a block that can stand there is
    /// looked through.
    place: &'a NodeType,
    text: Fragment,
    /// The textblocks written so far.
    lines: usize,
    /// The line ends written so far.
    breaks: usize,
}

impl Lines<'_> {
    fn push(&mut self, node: Node) {
        self.text = self.text.append(&Fragment::from_node(node));
    }

    fn line_end(&mut self) -> Option<()> {
        let node = self.schema.text("\n").ok()?;
        self.push(node);
        self.breaks += 1;
        Some(())
    }

    fn block(&mut self, node: &Node) -> Option<()> {
        if node.is_textblock() {
            if self.lines > 0 {
                self.line_end()?;
            }
            self.lines += 1;
            for child in node.content().children() {
                if child.is_text() {
                    let marks = allowed_marks(self.code, child.marks());
                    self.push(child.with_marks(marks));
                } else if child.type_name() == "hard_break" {
                    self.line_end()?;
                } else {
                    return None;
                }
            }
            return Some(());
        }
        if node.is_leaf() || !self.place.content_match().accepts(node.type_name()) {
            return None;
        }
        for child in node.content().children() {
            self.block(child)?;
        }
        Some(())
    }
}

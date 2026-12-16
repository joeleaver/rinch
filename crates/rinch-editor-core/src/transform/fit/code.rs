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
/// a slice of one line that stands in no line of its own (the fit continues
/// the code with it as it is).
///
/// Chrome's `insertHTML` keeps such a paste inside the `<pre>`, one block
/// (Chrome 159): `<p>1</p><p>2</p>` in `<pre>ab|cd</pre>` is
/// `<pre>ab1<br>2cd</pre>`, and a heading is nested in it,
/// `<pre>ab<h3>1</h3>cd</pre>`, which reads as the lines `ab`, `1`, `cd`.
/// A code block holds text, so here the paste is the lines Chrome's `<pre>`
/// shows (#3679): each textblock is a line, a hard break a line end, the
/// first paragraph continues the text before the caret and the last joins
/// the text after it, and a heading (a [defining](crate::schema::NodeSpec::defining)
/// textblock that is not code) is a line of its own, with a line end on
/// both sides: `<h3>1</h3>` is `ab\n1\ncd`, `<h3>1</h3><p>2</p>` is
/// `ab\n1\n2cd`. Marks the code block does not allow go (Chrome keeps a
/// `<b>` inside the `<pre>`). Where the slice holds anything else (a list,
/// a rule, a picture), it is fitted as any other slice, which splits the
/// code block around it; at the code block's start or end the slice's
/// blocks go beside it, as in Chrome.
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
        code: target.node_type(),
        place: r_from.node(depth - 1).node_type(),
        lines: Vec::new(),
    };
    for node in slice.content.children() {
        lines.block(node)?;
    }
    lines.text(schema).map(|text| Slice::new(text, 0, 0))
}

/// One line of a slice pasted in a code block: a textblock's inline content,
/// its hard breaks already line ends.
struct Line {
    content: Fragment,
    /// Whether it stands on a line of its own (a heading), rather than
    /// continuing the text before it or joining the text after it.
    apart: bool,
}

/// The lines a slice becomes in a code block (`textblocks_as_code_text`).
struct Lines<'a> {
    /// The code block's type, whose marks the text keeps.
    code: &'a NodeType,
    /// The type of the code block's parent: a block that can stand there is
    /// looked through.
    place: &'a NodeType,
    lines: Vec<Line>,
}

impl Lines<'_> {
    fn block(&mut self, node: &Node) -> Option<()> {
        if node.is_textblock() {
            let spec = node.node_type().spec();
            let mut content = Vec::new();
            for child in node.content().children() {
                if child.is_text() {
                    let marks = allowed_marks(self.code, child.marks());
                    content.push(child.with_marks(marks));
                } else if child.type_name() == "hard_break" {
                    content.push(child.clone());
                } else {
                    return None;
                }
            }
            self.lines.push(Line {
                content: Fragment::from_children(content),
                apart: spec.defining && !spec.code,
            });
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

    /// The text of the lines, a line end between each two, before one that
    /// stands apart at the start and after one at the end. `None` when it
    /// holds no line end: one line that continues the code as it is.
    fn text(self, schema: &crate::schema::Schema) -> Option<Fragment> {
        let line_end = || schema.text("\n").ok().map(Fragment::from_node);
        let (first, last) = (self.lines.first()?.apart, self.lines.last()?.apart);
        let mut text = Fragment::empty();
        let mut breaks = 0;
        let mut end_line = |text: &mut Fragment| -> Option<()> {
            *text = text.append(&line_end()?);
            breaks += 1;
            Some(())
        };
        if first {
            end_line(&mut text)?;
        }
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 {
                end_line(&mut text)?;
            }
            for child in line.content.children() {
                if child.is_text() {
                    text = text.append(&Fragment::from_node(child.clone()));
                } else {
                    end_line(&mut text)?;
                }
            }
        }
        if last {
            end_line(&mut text)?;
        }
        (breaks > 0).then_some(text)
    }
}

//! Code blocks: the text under a `<pre>`, tags aside, and the pictures in it.

use super::*;
use crate::model::is_stray;

/// The content of a code block, being gathered.
struct Code<'p> {
    nt: &'p NodeType,
    nodes: Vec<Node>,
    /// The text since the last node.
    text: String,
    /// Whether anything stands before the next text in the same block.
    begun: bool,
    /// A line ended since the last text.
    line_break: bool,
    /// The elements around the one being read, for the marks of a picture.
    around: Vec<&'p ParsedNode>,
}

impl Code<'_> {
    /// Start the next line, if the last one ended.
    fn start_line(&mut self) {
        if std::mem::take(&mut self.line_break) && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn push_text(&mut self, text: &str) {
        self.start_line();
        self.text.push_str(text);
        self.begun |= !text.is_empty();
    }
}

impl<'a> HtmlParser<'a> {
    /// A code block of the text under `children`, one line per block-level
    /// element and per `<br>`, with the pictures among it. Where the code block
    /// takes none (the starter kit's), they are on their way out: `read_slice`
    /// moves them once the blocks around are read.
    pub(in crate::serialize::html) fn build_code_block(
        &self,
        nt: &NodeType,
        attrs: Attrs,
        children: &[ParsedNode],
    ) -> Result<Node, ReadError> {
        let mut code = Code {
            nt,
            nodes: Vec::new(),
            text: String::new(),
            begun: false,
            line_break: false,
            around: Vec::new(),
        };
        self.collect_code(children, &mut code)?;
        self.end_text(&mut code)?;
        self.make_node(nt, attrs, Fragment::from_children(code.nodes))
    }

    fn end_text(&self, code: &mut Code<'_>) -> Result<(), ReadError> {
        if !code.text.is_empty() {
            code.nodes.push(self.schema.text(&code.text)?);
            code.text.clear();
        }
        Ok(())
    }

    fn collect_code<'p>(
        &self,
        nodes: &'p [ParsedNode],
        code: &mut Code<'p>,
    ) -> Result<(), ReadError> {
        for n in nodes {
            step();
            let (tag, children) = match n {
                ParsedNode::Text(t) => {
                    code.push_text(t);
                    continue;
                }
                ParsedNode::Element { tag, children, .. } => (tag, children),
            };
            if is_dropped(tag) || self.code_leaf(n, code)? {
                continue;
            }
            let block = self.is_block_tag(tag);
            if block {
                code.line_break = code.begun;
            }
            code.around.push(n);
            self.collect_code(children, code)?;
            code.around.pop();
            if block {
                code.line_break = code.begun;
            }
        }
        Ok(())
    }

    /// Add `n` to `code` if it is a line break or a picture. Returns whether it is.
    fn code_leaf<'p>(&self, n: &'p ParsedNode, code: &mut Code<'p>) -> Result<bool, ReadError> {
        let ParsedNode::Element {
            tag, attributes, ..
        } = n
        else {
            return Ok(false);
        };
        let leaf = self.inline_leaf.get(tag.as_str()).copied();
        if leaf.is_some() && leaf == self.hard_break {
            code.push_text("\n");
            return Ok(true);
        }
        let Some(nt) = self
            .span_atom(tag, attributes)
            .or(leaf)
            .filter(|nt| Some(*nt) != self.hard_break)
        else {
            return Ok(false);
        };
        let Some(atom) = self.build_inline_leaf(nt, attributes, &self.marks_of(&code.around)?)?
        else {
            return Ok(false);
        };
        if is_stray(code.nt, &atom) {
            // The block is split here, which ends the line.
            code.line_break = false;
            code.begun = false;
            self.strays.set(true);
        } else {
            code.start_line();
            code.begun = true;
        }
        self.end_text(code)?;
        code.nodes.push(atom);
        Ok(true)
    }

    /// The marks inside the elements `around`, outermost first.
    fn marks_of(&self, around: &[&ParsedNode]) -> Result<Vec<Mark>, ReadError> {
        let mut marks = Vec::new();
        for n in around {
            if let ParsedNode::Element {
                tag, attributes, ..
            } = n
                && !self.inline_leaf.contains_key(tag.as_str())
                && let Some(inside) =
                    self.inline_marks(tag, attributes, &marks, &mut Inline::default())?
            {
                marks = inside;
            }
        }
        Ok(marks)
    }
}

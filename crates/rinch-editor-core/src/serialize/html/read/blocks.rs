//! The reader's block level: sibling nodes read as blocks, the loose inline
//! content between them as lines.

use super::*;

impl<'a> HtmlParser<'a> {
    pub(in crate::serialize::html) fn parse_blocks(
        &self,
        nodes: &[ParsedNode],
    ) -> Result<Vec<Node>, ReadError> {
        self.parse_block_refs(&refs(nodes), None, &[], LineEnd::Closed)
            .map(Parsed::into_blocks)
    }

    /// [`Self::parse_blocks`] for the whole markup read: the inline content
    /// it ends with is a line that ends as `end` says ([`LineEnd::Open`] when
    /// the text after a paste's caret continues it).
    pub(in crate::serialize) fn parse_fragment(
        &self,
        nodes: &[ParsedNode],
        end: LineEnd,
    ) -> Result<Vec<Node>, EditorError> {
        self.parse_block_refs(&refs(nodes), None, &[], end)
            .map(Parsed::into_blocks)
            .map_err(|e| *e)
    }

    /// Read sibling nodes as blocks. Inline content between blocks is a
    /// paragraph; a run of `<li>` with no list around it is a list, and a run
    /// of table parts with no `<table>` around it a table.
    ///
    /// This and the functions it calls back through are kept small on
    /// purpose: they recurse once per level of nesting, and an unoptimized
    /// build gives every local and temporary of a function its own stack
    /// slot for as long as the function runs. So a function on the way down
    /// does only what has to happen around the call that reads the level
    /// below, and hands the rest to a function that returns before it (as
    /// [`Self::element_read`] decides for [`Self::read_element`]). The
    /// stack a level costs is pinned by `the_depth_limit_reads_on_a_small_stack`
    /// ([`crate::serialize::html_tree::MAX_DEPTH`]).
    ///
    /// `active` are the marks of the inline elements around the nodes
    /// ([`Building::active`]): the blocks returned carry them already, so
    /// marks around nested blocks are put on once, at the innermost level
    /// (#1417), not once for each level.
    ///
    /// The inline content after the last block is a line that ends as `end`
    /// says.
    pub(in crate::serialize::html) fn parse_block_refs(
        &self,
        nodes: &[&ParsedNode],
        loose_as: LooseAs<'_>,
        active: &[Mark],
        end: LineEnd,
    ) -> Result<Parsed, ReadError> {
        let mut b = Building::inside(active);
        let mut i = 0;
        while i < nodes.len() {
            step();
            i = self.read_block(nodes, i, loose_as, &mut b)?;
        }
        self.finish_building(b, loose_as, end)
    }

    /// What `b` made, the line it ends with ending as `end` says.
    fn finish_building(
        &self,
        mut b: Building,
        loose_as: LooseAs<'_>,
        end: LineEnd,
    ) -> Result<Parsed, ReadError> {
        self.flush_line(&mut b.loose, &mut b.blocks, loose_as, end)?;
        if !b.blocks.is_empty() {
            b.blank.clear();
        }
        Ok(Parsed {
            blocks: b.blocks,
            blank: b.blank,
        })
    }

    /// Read `nodes[i]`, and the run of items or table parts it starts.
    /// Returns the index of the node after what was read.
    fn read_block(
        &self,
        nodes: &[&ParsedNode],
        i: usize,
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<usize, ReadError> {
        let n = nodes[i];
        match n {
            ParsedNode::Text(t) => self.read_loose_text(n, t, b)?,
            ParsedNode::Element {
                tag, attributes, ..
            } => {
                if is_dropped(tag) {
                    return Ok(i + 1);
                }
                if tag == "li" {
                    return self.read_bare_items(nodes, i, is_task_item(attributes), loose_as, b);
                }
                if self.tables.is_some() && is_table_part(tag) {
                    return self.read_bare_table_parts(nodes, i, loose_as, b);
                }
                self.read_element(n, loose_as, b)?;
            }
        }
        Ok(i + 1)
    }

    /// Text between blocks.
    fn read_loose_text(&self, n: &ParsedNode, t: &str, b: &mut Building) -> Result<(), ReadError> {
        if !t.trim().is_empty() {
            self.parse_inline(std::slice::from_ref(n), &b.active, &mut b.loose)?;
        } else if !b.loose.nodes.is_empty() {
            // Between two inline elements a browser shows this as one
            // space; before a block, as nothing.
            b.loose.space = Some(if t.contains('\u{a0}') {
                t.to_string()
            } else {
                " ".to_string()
            });
        } else if b.blocks.is_empty() && !t.is_empty() {
            b.blank.push(self.schema.text(t)?);
        }
        Ok(())
    }

    /// A list's items alone are what some sources put on the clipboard for a
    /// selection inside one list: a run of them is a bullet list, or a task
    /// list for task items.
    fn read_bare_items(
        &self,
        nodes: &[&ParsedNode],
        start: usize,
        tasks: bool,
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<usize, ReadError> {
        let mut end = start + 1;
        while nodes.get(end).is_some_and(|next| match next {
            ParsedNode::Text(t) => t.trim().is_empty(),
            ParsedNode::Element {
                tag, attributes, ..
            } => tag == "li" && is_task_item(attributes) == tasks,
        }) {
            end += 1;
        }
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        match self.block.get("ul") {
            Some(list) => {
                let list = self.build_list(list, &[], tasks, &nodes[start..end])?;
                self.push_blocks(b, [list]);
            }
            // A schema with no bullet list: the items' content.
            None => {
                for item in &nodes[start..end] {
                    if let ParsedNode::Element { children, .. } = item {
                        let blocks = self.parse_blocks(children)?;
                        self.push_blocks(b, blocks);
                    }
                }
            }
        }
        Ok(end)
    }

    /// A run of table parts with no `<table>` around them.
    fn read_bare_table_parts(
        &self,
        nodes: &[&ParsedNode],
        start: usize,
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<usize, ReadError> {
        let mut end = start + 1;
        while nodes.get(end).is_some_and(|next| match next {
            ParsedNode::Text(t) => t.trim().is_empty(),
            ParsedNode::Element { tag, .. } => is_table_part(tag) || is_dropped(tag),
        }) {
            end += 1;
        }
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        if let Some(tables) = &self.tables {
            let table = self.build_table(tables, &nodes[start..end], false)?;
            self.push_blocks(b, table);
        }
        Ok(end)
    }

    /// Read one element that is neither dropped, an `<li>` nor a table part.
    ///
    /// What to do with it is decided first ([`Self::element_read`]), so that
    /// this frame, which stays on the stack while the element's content is
    /// read, holds nothing but the choice.
    pub(in crate::serialize::html) fn read_element(
        &self,
        n: &ParsedNode,
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        let ParsedNode::Element {
            tag,
            attributes,
            children,
            ..
        } = n
        else {
            return Ok(());
        };
        match self.element_read(n, &b.active)? {
            ElementRead::Atom(nt) => self.read_atom(nt, attributes, loose_as, b),
            ElementRead::Table(tables) => self.read_table(tables, children, loose_as, b),
            ElementRead::AroundBlocks(nt) => {
                self.read_textblock_around_blocks(nt, tag, attributes, children, loose_as, b)
            }
            ElementRead::Block(nt) => {
                self.read_block_element(nt, tag, attributes, children, loose_as, b)
            }
            ElementRead::Code(code) => self.read_code_element(code, children, loose_as, b),
            ElementRead::Inline => {
                self.parse_inline(std::slice::from_ref(n), &b.active, &mut b.loose)
            }
            ElementRead::Marked(inside) => self.read_marked_blocks(inside, children, loose_as, b),
            ElementRead::Container => self.read_container(tag, children, loose_as, b),
        }
    }

    /// How [`Self::read_element`] reads the element `n`, inside the marks
    /// `active`.
    fn element_read(&self, n: &ParsedNode, active: &[Mark]) -> Result<ElementRead<'_>, ReadError> {
        let ParsedNode::Element {
            tag,
            attributes,
            holds_block,
            ..
        } = n
        else {
            return Ok(ElementRead::Inline);
        };
        if let Some(nt) = self.div_atom(tag, attributes) {
            return Ok(ElementRead::Atom(nt));
        }
        match self.block.get(tag.as_str()) {
            Some(nt) if nt.name() == "table" => {
                if let Some(tables) = &self.tables {
                    return Ok(ElementRead::Table(tables));
                }
            }
            Some(nt) if *holds_block && nt.is_textblock() && Some(*nt) != self.code_block => {
                return Ok(ElementRead::AroundBlocks(nt));
            }
            Some(nt) if !is_table_part(tag) => return Ok(ElementRead::Block(nt)),
            _ => {}
        }
        if let Some(code) = self.code_block
            && is_preformatted(tag, attributes)
        {
            return Ok(ElementRead::Code(code));
        }
        if !holds_block && !is_block_level(tag) {
            // Inline as far as anyone can tell: a known inline element,
            // or one the reader does not know (`<o:p>`, `<st1:place>`,
            // a custom element) that holds no block.
            return Ok(ElementRead::Inline);
        }
        if *holds_block
            && self.marks.contains_key(tag.as_str())
            && let Some(mark) = self.mark_for(tag, attributes)?
        {
            return Ok(ElementRead::Marked(with_mark(active, mark)));
        }
        if *holds_block
            && tag == "span"
            && let Some(inside) = self.span_marks(attributes, active)?
        {
            // A styled `<span>` around blocks colours them as it colours
            // text (#1462).
            return Ok(ElementRead::Marked(inside));
        }
        Ok(ElementRead::Container)
    }

    /// A block atom the writer wrote as a `<div>` (`embed`). What is inside
    /// it is an app's export fallback, not content.
    fn read_atom(
        &self,
        nt: &NodeType,
        attributes: &[(String, String)],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        let attrs = Attrs::from_iter(self.data_attr_pairs(nt, attributes));
        let atom = self.make_node(nt, attrs, Fragment::empty())?;
        self.push_blocks(b, [atom]);
        Ok(())
    }

    /// A `<table>`.
    fn read_table(
        &self,
        tables: &TableTypes<'a>,
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        let table = self.build_table(tables, &refs(children), true)?;
        self.push_blocks(b, table);
        Ok(())
    }

    /// An element the schema has a block for.
    fn read_block_element(
        &self,
        nt: &NodeType,
        tag: &str,
        attributes: &[(String, String)],
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        let block = self.build_block(nt, tag, attributes, children)?;
        self.push_blocks(b, [block]);
        Ok(())
    }

    /// What VS Code copies: a `<div style="white-space: pre">` of one
    /// `<div>` per line. A code block keeps its lines and their indentation,
    /// which paragraphs would not.
    fn read_code_element(
        &self,
        code: &NodeType,
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        // A container taken as code: its attributes are not the block's.
        let block = self.build_code_block(code, Attrs::new(), children)?;
        self.push_blocks(b, [block]);
        Ok(())
    }

    /// A heading (say) around blocks. Its blocks stay blocks, in the order
    /// they are written, and the inline content between them is headings.
    fn read_textblock_around_blocks(
        &self,
        nt: &NodeType,
        tag: &str,
        attributes: &[(String, String)],
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        let attrs = self.textblock_attrs(nt, tag, attributes);
        // The element's data attributes are one block's: where it holds blocks,
        // none of what comes apart takes them (they would be on several).
        let apart = without_data_attrs(&attrs);
        let inner = self.parse_block_refs(
            &refs(children),
            Some((nt, &apart)),
            &b.active,
            LineEnd::Closed,
        )?;
        self.add_textblock_around_blocks(nt, attrs, inner, b)
    }

    /// Add what [`Self::read_textblock_around_blocks`] read: the blocks, or
    /// the textblock itself when it held none after all.
    fn add_textblock_around_blocks(
        &self,
        nt: &NodeType,
        attrs: Attrs,
        inner: Parsed,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        if inner.blocks.is_empty() {
            let block = self.make_node(nt, attrs, inline_fragment(inner.blank))?;
            self.push_blocks(b, [block]);
        } else {
            // Marked by `parse_block_refs` already.
            b.blocks.extend(inner.blocks);
        }
        Ok(())
    }

    /// Add blocks that are not made of `b`'s own inline content: what is in
    /// them is inside the inline elements `b` is being read inside.
    fn push_blocks(&self, b: &mut Building, blocks: impl IntoIterator<Item = Node>) {
        for block in blocks {
            let marked = b
                .active
                .iter()
                .fold(block, |block, mark| with_mark_inside(&block, mark));
            b.blocks.push(marked);
        }
    }

    /// Read `children` where their parent stands: for an inline element
    /// that holds a block. As in a browser, the element ends no line: its
    /// inline content is on the line of what comes before it and after it,
    /// and only the blocks inside it are lines of their own.
    fn read_children(
        &self,
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        let refs = refs(children);
        let mut i = 0;
        while i < refs.len() {
            step();
            i = self.read_block(&refs, i, loose_as, b)?;
        }
        Ok(())
    }

    /// A mark around blocks (`<a href><h3>…</h3><p>…</p></a>`, a card that
    /// is one link, or a `<span style>`): the blocks stay blocks, and the
    /// marks `inside` (the element's, with those around it) go on the inline
    /// content inside them and beside them.
    pub(in crate::serialize::html) fn read_marked_blocks(
        &self,
        inside: Vec<Mark>,
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        let outside = std::mem::replace(&mut b.active, inside);
        let read = self.read_children(children, loose_as, b);
        b.active = outside;
        read
    }

    /// An element that is a line of its own and holds no block: the line
    /// before it ends there (`a<div></div>b` is two lines in a browser).
    /// It is a line itself when the text it holds directly is more than
    /// ASCII whitespace (a non-breaking space, which a browser gives a line
    /// box); one that is empty, or holds only whitespace that collapses, is
    /// none. Whitespace inside an inline element in it is content, and
    /// makes a paragraph (`<div><span> </span></div>`; a browser shows no
    /// line for that).
    pub(in crate::serialize::html) fn end_line(
        &self,
        blank: Vec<Node>,
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        let shown = blank.iter().any(|node| {
            node.text()
                .is_some_and(|t| t.chars().any(|c| !c.is_ascii_whitespace()))
        });
        if shown {
            for node in blank {
                self.push_inline(&mut b.loose, node)?;
            }
            self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        }
        Ok(())
    }

    /// A container (div, section, …), or any other element around blocks:
    /// the `<b style="font-weight:normal">` Google Docs wraps everything it
    /// copies in, Word's `<w:sdt>`, Sheets' `<google-sheets-html-origin>`.
    fn read_container(
        &self,
        tag: &str,
        children: &[ParsedNode],
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        if !is_block_level(tag) {
            return self.read_children(children, loose_as, b);
        }
        let inner = self.parse_block_refs(&refs(children), loose_as, &b.active, LineEnd::Closed)?;
        self.add_container(inner, loose_as, b)
    }

    /// Add what [`Self::read_container`] read of a block-level container.
    fn add_container(
        &self,
        inner: Parsed,
        loose_as: LooseAs<'_>,
        b: &mut Building,
    ) -> Result<(), ReadError> {
        if inner.blocks.is_empty() {
            return self.end_line(inner.blank, loose_as, b);
        }
        self.flush_loose(&mut b.loose, &mut b.blocks, loose_as)?;
        // Marked by `parse_block_refs` already.
        b.blocks.extend(inner.blocks);
        Ok(())
    }

    /// Flush accumulated inline content as a block: a paragraph, or what
    /// `loose_as` says. A block or the end of an element ends the line, so
    /// its last `<br>` makes no line ([`drop_line_end_break`]).
    fn flush_loose(
        &self,
        loose: &mut Inline,
        blocks: &mut Vec<Node>,
        loose_as: LooseAs<'_>,
    ) -> Result<(), ReadError> {
        self.flush_line(loose, blocks, loose_as, LineEnd::Closed)
    }

    /// [`Self::flush_loose`] for a line that ends as `end` says.
    fn flush_line(
        &self,
        loose: &mut Inline,
        blocks: &mut Vec<Node>,
        loose_as: LooseAs<'_>,
        end: LineEnd,
    ) -> Result<(), ReadError> {
        let mut loose = std::mem::take(loose);
        if loose.nodes.is_empty() {
            return Ok(());
        }
        drop_line_end_break(&mut loose.nodes, self.hard_break, end);
        let content = inline_fragment(loose.nodes);
        let (nt, attrs) = match loose_as {
            Some((nt, attrs)) => (nt, attrs.clone()),
            None => (self.paragraph, Attrs::new()),
        };
        blocks.push(self.make_node(nt, attrs, content)?);
        Ok(())
    }
}

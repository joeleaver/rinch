//! The reader's building steps: textblocks, containers, lists and task markers.

use super::*;

impl<'a> MdBuilder<'a> {
    pub(super) fn open_inline(&mut self, type_name: &'static str, attrs: Attrs, is_code: bool) {
        self.inline = Some(TextBlock {
            type_name,
            attrs,
            content: Vec::new(),
            pending: None,
            is_code,
        });
    }

    pub(super) fn ensure_inline(&mut self) {
        if self.inline.is_none() {
            self.open_inline("paragraph", Attrs::new(), false);
        }
    }

    pub(super) fn flush_inline(&mut self) -> Result<(), MarkdownError> {
        self.close_html_marks()?;
        let Some(mut tb) = self.inline.take() else {
            return Ok(());
        };
        tb.flush_pending();
        let content = if tb.is_code {
            let mut text = String::new();
            for n in &tb.content {
                text.push_str(n.text().unwrap_or(""));
            }
            // pulldown appends a trailing newline to code blocks.
            if text.ends_with('\n') {
                text.pop();
            }
            if text.is_empty() {
                Fragment::empty()
            } else {
                Fragment::from_node(self.schema.text(&text)?)
            }
        } else {
            Fragment::from_children(tb.content)
        };
        let node = self.make_node(tb.type_name, tb.attrs, content)?;
        self.top_mut().children.push(node);
        Ok(())
    }

    pub(super) fn push_container(&mut self, type_name: &'static str, attrs: Attrs) {
        self.containers
            .push(Container::new(type_name, attrs, self.range.start));
    }

    pub(super) fn pop_container(&mut self) -> Result<(), MarkdownError> {
        // Never pop the root doc container.
        if self.containers.len() <= 1 {
            return Ok(());
        }
        let mut c = self.containers.pop().expect("non-root container");
        let task = if c.type_name == "list_item" {
            match c.task.clone() {
                // `- [ ]` with nothing after it on its line: a marker when it
                // is the whole first paragraph, which is then not content.
                Some(t) if t.bare => {
                    let text = self.source.get(t.range.clone());
                    let is_marker = c.children.first().is_some_and(|b| {
                        b.type_name() == "paragraph"
                            && b.child_count() == 1
                            && b.child(0).marks().is_empty()
                            && b.child(0).text().is_some()
                            && b.child(0).text() == text
                    });
                    if is_marker {
                        c.children.remove(0);
                        Some(t)
                    } else {
                        None
                    }
                }
                task => task,
            }
        } else {
            None
        };
        let is_item = c.type_name == "list_item";
        if let Some(t) = &task {
            self.kept_markers.insert(t.range.start, t.range.end);
        }
        let node = self.build_container(c)?;
        let parent = self.top_mut();
        parent.children.push(node);
        if is_item {
            parent.item_tasks.push(task);
        }
        Ok(())
    }

    /// Close a list. A bullet list whose items all start with a task marker
    /// is a `task_list`; a marker anywhere else is refused when strict, and
    /// kept as the text it was when lenient.
    pub(super) fn pop_list(&mut self) -> Result<(), MarkdownError> {
        let is_list = self
            .containers
            .last()
            .is_some_and(|c| matches!(c.type_name, "bullet_list" | "ordered_list"));
        if !is_list || self.containers.len() <= 1 {
            return self.pop_container();
        }
        let mut c = self.containers.pop().expect("a list");
        let tasks = std::mem::take(&mut c.item_tasks);
        let all = c.type_name == "bullet_list"
            && !c.children.is_empty()
            && tasks.len() == c.children.len()
            && tasks.iter().all(Option::is_some)
            && self.schema.node_type("task_list").is_some()
            && self.schema.node_type("task_item").is_some();
        let node = if all {
            let mut items = Vec::with_capacity(c.children.len());
            for (item, task) in c.children.iter().zip(&tasks) {
                let checked = task.as_ref().is_some_and(|t| t.checked);
                let attrs = Attrs::from_iter([("checked", AttrValue::Bool(checked))]);
                items.push(self.make_node("task_item", attrs, item.content().clone())?);
            }
            self.make_node("task_list", Attrs::new(), Fragment::from_children(items))?
        } else {
            for (item, task) in c.children.iter_mut().zip(&tasks) {
                if let Some(task) = task {
                    self.refuse_at(Construct::TaskList, task.range.clone())?;
                    let text = self.source.get(task.range.clone()).unwrap_or("[ ]");
                    *item = self.with_marker_text(item, text, task.bare)?;
                }
            }
            self.build_container(c)?
        };
        self.top_mut().children.push(node);
        Ok(())
    }

    /// `item` with a task marker's `text` put back at the start of its first
    /// paragraph (a new paragraph, if it starts with another block), as the
    /// parse without task lists read it.
    pub(super) fn with_marker_text(
        &self,
        item: &Node,
        text: &str,
        bare: bool,
    ) -> Result<Node, EditorError> {
        let mut blocks: Vec<Node> = item.content().children().to_vec();
        // A bare marker was a paragraph of its own.
        let first_para = blocks
            .first()
            .filter(|b| b.type_name() == "paragraph" && !(bare && b.child_count() > 0));
        let para = match first_para {
            Some(para) => {
                let mut inline: Vec<Node> = para.content().children().to_vec();
                match inline.first() {
                    Some(t) if t.is_text() && t.marks().is_empty() => {
                        let joined = format!("{text} {}", t.text().unwrap_or(""));
                        inline[0] = self.schema.text(&joined)?;
                    }
                    Some(_) => inline.insert(0, self.schema.text(&format!("{text} "))?),
                    None => inline.push(self.schema.text(text)?),
                }
                let para = Node::new_branch(
                    para.node_type().clone(),
                    para.attrs().clone(),
                    Fragment::from_children(inline),
                );
                blocks.remove(0);
                para
            }
            None => self.make_node(
                "paragraph",
                Attrs::new(),
                Fragment::from_node(self.schema.text(text)?),
            )?,
        };
        blocks.insert(0, para);
        Ok(Node::new_branch(
            item.node_type().clone(),
            item.attrs().clone(),
            Fragment::from_children(blocks),
        ))
    }

    /// The first event inside a list item decides whether the marker found
    /// in the source when it opened is one: pulldown emits a
    /// `TaskListMarker` for it, or (when another block follows it) consumes
    /// it silently, so that the first event starts after it. Text starting
    /// at the marker (`- [ ]` with nothing after it) means it is not one.
    pub(super) fn settle_task_marker(&mut self, event: &Event<'_>) {
        let start = self.range.start;
        let Some(item) = self.containers.last_mut() else {
            return;
        };
        if item.type_name != "list_item" || item.task_settled {
            return;
        }
        item.task_settled = true;
        let Some(task) = &item.task else {
            return;
        };
        let confirmed = match event {
            // An item's first event can only be its own marker (pulldown
            // reports it from the whitespace before `[`, when a tab is there).
            Event::TaskListMarker(_) => true,
            // Decided when the item closes, by its first paragraph.
            _ if task.bare => true,
            _ => start >= task.range.end,
        };
        if !confirmed {
            item.task = None;
        }
    }

    /// A `TaskListMarker` event belongs to the innermost open item it falls
    /// in. That item has normally found it in its source already
    /// ([`task_marker_at`]); a marker the scan does not know is taken from the
    /// event, so the text pulldown consumed for it is never lost.
    ///
    /// An event for a marker an item already closed has kept is that item's,
    /// and skipped. pulldown consumes the marker of an item that holds an
    /// HTML block (`- [ ] <br>`) with no event, and can report it later, in
    /// a following item's paragraph, when the list is loose (#3553): taken by
    /// the open item that contains the list, it was refused as a task marker
    /// outside a task list, and read back as `[ ] ` before that item's text.
    pub(super) fn claim_task_marker(&mut self, checked: bool) -> Result<(), MarkdownError> {
        let range = self.range.clone();
        let kept = self
            .kept_markers
            .range(..range.end)
            .next_back()
            .is_some_and(|(_, &end)| end > range.start);
        if kept || self.claim_flat_marker(range.clone())? {
            return Ok(());
        }
        let owner = self
            .containers
            .iter_mut()
            .rev()
            .find(|c| c.type_name == "list_item" && c.start <= range.start);
        if let Some(item) = owner
            && item.task.as_ref().is_none_or(|t| t.bare)
        {
            item.task = Some(TaskMarker {
                checked,
                range,
                bare: false,
            });
        }
        Ok(())
    }

    /// Append an inline node, merging it into the previous text node when both
    /// carry the same marks (pulldown splits text at escapes and entities).
    pub(super) fn push_inline_node(&mut self, node: Node) {
        if self.link_carried.is_some() && node.marks().iter().any(|m| m.type_name() == "link") {
            self.link_carried = Some(true);
        }
        self.ensure_inline();
        let tb = self.inline.as_mut().expect("inline open");
        if node.is_text() {
            if let Some((last, text)) = &mut tb.pending
                && last.same_markup(&node)
            {
                text.push_str(node.text().unwrap_or(""));
                return;
            }
            tb.flush_pending();
            let text = node.text().unwrap_or("").to_string();
            tb.pending = Some((node, text));
            return;
        }
        tb.flush_pending();
        tb.content.push(node);
    }

    pub(super) fn push_text(&mut self, t: &str) -> Result<(), MarkdownError> {
        if self.html_block.is_some() {
            // pulldown emits an empty-range space at the start of an HTML
            // block that follows a task marker (`- [ ] <br>`); the block's
            // own content arrives as `Html`.
            return Ok(());
        }
        if let Some((_, _, alt)) = &mut self.image {
            alt.push_str(t);
            return Ok(());
        }
        if t.is_empty() {
            return Ok(());
        }
        let node = self.schema.text_with_marks(t, self.marks.clone())?;
        self.push_inline_node(node);
        Ok(())
    }

    pub(super) fn push_code(&mut self, t: &str) -> Result<(), MarkdownError> {
        if let Some((_, _, alt)) = &mut self.image {
            alt.push_str(t);
            return Ok(());
        }
        if t.is_empty() {
            return Ok(());
        }
        let marks = match self.schema.mark_type("code") {
            Some(mt) => {
                Mark::new(mt.clone(), mt.compute_attrs(&Attrs::new())?).add_to_set(&self.marks)
            }
            None => {
                self.refuse(Construct::UnsupportedMark)?;
                self.marks.clone()
            }
        };
        // Code excludes the link mark, so the code of `[a `c`](url)` loses its
        // link, as a link's `<code>` does in HTML (#3524, #3507). Formatting
        // marks code excludes (`**`c`**`) are not refused: code text is plain
        // in the document, the same in both paths, and no `href` is lost.
        if self
            .marks
            .iter()
            .any(|m| m.type_name() == "link" && !marks.contains(m))
        {
            self.refuse(Construct::Other)?;
        }
        let node = self.schema.text_with_marks(t, marks)?;
        self.push_inline_node(node);
        Ok(())
    }

    pub(super) fn push_hard_break(&mut self) -> Result<(), MarkdownError> {
        if self.image.is_some() {
            return Ok(());
        }
        let node = self.make_node("hard_break", Attrs::new(), Fragment::empty())?;
        self.push_inline_node(node);
        Ok(())
    }

    pub(super) fn push_rule(&mut self) -> Result<(), MarkdownError> {
        self.flush_inline()?;
        let hr = self.make_node("horizontal_rule", Attrs::new(), Fragment::empty())?;
        self.top_mut().children.push(hr);
        Ok(())
    }

    pub(super) fn push_image(
        &mut self,
        src: &str,
        title: &str,
        alt: &str,
    ) -> Result<(), MarkdownError> {
        let mut pairs: Vec<(&str, AttrValue)> = vec![("src", AttrValue::from(src.to_string()))];
        if !alt.is_empty() {
            pairs.push(("alt", AttrValue::from(alt.to_string())));
        }
        if !title.is_empty() {
            pairs.push(("title", AttrValue::from(title.to_string())));
        }
        let img = self.make_node("image", Attrs::from_iter(pairs), Fragment::empty())?;
        let img = if self.marks.is_empty() {
            img
        } else {
            img.with_marks(self.marks.clone())
        };
        self.push_inline_node(img);
        Ok(())
    }

    /// Add a mark Markdown syntax asked for; strict refuses one the schema lacks.
    pub(super) fn add_md_mark(&mut self, name: &str, attrs: Attrs) -> Result<(), MarkdownError> {
        if let Some(mt) = self.schema.mark_type(name) {
            let mark = Mark::new(mt.clone(), mt.compute_attrs(&attrs)?);
            self.marks = mark.add_to_set(&self.marks);
            Ok(())
        } else {
            self.refuse(Construct::UnsupportedMark)
        }
    }

    pub(super) fn remove_mark(&mut self, name: &str) {
        self.marks.retain(|m| m.type_name() != name);
    }

    pub(super) fn top_mut(&mut self) -> &mut Container {
        self.containers.last_mut().expect("doc container")
    }

    pub(super) fn build_container(&self, c: Container) -> Result<Node, EditorError> {
        match c.type_name {
            "blockquote" | "list_item" | "table_cell" | "table_header_cell" => {
                let children = self.ensure_block_plus(c.children)?;
                self.make_node(c.type_name, c.attrs, Fragment::from_children(children))
            }
            "bullet_list" | "ordered_list" => {
                let items = if c.children.is_empty() {
                    vec![self.empty_list_item()?]
                } else {
                    c.children
                };
                self.make_node(c.type_name, c.attrs, Fragment::from_children(items))
            }
            _ => self.make_node(c.type_name, c.attrs, Fragment::from_children(c.children)),
        }
    }

    pub(super) fn ensure_block_plus(
        &self,
        mut blocks: Vec<Node>,
    ) -> Result<Vec<Node>, EditorError> {
        if blocks.is_empty() {
            blocks.push(self.make_node("paragraph", Attrs::new(), Fragment::empty())?);
        }
        Ok(blocks)
    }

    pub(super) fn empty_list_item(&self) -> Result<Node, EditorError> {
        let para = self.make_node("paragraph", Attrs::new(), Fragment::empty())?;
        self.make_node("list_item", Attrs::new(), Fragment::from_node(para))
    }

    pub(super) fn make_node(
        &self,
        type_name: &str,
        attrs: Attrs,
        content: Fragment,
    ) -> Result<Node, EditorError> {
        let nt = self
            .schema
            .node_type(type_name)
            .ok_or_else(|| EditorError::UnknownNodeType(type_name.to_string()))?;
        let attrs = nt.compute_attrs(&attrs)?;
        Ok(Node::new_branch(nt.clone(), attrs, content))
    }
}

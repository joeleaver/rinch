//! Lists: `<ul>`, `<ol>`, task lists, and a run of `<li>` with no list around
//! it.

use super::*;

/// What a child of a list is to [`HtmlParser::list_item_contents`].
enum ListChild<'n> {
    /// An `<li>`: its attributes and children.
    Item(&'n [(String, String)], &'n [ParsedNode]),
    /// Whitespace.
    Blank,
    /// A `<ul>` or `<ol>`.
    List,
    /// A run of other children, which ends before the index given.
    Run(usize),
}

impl<'n> ListChild<'n> {
    /// What `children[i]` starts.
    fn of(children: &[&'n ParsedNode], i: usize) -> Self {
        match children[i] {
            ParsedNode::Element {
                tag,
                attributes,
                children,
                ..
            } if tag == "li" => ListChild::Item(attributes, children),
            ParsedNode::Text(t) if t.trim().is_empty() => ListChild::Blank,
            ParsedNode::Element { tag, .. } if tag == "ul" || tag == "ol" => ListChild::List,
            _ => {
                let mut end = i + 1;
                while children.get(end).is_some_and(|next| {
                    !matches!(next, ParsedNode::Element { tag, .. }
                        if tag == "li" || tag == "ul" || tag == "ol")
                }) {
                    end += 1;
                }
                ListChild::Run(end)
            }
        }
    }
}

impl<'a> HtmlParser<'a> {
    /// A `<ul>` or `<ol>`.
    pub(in crate::serialize::html) fn build_list_element(
        &self,
        nt: &NodeType,
        attributes: &[(String, String)],
        children: &[ParsedNode],
    ) -> Result<Node, ReadError> {
        let items = self.list_item_contents(&refs(children))?;
        self.list_of(nt, attributes, is_task_list(attributes), items)
    }

    /// A list of type `nt` (a task list when `tasks` and the schema has one)
    /// from the children of a `<ul>` / `<ol>`, or from a run of bare `<li>`.
    pub(in crate::serialize::html) fn build_list(
        &self,
        nt: &NodeType,
        attributes: &[(String, String)],
        tasks: bool,
        children: &[&ParsedNode],
    ) -> Result<Node, ReadError> {
        let items = self.list_item_contents(children)?;
        self.list_of(nt, attributes, tasks, items)
    }

    /// The list [`Self::build_list`] makes of the items read.
    fn list_of(
        &self,
        nt: &NodeType,
        attributes: &[(String, String)],
        tasks: bool,
        contents: Vec<(Vec<Node>, bool)>,
    ) -> Result<Node, ReadError> {
        if tasks
            && nt.name() == "bullet_list"
            && let (Some(list), Some(item)) = (
                self.schema.node_type("task_list"),
                self.schema.node_type("task_item"),
            )
        {
            let mut items = Vec::new();
            for (inner, checked) in contents {
                let attrs = Attrs::from_iter([("checked", AttrValue::Bool(checked))]);
                items.push(self.make_node(item, attrs, Fragment::from_children(inner))?);
            }
            if items.is_empty() {
                // Unchecked, said as an item that is read says it, so that
                // the list reads back equal to itself.
                let para = self.make_node(self.paragraph, Attrs::new(), Fragment::empty())?;
                let attrs = Attrs::from_iter([("checked", AttrValue::Bool(false))]);
                items.push(self.make_node(item, attrs, Fragment::from_node(para))?);
            }
            return self.make_node(list, Attrs::new(), Fragment::from_children(items));
        }
        let mut items = Vec::new();
        for (inner, _) in contents {
            items.push(self.make_node(
                self.list_item,
                Attrs::new(),
                Fragment::from_children(inner),
            )?);
        }
        if items.is_empty() {
            items.push(self.empty_list_item()?);
        }
        let attrs = if nt.name() == "ordered_list" {
            // HTML's integer rules, as `ol.start` reads it (#1164).
            let start = attr(attributes, "start")
                .and_then(parse_html_integer)
                .map_or(1, i64::from);
            Attrs::from_iter([("start", AttrValue::Int(start))])
        } else {
            Attrs::new()
        };
        self.make_node(nt, attrs, Fragment::from_children(items))
    }

    /// The content of each item of a list whose element children are
    /// `children`, with whether the item says `data-checked="true"`.
    ///
    /// An `<li>` is an item. A list directly inside the list — which is how
    /// Google Docs writes a nested list, `<ul><li>a</li><ul><li>b</li></ul></ul>`,
    /// and what browsers build from it — goes under the item before it
    /// (ProseMirror's list normalisation), or in an item of its own when it
    /// comes first. A run of other children is read as blocks, and each
    /// block is an item (#1446): inline children side by side are one item
    /// (they are one line in a browser), and an inline element holding a
    /// block ends no line there, as anywhere. Nothing in a list is dropped
    /// for not being an `<li>`.
    fn list_item_contents(
        &self,
        children: &[&ParsedNode],
    ) -> Result<Vec<(Vec<Node>, bool)>, ReadError> {
        let mut items: Vec<(Vec<Node>, bool)> = Vec::new();
        let mut i = 0;
        while i < children.len() {
            step();
            i = match ListChild::of(children, i) {
                ListChild::Item(attributes, inner) => {
                    self.read_list_item(attributes, inner, &mut items)?;
                    i + 1
                }
                ListChild::Blank => i + 1,
                ListChild::List => {
                    self.read_nested_list(&children[i..=i], &mut items)?;
                    i + 1
                }
                ListChild::Run(end) => {
                    self.read_list_run(&children[i..end], &mut items)?;
                    end
                }
            };
        }
        Ok(items)
    }

    /// An `<li>`.
    fn read_list_item(
        &self,
        attributes: &[(String, String)],
        children: &[ParsedNode],
        items: &mut Vec<(Vec<Node>, bool)>,
    ) -> Result<(), ReadError> {
        let checked = attr(attributes, TASK_CHECKED).is_some_and(|v| v.trim() == "true");
        let blocks = self.parse_blocks(children)?;
        items.push((self.ensure_block_plus(blocks)?, checked));
        Ok(())
    }

    /// A list directly inside the list: under the item before it.
    fn read_nested_list(
        &self,
        list: &[&ParsedNode],
        items: &mut Vec<(Vec<Node>, bool)>,
    ) -> Result<(), ReadError> {
        let blocks = self
            .parse_block_refs(list, None, &[], LineEnd::Closed)?
            .blocks;
        match items.last_mut() {
            Some((last, _)) => last.extend(blocks),
            None if !blocks.is_empty() => items.push((blocks, false)),
            None => {}
        }
        Ok(())
    }

    /// A run of children that are neither items nor lists is read as the
    /// content it is, and each of its lines is an item (#1446):
    /// `a<b>b<p>c</p></b>` is the lines `ab` and `c`, as a browser lays them
    /// out.
    fn read_list_run(
        &self,
        run: &[&ParsedNode],
        items: &mut Vec<(Vec<Node>, bool)>,
    ) -> Result<(), ReadError> {
        let blocks = self
            .parse_block_refs(run, None, &[], LineEnd::Closed)?
            .blocks;
        items.extend(blocks.into_iter().map(|block| (vec![block], false)));
        Ok(())
    }

    fn empty_list_item(&self) -> Result<Node, ReadError> {
        let para = self.make_node(self.paragraph, Attrs::new(), Fragment::empty())?;
        self.make_node(self.list_item, Attrs::new(), Fragment::from_node(para))
    }
}

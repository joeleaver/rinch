//! Paste-in: the reader, which maps the tree [`crate::serialize::html_tree`] builds
//! onto the schema's nodes and marks (a whitelist). Its entry points are in
//! `html_slice`.
//!
//! Blocks are read in [`blocks`], lists in [`lists`], tables in [`tables`] and
//! inline content in [`inline`]; this module holds the reader's state and the
//! blocks it builds whole.

mod blocks;
mod inline;
mod lists;
mod span_style;
mod tables;

pub(in crate::serialize::html) use inline::*;
use span_style::*;

use super::*;

/// Which data attributes the HTML reader keeps on a node whose spec keeps
/// them ([`NodeSpec::data_attrs`]).
///
/// [`NodeSpec::data_attrs`]: crate::schema::NodeSpec::data_attrs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::serialize) enum DataAttrSource {
    /// Every app data attribute ([`slice_from_html`]: a load, an import).
    Any,
    /// Only on an element rinch's copy-out marked ([`CLIPBOARD_MARK`]): the
    /// default paste ([`slice_from_pasted_html`]).
    MarkedOnly,
}

// The entry points (`slice_from_html` and the paste readers) are in
// `html_slice`; the reader they drive follows.

/// The schema's table node types, when it has all four.
pub(in crate::serialize::html) struct TableTypes<'a> {
    pub(in crate::serialize::html) table: &'a NodeType,
    pub(in crate::serialize::html) row: &'a NodeType,
    pub(in crate::serialize::html) cell: &'a NodeType,
    pub(in crate::serialize::html) header: &'a NodeType,
}

/// Holds the schema and the reverse tag→type lookup tables, built once per parse.
pub(in crate::serialize) struct HtmlParser<'a> {
    pub(in crate::serialize::html) schema: &'a Schema,
    /// Block-level HTML tag → node type (`p`→paragraph, `h1`→heading, …).
    pub(in crate::serialize::html) block: HashMap<&'a str, &'a NodeType>,
    /// Inline-leaf HTML tag → node type (`img`→image, `br`→hard_break).
    pub(in crate::serialize::html) inline_leaf: HashMap<&'a str, &'a NodeType>,
    /// Inline HTML tag → mark type (`strong`/`b`→bold, `a`→link, `mark`→highlight, …).
    pub(in crate::serialize::html) marks: HashMap<&'a str, &'a MarkType>,
    /// The mark types an app shows as a `<span>`, by name.
    pub(in crate::serialize::html) span_marks: Vec<&'a MarkType>,
    pub(in crate::serialize::html) paragraph: &'a NodeType,
    pub(in crate::serialize::html) list_item: &'a NodeType,
    pub(in crate::serialize::html) tables: Option<TableTypes<'a>>,
    pub(in crate::serialize::html) code_block: Option<&'a NodeType>,
    pub(in crate::serialize::html) hard_break: Option<&'a NodeType>,
    /// Which data attributes a node that keeps them takes from an element.
    pub(in crate::serialize) data_attrs: DataAttrSource,
}

/// The reader's error: an [`EditorError`] (a schema that cannot hold what is
/// read), boxed. The reader recurses once or more per level of nesting, and
/// an unoptimized build keeps a slot for every `Result` and every `?` of a
/// function on the stack for as long as the function runs: a bare
/// `EditorError` (72 bytes) made each of those 72 bytes, a box makes them 8,
/// which halves what a level of nesting costs (#3397). An error is rare and
/// ends the read, so where it lives costs nothing that matters.
pub(in crate::serialize::html) type ReadError = Box<EditorError>;

/// The textblock that inline content between blocks becomes: a paragraph
/// (`None`), or the heading (say) whose element holds the blocks.
pub(in crate::serialize::html) type LooseAs<'w> = Option<(&'w NodeType, &'w Attrs)>;

/// Inline content being gathered.
#[derive(Default)]
pub(in crate::serialize) struct Inline {
    pub(in crate::serialize) nodes: Vec<Node>,
    /// Whitespace met between two inline elements at block level; it is
    /// content only if more inline content follows it.
    pub(in crate::serialize::html) space: Option<String>,
    /// A `<wbr>` came after the last node. Chrome draws a `<wbr>` after a
    /// block's last `<br>` as content of a line of its own, so that `<br>`
    /// is no longer the line end a browser draws no line for (#3103):
    /// `<p>a<br><wbr></p>` is two lines, as `<p>a<br>b</p>` is.
    pub(in crate::serialize) wbr_after: bool,
}

/// The blocks [`HtmlParser::parse_block_refs`] is making of some nodes.
#[derive(Default)]
pub(in crate::serialize::html) struct Building {
    pub(in crate::serialize::html) blocks: Vec<Node>,
    /// Inline content since the last block.
    pub(in crate::serialize::html) loose: Inline,
    /// The marks of the inline elements these nodes are inside, when one of
    /// them holds a block ([`HtmlParser::read_marked_blocks`]).
    pub(in crate::serialize::html) active: Vec<Mark>,
    /// See [`Parsed::blank`].
    pub(in crate::serialize::html) blank: Vec<Node>,
}

/// What [`HtmlParser::parse_block_refs`] made of some nodes.
pub(in crate::serialize::html) struct Parsed {
    pub(in crate::serialize::html) blocks: Vec<Node>,
    /// When there are no blocks: the whitespace the nodes hold directly,
    /// which is the content of the line they are when a browser shows it
    /// (`<div>&nbsp;</div>`; see [`HtmlParser::end_line`]).
    pub(in crate::serialize::html) blank: Vec<Node>,
}

impl Building {
    /// Nothing built yet, inside the marks `active`.
    pub(in crate::serialize::html) fn inside(active: &[Mark]) -> Self {
        Building {
            active: active.to_vec(),
            ..Building::default()
        }
    }
}

impl Parsed {
    pub(in crate::serialize::html) fn into_blocks(self) -> Vec<Node> {
        self.blocks
    }
}

/// How [`HtmlParser::read_element`] reads an element.
pub(in crate::serialize::html) enum ElementRead<'p> {
    /// A block atom written as a `<div>`.
    Atom(&'p NodeType),
    /// A `<table>`, in a schema that has tables.
    Table(&'p TableTypes<'p>),
    /// A textblock element that holds blocks.
    AroundBlocks(&'p NodeType),
    /// Any other element the schema has a block for.
    Block(&'p NodeType),
    /// A preformatted container, read as a code block.
    Code(&'p NodeType),
    /// Inline content.
    Inline,
    /// An inline element around blocks: the marks inside it.
    Marked(Vec<Mark>),
    /// A container, or an element the reader has nothing for, around blocks.
    Container,
}

/// `nodes` as the references the block readers take.
pub(in crate::serialize::html) fn refs(nodes: &[ParsedNode]) -> Vec<&ParsedNode> {
    nodes.iter().collect()
}

impl<'a> HtmlParser<'a> {
    pub(in crate::serialize) fn new(schema: &'a Schema) -> Result<Self, EditorError> {
        let mut block = HashMap::new();
        let mut inline_leaf = HashMap::new();
        for (name, spec) in &schema.nodes {
            let nt = schema.node_type(name).expect("compiled node type");
            for tag in &spec.parse_html_tags {
                if nt.is_inline() && nt.is_leaf() {
                    inline_leaf.insert(tag.as_str(), nt);
                } else if nt.is_block() {
                    block.insert(tag.as_str(), nt);
                }
            }
        }
        let mut marks = HashMap::new();
        for (name, spec) in &schema.marks {
            let mt = schema.mark_type(name).expect("compiled mark type");
            for tag in &spec.parse_html_tags {
                marks.insert(tag.as_str(), mt);
            }
        }
        let mut span_marks: Vec<&MarkType> = schema
            .marks
            .iter()
            .filter(|(_, spec)| spec.span.is_some())
            .filter_map(|(name, _)| schema.mark_type(name))
            .collect();
        span_marks.sort_by_key(|mt| mt.name());
        let paragraph = schema
            .node_type("paragraph")
            .ok_or_else(|| EditorError::HtmlParse("schema has no 'paragraph' type".into()))?;
        let list_item = schema
            .node_type("list_item")
            .ok_or_else(|| EditorError::HtmlParse("schema has no 'list_item' type".into()))?;
        let tables = match (
            schema.node_type("table"),
            schema.node_type("table_row"),
            schema.node_type("table_cell"),
            schema.node_type("table_header_cell"),
        ) {
            (Some(table), Some(row), Some(cell), Some(header)) => Some(TableTypes {
                table,
                row,
                cell,
                header,
            }),
            _ => None,
        };
        let hard_break = schema
            .node_type("hard_break")
            .filter(|nt| nt.is_inline() && nt.is_leaf());
        Ok(Self {
            schema,
            block,
            inline_leaf,
            marks,
            span_marks,
            paragraph,
            list_item,
            tables,
            code_block: schema.node_type("code_block"),
            hard_break,
            data_attrs: DataAttrSource::Any,
        })
    }

    /// The app data attributes in `attributes` a node of type `nt` keeps
    /// ([`NodeSpec::data_attrs`], [`kept_data_attrs`]: bounded, the first of a
    /// repeated name), as model attributes: none for a type that does not opt
    /// in, never one rinch reserves, and under [`DataAttrSource::MarkedOnly`]
    /// none from an element without [`CLIPBOARD_MARK`].
    ///
    /// [`NodeSpec::data_attrs`]: crate::schema::NodeSpec::data_attrs
    pub(in crate::serialize::html) fn data_attr_pairs<'x>(
        &self,
        nt: &NodeType,
        attributes: &'x [(String, String)],
    ) -> Vec<(&'x str, AttrValue)> {
        let marked = || attributes.iter().any(|(name, _)| name == CLIPBOARD_MARK);
        if !nt.spec().data_attrs || (self.data_attrs == DataAttrSource::MarkedOnly && !marked()) {
            return Vec::new();
        }
        kept_data_attrs(attributes.iter().map(|(n, v)| (n.as_str(), v.as_str())))
            .map(|(n, v)| (n, AttrValue::from(v)))
            .collect()
    }

    /// The attrs of a textblock of type `nt` read from a `tag` element: those
    /// the element says ([`element_attrs`]) and the app data attributes a node
    /// of that type keeps from it ([`Self::data_attr_pairs`]).
    pub(in crate::serialize::html) fn textblock_attrs(
        &self,
        nt: &NodeType,
        tag: &str,
        attributes: &[(String, String)],
    ) -> Attrs {
        self.data_attr_pairs(nt, attributes).into_iter().fold(
            element_attrs(nt, tag, attributes),
            |attrs, (name, value)| attrs.with(name, value),
        )
    }

    /// The block atom a `<div data-pm-type="…">` names ([`writes_as_div`]), if
    /// it is one: any other element, or a type that is not such an atom, is
    /// read as it always was.
    ///
    /// Under [`DataAttrSource::MarkedOnly`] (the default paste) only rinch's own
    /// copy-out names an atom: the element must carry [`CLIPBOARD_MARK`], which
    /// the copy-out writes on every such element. Another application's
    /// `<div data-pm-type="embed">` — a browser copy of a page showing an app's
    /// export fallback — is read as the plain `<div>` it is, so its content
    /// (the fallback a user meant to copy) arrives as content. A load
    /// ([`DataAttrSource::Any`]) reads the element as the atom whatever is
    /// inside it, which is how exported HTML loads back as the same embed.
    pub(in crate::serialize::html) fn div_atom(
        &self,
        tag: &str,
        attributes: &[(String, String)],
    ) -> Option<&'a NodeType> {
        if tag != "div" {
            return None;
        }
        if self.data_attrs == DataAttrSource::MarkedOnly
            && !attributes.iter().any(|(name, _)| name == CLIPBOARD_MARK)
        {
            return None;
        }
        let name = attr(attributes, PM_TYPE)?;
        self.schema
            .node_type(name.trim())
            .filter(|nt| writes_as_div(nt))
    }

    /// The inline atom a `<span data-pm-type="…">` names, if it is one the
    /// writer writes so ([`span_atom_element`]: an inline leaf that keeps app
    /// data attributes), under the same clipboard rule as [`Self::div_atom`].
    pub(in crate::serialize::html) fn span_atom(
        &self,
        tag: &str,
        attributes: &[(String, String)],
    ) -> Option<&'a NodeType> {
        if tag != "span" {
            return None;
        }
        if self.data_attrs == DataAttrSource::MarkedOnly
            && !attributes.iter().any(|(name, _)| name == CLIPBOARD_MARK)
        {
            return None;
        }
        let name = attr(attributes, PM_TYPE)?;
        self.schema
            .node_type(name.trim())
            .filter(|nt| nt.is_inline() && nt.is_leaf() && nt.spec().data_attrs)
    }

    /// Whether `tag` is a block: one of the schema's, or an HTML element that
    /// is a line (or more) of its own.
    pub(in crate::serialize) fn is_block_tag(&self, tag: &str) -> bool {
        self.block.contains_key(tag) || is_block_level(tag)
    }

    /// Set every element's `holds_block` under `nodes`. Returns whether any
    /// of `nodes` is, or holds, a block.
    pub(in crate::serialize) fn mark_blocks(&self, nodes: &mut [ParsedNode]) -> bool {
        let mut any = false;
        for n in nodes {
            if let ParsedNode::Element {
                tag,
                children,
                holds_block,
                ..
            } = n
            {
                if is_dropped(tag) {
                    continue;
                }
                *holds_block = self.mark_blocks(children);
                any |= *holds_block || self.is_block_tag(tag);
            }
        }
        any
    }

    pub(in crate::serialize::html) fn build_block(
        &self,
        nt: &NodeType,
        tag: &str,
        attributes: &[(String, String)],
        children: &[ParsedNode],
    ) -> Result<Node, ReadError> {
        match nt.name() {
            "code_block" | "horizontal_rule" => self.build_leaf_block(nt, attributes, children),
            "bullet_list" | "ordered_list" => self.build_list_element(nt, attributes, children),
            _ if nt.is_textblock() => self.build_textblock(nt, tag, attributes, children),
            // A blockquote, a list item, any other block of blocks.
            _ => {
                let inner = self.parse_blocks(children)?;
                self.block_of_blocks(nt, inner)
            }
        }
    }

    /// A code block or a horizontal rule: a block that holds no blocks and
    /// no inline elements.
    fn build_leaf_block(
        &self,
        nt: &NodeType,
        attributes: &[(String, String)],
        children: &[ParsedNode],
    ) -> Result<Node, ReadError> {
        let attrs = Attrs::from_iter(self.data_attr_pairs(nt, attributes));
        if nt.name() == "code_block" {
            self.build_code_block(nt, attrs, children)
        } else {
            self.make_node(nt, attrs, Fragment::empty())
        }
    }

    /// A textblock of the inline content `children`.
    fn build_textblock(
        &self,
        nt: &NodeType,
        tag: &str,
        attributes: &[(String, String)],
        children: &[ParsedNode],
    ) -> Result<Node, ReadError> {
        let content = self.parse_inline_children(children)?;
        self.make_node(nt, self.textblock_attrs(nt, tag, attributes), content)
    }

    /// A block of type `nt` holding `inner`, or an empty paragraph when that
    /// is empty.
    fn block_of_blocks(&self, nt: &NodeType, inner: Vec<Node>) -> Result<Node, ReadError> {
        let inner = self.ensure_block_plus(inner)?;
        self.make_node(nt, Attrs::new(), Fragment::from_children(inner))
    }

    /// A code block of the text under `children`, one line per block-level
    /// element and per `<br>`.
    pub(in crate::serialize::html) fn build_code_block(
        &self,
        nt: &NodeType,
        attrs: Attrs,
        children: &[ParsedNode],
    ) -> Result<Node, ReadError> {
        let mut text = String::new();
        let mut line_break = false;
        self.collect_text(children, &mut text, &mut line_break);
        let content = if text.is_empty() {
            Fragment::empty()
        } else {
            Fragment::from_node(self.schema.text(&text)?)
        };
        self.make_node(nt, attrs, content)
    }

    /// Gather the text under `nodes`, tags aside, for a code block.
    /// `line_break`: a line ended since the last text.
    fn collect_text(&self, nodes: &[ParsedNode], out: &mut String, line_break: &mut bool) {
        for n in nodes {
            step();
            match n {
                ParsedNode::Text(t) => {
                    if std::mem::take(line_break) && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
                ParsedNode::Element { tag, children, .. } => {
                    if is_dropped(tag) {
                        continue;
                    }
                    if self.hard_break.is_some()
                        && self.inline_leaf.get(tag.as_str()).copied() == self.hard_break
                    {
                        if std::mem::take(line_break) && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push('\n');
                        continue;
                    }
                    let block = self.is_block_tag(tag);
                    if block {
                        *line_break = !out.is_empty();
                    }
                    self.collect_text(children, out, line_break);
                    if block {
                        *line_break = !out.is_empty();
                    }
                }
            }
        }
    }

    /// Ensure a `block+` content list is non-empty (insert an empty paragraph).
    pub(in crate::serialize::html) fn ensure_block_plus(
        &self,
        mut blocks: Vec<Node>,
    ) -> Result<Vec<Node>, ReadError> {
        if blocks.is_empty() {
            blocks.push(self.make_node(self.paragraph, Attrs::new(), Fragment::empty())?);
        }
        Ok(blocks)
    }

    pub(in crate::serialize::html) fn make_node(
        &self,
        nt: &NodeType,
        attrs: Attrs,
        content: Fragment,
    ) -> Result<Node, ReadError> {
        let attrs = nt.compute_attrs(&attrs)?;
        Ok(Node::new_branch(nt.clone(), attrs, content))
    }
}

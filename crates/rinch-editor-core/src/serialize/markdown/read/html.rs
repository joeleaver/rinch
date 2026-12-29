//! The reader's inline HTML: the mark tags, `<br>`, and HTML table blocks.

use std::collections::BTreeMap;

use super::*;

impl<'a> MdBuilder<'a> {
    // ── inline HTML marks ──

    pub(super) fn inline_html(&mut self, html: &str) -> Result<(), MarkdownError> {
        if is_br_tag(html) {
            return self.push_hard_break();
        }
        let Some(tag) = parse_inline_tag(html) else {
            self.refuse(Construct::InlineHtml)?;
            self.open_unread_tag(html);
            return Ok(());
        };
        if self.image.is_some() {
            // Alt text is plain: a mark tag inside it has nothing to mark.
            return Ok(());
        }
        match tag {
            InlineTag::Open { tag, mark, color } => {
                let Some(mt) = self.schema.mark_type(mark) else {
                    // Nothing to note for its end tag (`open_unread_tag`): no tag of
                    // this name makes a mark, so there is none around it to close.
                    self.refuse(Construct::UnsupportedMark)?;
                    return Ok(());
                };
                let attrs = match color {
                    Some(c) => Attrs::from_iter([("color", AttrValue::from(c))]),
                    None => Attrs::new(),
                };
                let mark = Mark::new(mt.clone(), mt.compute_attrs(&attrs)?);
                self.html_marks.push(HtmlMark {
                    tag,
                    mark: Some(mark),
                    range: self.range.clone(),
                });
                self.recompute_html_marks(None);
            }
            InlineTag::Close { tag } => match self.html_marks.iter().rposition(|m| m.tag == tag) {
                Some(i) => {
                    let closed = self.html_marks.remove(i);
                    if let Some(mark) = closed.mark {
                        self.recompute_html_marks(Some(mark.type_name().to_string()));
                    }
                }
                None => self.refuse(Construct::UnmatchedTag)?,
            },
        }
        Ok(())
    }

    /// Note an opening mark tag that makes no mark, so that its end tag does
    /// not close an outer tag of the same name (a `text_color`'s `<span>`
    /// around an app's own).
    fn open_unread_tag(&mut self, html: &str) {
        if self.image.is_some() {
            return;
        }
        if let Some(tag) = opening_mark_tag(html) {
            self.html_marks.push(HtmlMark {
                tag,
                mark: None,
                range: self.range.clone(),
            });
        }
    }

    /// Re-derive the active marks after an HTML mark tag opened or closed:
    /// drop the closed type, then re-add the open tags outermost first, so the
    /// innermost of a type (or of a pair that excludes each other) wins.
    pub(super) fn recompute_html_marks(&mut self, closed_type: Option<String>) {
        if let Some(t) = closed_type {
            self.marks.retain(|m| m.type_name() != t);
            // A type the closed tag excluded (`<sub>` inside `<sup>`) comes back
            // through the re-add below.
        }
        for mark in self.html_marks.iter().filter_map(|m| m.mark.as_ref()) {
            self.marks = mark.add_to_set(&self.marks);
        }
    }

    /// Close any mark tags still open at the end of a textblock.
    pub(super) fn close_html_marks(&mut self) -> Result<(), MarkdownError> {
        if let Some(first) = self.html_marks.first() {
            self.refuse_at(Construct::UnmatchedTag, first.range.clone())?;
        }
        for m in std::mem::take(&mut self.html_marks) {
            self.marks.retain(|x| Some(x) != m.mark.as_ref());
        }
        Ok(())
    }

    // ── HTML tables ──

    /// The block atoms an HTML block holds when it is nothing but their
    /// elements (`<div data-pm-type="embed" …></div>`, what the writer writes
    /// for an `embed`), or `None`. Strict, only when the block is exactly what
    /// the writer writes for them, so nothing in it is dropped: no text inside
    /// an element, no attribute the atom does not keep.
    pub(super) fn html_div_atoms(&self, html: &str) -> Option<Vec<Node>> {
        let trimmed = html.trim();
        if !trimmed.to_ascii_lowercase().starts_with("<div") {
            return None;
        }
        let slice = slice_from_html(self.schema, trimmed).ok()?;
        let atoms: Vec<Node> = slice.content.children().to_vec();
        if atoms.is_empty() || !atoms.iter().all(|n| writes_as_div(n.node_type())) {
            return None;
        }
        if self.strict {
            let written: String = atoms
                .iter()
                .map(|n| node_to_html_bare(n).replace('\n', "&#10;"))
                .collect();
            if written != trimmed {
                return None;
            }
        }
        Some(atoms)
    }

    /// The tables an HTML block holds (with, lenient, the blocks read from
    /// what they hold outside their cells), or `None` if it is not tables.
    /// Strict, it refuses (at `range`) an attribute the tables would lose: an
    /// unsafe URL as such, anything else as an HTML block.
    pub(super) fn html_tables(
        &self,
        html: &str,
        range: &Range<usize>,
    ) -> Result<Option<Vec<Node>>, MarkdownError> {
        let trimmed = html.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with("<table") || !lower.ends_with("</table>") {
            return Ok(None);
        }
        // The writer encodes newlines in cell text (code blocks) as `&#10;` so a
        // blank line never ends the HTML block early.
        let decoded = trimmed.replace("&#10;", "\n");
        if self.strict && !self.strict_html_kept(trimmed, &decoded, range)? {
            return Ok(None);
        }
        let slice = slice_from_html(self.schema, &decoded)?;
        let tables: Vec<Node> = slice
            .content
            .children()
            .iter()
            .map(drop_unit_spans)
            .collect();
        // What a `<table>` holds that has no place in one (a caption, text
        // between its rows) is read as blocks in front of it. Lenient, they
        // are kept with the table; strict, such a table is refused.
        let is_table = |t: &Node| t.type_name() == "table";
        if !tables.iter().any(is_table) || (self.strict && !tables.iter().all(is_table)) {
            return Ok(None);
        }
        if self.strict && !(text_arrived(&decoded, &tables) && links_arrived(&decoded, &tables)) {
            return Ok(None);
        }
        Ok(Some(tables))
    }

    /// The blocks an HTML block that starts with a `<br>` and holds more
    /// than `<br>`s reads as, or `None` if it does not start with one.
    ///
    /// CommonMark's HTML block that a `<br>` opens (type 7) runs to the next
    /// blank line, so `<br>` and the lines under it are one block, which a
    /// browser shows as the break and then that HTML (#3497). It is read by
    /// the HTML reader, as a table block is, with its white space collapsed
    /// as a browser collapses it ([`collapse_white_space`]): `<br>\ntext` is a
    /// paragraph of a hard break and `text`. Strict, it is refused (at
    /// `range`) when the HTML reader would drop anything in it, as a table
    /// block is.
    pub(super) fn html_br_led(
        &self,
        html: &str,
        range: &Range<usize>,
    ) -> Result<Option<Vec<Node>>, MarkdownError> {
        let trimmed = html.trim();
        if leading_breaks(trimmed).0 == 0 {
            return Ok(None);
        }
        if self.strict && !self.strict_html_kept(trimmed, trimmed, range)? {
            return Ok(None);
        }
        let slice = slice_from_html(self.schema, trimmed)?;
        let mut blocks = slice
            .content
            .children()
            .iter()
            .map(collapse_white_space)
            .collect::<Result<Vec<_>, _>>()?;
        self.keep_leading_breaks(&mut blocks)?;
        if self.strict && !(text_arrived(trimmed, &blocks) && links_arrived(trimmed, &blocks)) {
            return Ok(None);
        }
        Ok(Some(blocks))
    }

    /// The `<br>`s a block element follows, as the textblock of hard breaks
    /// that a block of only those `<br>`s reads as (#3507). The HTML reader
    /// takes the last `<br>` before a block for the end of its line, as
    /// Chrome does (#3096, `drop_line_end_break`), so `<br>\n<p>x</p>` read
    /// as an empty paragraph, which the writer writes as nothing, while
    /// `<p>x</p>\n<br>` read as a paragraph of one break, which it writes as
    /// `<br>`. That break is given back, so each reads as the paragraph of
    /// one break, as `<br>` alone on a line does, and a write keeps it.
    fn keep_leading_breaks(&self, blocks: &mut [Node]) -> Result<(), MarkdownError> {
        let only_breaks = |b: &Node| {
            b.type_name() == "paragraph"
                && b.content()
                    .children()
                    .iter()
                    .all(|n| n.type_name() == "hard_break")
        };
        // With a block after it, a first paragraph of only breaks is the
        // leading `<br>`s, the line the reader ended at that block: text
        // after them would have joined it.
        if blocks.len() > 1 && only_breaks(&blocks[0]) {
            let br = self.make_node("hard_break", Attrs::new(), Fragment::empty())?;
            let mut inline = blocks[0].content().children().to_vec();
            inline.push(br);
            blocks[0] = blocks[0].copy_with_content(Fragment::from_children(inline));
        }
        Ok(())
    }

    /// Strict: whether the HTML reader keeps every tag and attribute of
    /// `html` (`decoded` is it with the writer's `&#10;` decoded). A tag it
    /// has no node for answers `false`; an attribute it would drop is
    /// refused at `range`, an unsafe URL as such.
    fn strict_html_kept(
        &self,
        html: &str,
        decoded: &str,
        range: &Range<usize>,
    ) -> Result<bool, MarkdownError> {
        if !html_tags_allowed(html) {
            return Ok(false);
        }
        if let Some(dropped) = dropped_table_attr(decoded, self.schema) {
            let construct = match dropped {
                DroppedAttr::UnsafeLink => Construct::UnsafeLink,
                DroppedAttr::UnsafeImage => Construct::UnsafeImage,
                DroppedAttr::Other => Construct::HtmlBlock,
            };
            self.refuse_at(construct, range.clone())?;
        }
        Ok(true)
    }
}

/// Whether every character of text in `html` (white space aside) arrived in
/// `blocks`, what the HTML reader read from it.
fn text_arrived(html: &str, blocks: &[Node]) -> bool {
    let want: String = html_text(html)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut got = String::new();
    for b in blocks {
        collect_text(b, &mut got);
    }
    let got: String = got.chars().filter(|c| !c.is_whitespace()).collect();
    want == got
}

/// Whether every link in `html` arrived in `blocks`, what the HTML reader
/// read from it (#3507): for each `href`, the link marks with it carry
/// exactly what the source's links with it hold ([`link_content`]), white
/// space aside, and a link with only white space in it arrived if a mark
/// with its `href` did. A link the schema takes off its content (inside
/// `<code>`, whose mark excludes it, or a code block, which takes no marks),
/// one with nothing in it, and one on white space the reader collapsed away
/// do not arrive, the last unless another link with its `href` did (the
/// comparison is per `href`; nothing visible goes then).
fn links_arrived(html: &str, blocks: &[Node]) -> bool {
    fn collect(node: &Node, out: &mut BTreeMap<String, String>) {
        if node.is_inline() {
            let Some(href) = node
                .marks()
                .iter()
                .find(|m| m.type_name() == "link")
                .and_then(|m| m.attrs.get_str("href"))
            else {
                return;
            };
            let got = out.entry(href.to_string()).or_default();
            match node.text() {
                Some(t) => got.extend(t.chars().filter(|c| !is_html_white_space(*c))),
                // The only other inline leaves these blocks read are `<img>`
                // and `<br>` (the reader's `hard_break`, by that name).
                None if node.type_name() != "hard_break" => got.push(LINKED_IMAGE),
                None => {}
            }
            return;
        }
        for child in node.content().children() {
            collect(child, out);
        }
    }
    let mut got = BTreeMap::new();
    for b in blocks {
        collect(b, &mut got);
    }
    link_content(html) == got
}

/// `block` with the white space in its text collapsed as a browser shows an
/// HTML block (`white-space: normal`): each run of HTML white space is one
/// space, and none is left at the start or end of a line (a textblock's
/// edges and either side of a hard break). The HTML reader keeps the
/// source's white space as content; a Markdown block's lines are not lines
/// of text. Code blocks (`<pre>`) keep theirs.
fn collapse_white_space(block: &Node) -> Result<Node, EditorError> {
    if block.is_leaf() || block.node_type().spec().code {
        return Ok(block.clone());
    }
    if !block.is_textblock() {
        let children = block
            .content()
            .children()
            .iter()
            .map(collapse_white_space)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(block.copy_with_content(Fragment::from_children(children)));
    }
    let mut out: Vec<Node> = Vec::new();
    // At the start of a line, or just after a space: white space adds nothing.
    let mut after_space = true;
    for node in block.content().children() {
        let Some(text) = node.text() else {
            if node.type_name() == "hard_break" {
                trim_line_end(&mut out);
                after_space = true;
            } else {
                after_space = false;
            }
            out.push(node.clone());
            continue;
        };
        let mut collapsed = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_ascii_whitespace() {
                if !after_space {
                    collapsed.push(' ');
                    after_space = true;
                }
            } else {
                collapsed.push(c);
                after_space = false;
            }
        }
        if !collapsed.is_empty() {
            out.push(node.with_text(collapsed.into()));
        }
    }
    trim_line_end(&mut out);
    Ok(block.copy_with_content(Fragment::from_children(out)))
}

/// Drop the space a line of collapsed text ends with (at most one, in the
/// last node).
fn trim_line_end(out: &mut Vec<Node>) {
    let Some(last) = out.last() else {
        return;
    };
    let Some(text) = last.text().and_then(|t| t.strip_suffix(' ')) else {
        return;
    };
    if text.is_empty() {
        out.pop();
    } else {
        let trimmed = last.with_text(text.to_string().into());
        *out.last_mut().expect("last node") = trimmed;
    }
}

/// One of the exact inline-HTML shapes the mark tags take.
#[derive(Debug, PartialEq)]
pub(super) enum InlineTag {
    Open {
        tag: &'static str,
        mark: &'static str,
        color: Option<String>,
    },
    Close {
        tag: &'static str,
    },
}

/// The inline HTML tags read as marks: the tag each HTML-only mark is written
/// as, the tags a bold, italic or strike run is written as where its delimiters
/// would not flank, and the other common spellings of those three.
pub(super) const MARK_TAGS: [(&str, &str); 11] = [
    ("u", "underline"),
    ("mark", "highlight"),
    ("span", "text_color"),
    ("sub", "subscript"),
    ("sup", "superscript"),
    ("strong", "bold"),
    ("b", "bold"),
    ("em", "italic"),
    ("i", "italic"),
    ("s", "strike"),
    ("del", "strike"),
];

/// The number of `<br>` tags an HTML block consists of, if that is all it holds.
pub(super) fn br_only_block(html: &str) -> Option<usize> {
    let (n, rest) = leading_breaks(html.trim());
    (n > 0 && rest.is_empty()).then_some(n)
}

/// The number of `<br>` tags `html` starts with (white space between them
/// aside), and what follows them, its leading white space trimmed.
fn leading_breaks(html: &str) -> (usize, &str) {
    let mut rest = html;
    let mut n = 0;
    while let Some(end) = rest.find('>').map(|i| i + 1)
        && is_br_tag(&rest[..end])
    {
        n += 1;
        rest = rest[end..].trim_start();
    }
    (n, rest)
}

/// `<br>`, `<br/>` or `<br />`, in any case: a hard break.
pub(super) fn is_br_tag(html: &str) -> bool {
    html.strip_prefix('<')
        .and_then(|h| h.strip_suffix('>'))
        .map(|h| h.trim_end().trim_end_matches('/').trim_end())
        .is_some_and(|name| name.eq_ignore_ascii_case("br"))
}

/// The name of the mark tag `html` opens, whatever attributes it has; `None`
/// for an end tag, a self-closing one and any other element.
fn opening_mark_tag(html: &str) -> Option<&'static str> {
    let inner = html.strip_prefix('<')?.strip_suffix('>')?;
    if inner.ends_with('/') {
        return None;
    }
    let name = inner.split(|c: char| c.is_whitespace()).next()?;
    MARK_TAGS
        .iter()
        .map(|(tag, _)| *tag)
        .find(|tag| tag.eq_ignore_ascii_case(name))
}

/// Parse `<u>`, `</u>`, `<mark>`, `<mark style="background-color:C">`,
/// `<span style="color:C">`, `<sub>`, `<sup>` and their closing tags; anything
/// else is `None`.
pub(super) fn parse_inline_tag(html: &str) -> Option<InlineTag> {
    let inner = html.strip_prefix('<')?.strip_suffix('>')?;
    if let Some(name) = inner.strip_prefix('/') {
        let name = name.trim_end().to_ascii_lowercase();
        let (tag, _) = MARK_TAGS.iter().find(|(t, _)| *t == name)?;
        return Some(InlineTag::Close { tag });
    }
    let name_end = inner
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    let &(tag, mark) = MARK_TAGS.iter().find(|(t, _)| *t == name)?;
    let rest = inner[name_end..].trim();
    if rest.is_empty() {
        // `<span>` alone carries nothing.
        return (tag != "span").then_some(InlineTag::Open {
            tag,
            mark,
            color: None,
        });
    }
    let property = match tag {
        "span" => "color",
        "mark" => "background-color",
        _ => return None,
    };
    let value = rest
        .strip_prefix("style")?
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let value = value[1..].strip_suffix(quote)?;
    if value.contains(quote) {
        return None;
    }
    let mut decls = value.split(';').map(str::trim).filter(|d| !d.is_empty());
    let decl = decls.next()?;
    if decls.next().is_some() {
        return None;
    }
    let (k, v) = decl.split_once(':')?;
    let v = v.trim();
    if !k.trim().eq_ignore_ascii_case(property) || !is_safe_css_color(v) {
        return None;
    }
    Some(InlineTag::Open {
        tag,
        mark,
        color: Some(v.to_string()),
    })
}

/// `node` with every `colspan`/`rowspan` of 1 left unset, as the editor and a
/// pipe table leave them (the HTML import writes them out).
pub(super) fn drop_unit_spans(node: &Node) -> Node {
    if node.is_text() || node.is_leaf() {
        return node.clone();
    }
    let mut attrs = node.attrs().clone();
    for name in ["colspan", "rowspan"] {
        if attrs.get_int(name) == Some(1) {
            attrs = attrs.without(name);
        }
    }
    let children: Vec<Node> = node
        .content()
        .children()
        .iter()
        .map(drop_unit_spans)
        .collect();
    Node::new_branch(
        node.node_type().clone(),
        attrs,
        Fragment::from_children(children),
    )
}

/// Tags an HTML table block may hold in strict mode: what the HTML import turns
/// into table content without dropping anything.
pub(super) fn html_tags_allowed(html: &str) -> bool {
    const ALLOWED: &[&str] = &[
        "table",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "td",
        "th",
        "p",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "ul",
        "ol",
        "li",
        "pre",
        "code",
        "strong",
        "b",
        "em",
        "i",
        "s",
        "del",
        "strike",
        "u",
        "mark",
        "span",
        "sub",
        "sup",
        "a",
        "br",
        "img",
        "hr",
        "blockquote",
        // Only as a block atom's element (`embed`): `dropped_table_attr` refuses
        // any other `<div>`.
        "div",
    ];
    let bytes = html.as_bytes();
    let mut i = 0;
    while let Some(off) = html[i..].find('<') {
        let start = i + off + 1;
        let mut j = start;
        if bytes.get(j) == Some(&b'/') {
            j += 1;
        }
        let name_start = j;
        while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
            j += 1;
        }
        let name = html[name_start..j].to_ascii_lowercase();
        if name.is_empty() || !ALLOWED.contains(&name.as_str()) {
            return false;
        }
        i = j;
    }
    true
}

/// The text of an HTML fragment: tags removed, the entities the HTML import
/// decodes decoded.
pub(super) fn html_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    // As the HTML reader decodes them, or text with a reference the reader
    // knows would never match what it read.
    crate::serialize::html_entities::decode_entities(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_inline_tag_shapes() {
        assert_eq!(
            parse_inline_tag("<u>"),
            Some(InlineTag::Open {
                tag: "u",
                mark: "underline",
                color: None
            })
        );
        assert_eq!(
            parse_inline_tag("</mark >"),
            Some(InlineTag::Close { tag: "mark" })
        );
        assert_eq!(parse_inline_tag("<span>"), None);
        assert_eq!(parse_inline_tag("<sub style=\"color:red\">"), None);
        assert_eq!(parse_inline_tag("<span style=\"color:url(x)\">"), None);
        assert_eq!(
            parse_inline_tag("<span style=\"color:red\" id=\"x\">"),
            None
        );
        assert_eq!(parse_inline_tag("<u/>"), None);
    }
}

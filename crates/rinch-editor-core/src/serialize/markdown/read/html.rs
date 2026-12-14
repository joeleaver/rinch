//! The reader's inline HTML: the mark tags, `<br>`, and HTML table blocks.

use super::*;

impl<'a> MdBuilder<'a> {
    // ── inline HTML marks ──

    pub(super) fn inline_html(&mut self, html: &str) -> Result<(), MarkdownError> {
        if is_br_tag(html) {
            return self.push_hard_break();
        }
        let Some(tag) = parse_inline_tag(html) else {
            return self.refuse(Construct::InlineHtml);
        };
        if self.image.is_some() {
            // Alt text is plain: a mark tag inside it has nothing to mark.
            return Ok(());
        }
        match tag {
            InlineTag::Open { tag, mark, color } => {
                let Some(mt) = self.schema.mark_type(mark) else {
                    return self.refuse(Construct::UnsupportedMark);
                };
                let attrs = match color {
                    Some(c) => Attrs::from_iter([("color", AttrValue::from(c))]),
                    None => Attrs::new(),
                };
                let mark = Mark::new(mt.clone(), mt.compute_attrs(&attrs)?);
                self.html_marks.push(HtmlMark {
                    tag,
                    mark,
                    range: self.range.clone(),
                });
                self.recompute_html_marks(None);
            }
            InlineTag::Close { tag } => match self.html_marks.iter().rposition(|m| m.tag == tag) {
                Some(i) => {
                    let closed = self.html_marks.remove(i);
                    self.recompute_html_marks(Some(closed.mark.type_name().to_string()));
                }
                None => self.refuse(Construct::UnmatchedTag)?,
            },
        }
        Ok(())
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
        for m in &self.html_marks {
            self.marks = m.mark.add_to_set(&self.marks);
        }
    }

    /// Close any mark tags still open at the end of a textblock.
    pub(super) fn close_html_marks(&mut self) -> Result<(), MarkdownError> {
        if let Some(first) = self.html_marks.first() {
            self.refuse_at(Construct::UnmatchedTag, first.range.clone())?;
        }
        for m in std::mem::take(&mut self.html_marks) {
            self.marks.retain(|x| x != &m.mark);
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
        if self.strict && !html_tags_allowed(trimmed) {
            return Ok(None);
        }
        // The writer encodes newlines in cell text (code blocks) as `&#10;` so a
        // blank line never ends the HTML block early.
        let decoded = trimmed.replace("&#10;", "\n");
        if self.strict
            && let Some(dropped) = dropped_table_attr(&decoded, self.schema)
        {
            let construct = match dropped {
                DroppedAttr::UnsafeLink => Construct::UnsafeLink,
                DroppedAttr::UnsafeImage => Construct::UnsafeImage,
                DroppedAttr::Other => Construct::HtmlBlock,
            };
            self.refuse_at(construct, range.clone())?;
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
        if self.strict {
            // Every character of text in the HTML must have arrived.
            let want: String = html_text(&decoded)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let mut got = String::new();
            for t in &tables {
                collect_text(t, &mut got);
            }
            let got: String = got.chars().filter(|c| !c.is_whitespace()).collect();
            if want != got {
                return Ok(None);
            }
        }
        Ok(Some(tables))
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
    let mut rest = html.trim();
    let mut n = 0;
    while !rest.is_empty() {
        let end = rest.find('>')? + 1;
        if !is_br_tag(&rest[..end]) {
            return None;
        }
        n += 1;
        rest = rest[end..].trim_start();
    }
    (n > 0).then_some(n)
}

/// `<br>`, `<br/>` or `<br />`, in any case: a hard break.
pub(super) fn is_br_tag(html: &str) -> bool {
    html.strip_prefix('<')
        .and_then(|h| h.strip_suffix('>'))
        .map(|h| h.trim_end().trim_end_matches('/').trim_end())
        .is_some_and(|name| name.eq_ignore_ascii_case("br"))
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

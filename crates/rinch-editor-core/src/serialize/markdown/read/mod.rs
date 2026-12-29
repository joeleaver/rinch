//! The reader: Markdown events from pulldown-cmark into a `doc` node.

mod build;
mod depth;
mod flat_task;
mod html;

use super::{Construct, MarkdownError, collect_text};
use crate::EditorError;
use crate::model::{AttrValue, Attrs, Fragment, Mark, Node};
use crate::schema::Schema;
use crate::serialize::html::{
    DroppedAttr, LINKED_IMAGE, dropped_table_attr, is_html_white_space, is_safe_css_color,
    is_safe_url, link_content, node_to_html_bare, slice_from_html, writes_as_div,
};
use html::br_only_block;
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd,
};
use std::ops::Range;

pub(super) fn parse(schema: &Schema, md: &str, strict: bool) -> Result<Node, MarkdownError> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    if strict {
        // Recognised only so they can be refused; the lenient parse keeps their
        // text as text, as it always has.
        options.insert(Options::ENABLE_FOOTNOTES);
    }

    let mut builder = MdBuilder::new(schema, md, strict);
    for (event, range) in Parser::new_ext(md, options).into_offset_iter() {
        builder.range = range;
        builder.handle(event)?;
    }
    builder.finish()
}

/// A container being assembled (doc, blockquote, list, list_item, table parts).
struct Container {
    type_name: &'static str,
    attrs: Attrs,
    children: Vec<Node>,
    /// Where it starts in the source.
    start: usize,
    /// A list item's task marker: found in the source when the item opens
    /// ([`task_marker_at`]), and confirmed by the item's first event.
    task: Option<TaskMarker>,
    /// Whether a list item's first event has been seen.
    task_settled: bool,
    /// A list's items' task markers, one per child.
    item_tasks: Vec<Option<TaskMarker>>,
}

/// A task-list marker (`[ ]`, `[x]`, `[X]`) at the start of a list item.
#[derive(Clone)]
struct TaskMarker {
    checked: bool,
    /// The marker's source range.
    range: Range<usize>,
    /// Nothing follows it on its line (`- [ ]`): pulldown-cmark reads that as
    /// the text `[ ]`, and the reader takes it as an empty item's marker when
    /// the item's first paragraph is exactly it.
    bare: bool,
}

/// A textblock being assembled (paragraph, heading, code_block).
struct TextBlock {
    type_name: &'static str,
    attrs: Attrs,
    content: Vec<Node>,
    /// The last text node, not yet in `content`, and its text so far: text
    /// pulldown splits at escapes and entities is appended here, so merging
    /// the pieces is linear in the text, not quadratic.
    pending: Option<(Node, String)>,
    is_code: bool,
}

impl TextBlock {
    /// Move the pending text node into `content`.
    fn flush_pending(&mut self) {
        if let Some((node, text)) = self.pending.take() {
            let node = if node.text() == Some(text.as_str()) {
                node
            } else {
                node.with_text(text.into())
            };
            self.content.push(node);
        }
    }
}

/// An open inline-HTML mark tag. `mark` is `None` for one that is read as no
/// mark (an app's own `<span>`): it is kept only so that its end tag closes it
/// and not an outer tag of the same name.
struct HtmlMark {
    tag: &'static str,
    mark: Option<Mark>,
    range: Range<usize>,
}

struct MdBuilder<'a> {
    schema: &'a Schema,
    source: &'a str,
    strict: bool,
    /// Byte offsets where each line starts.
    line_starts: Vec<usize>,
    /// Source range of the event being handled.
    range: Range<usize>,
    /// Container stack; `containers[0]` is always the `doc`.
    containers: Vec<Container>,
    /// The open textblock, if any.
    inline: Option<TextBlock>,
    /// Active inline marks.
    marks: Vec<Mark>,
    /// Mark tags opened by inline HTML, outermost first.
    html_marks: Vec<HtmlMark>,
    /// In-progress image: `(src, title, alt-accumulator)`.
    image: Option<(String, String, String)>,
    /// Inside a Markdown link whose mark was added: whether a node carrying
    /// it has arrived. `[](url)` keeps nothing to carry it (#3507).
    link_carried: Option<bool>,
    /// Column alignments of the open tables, innermost last.
    table_aligns: Vec<Vec<Alignment>>,
    /// Inside a table's header row.
    in_table_head: bool,
    /// Column of the next cell in the open row.
    cell_index: usize,
    /// An HTML block being collected, with where it started.
    html_block: Option<(String, Range<usize>)>,
    /// The open containers past the depth limit, outermost first, flattened
    /// into the innermost one in `containers` (`depth.rs`, #3467).
    flat: Vec<depth::Flattened>,
    /// The task markers of flattened items, kept as text (`flat_task.rs`).
    flat_tasks: flat_task::FlatTasks,
    /// The source ranges of the task markers kept by list items already
    /// closed, start to end: pulldown can report one again later, inside a
    /// later item's paragraph (#3553), where it is not the open items'.
    kept_markers: std::collections::BTreeMap<usize, usize>,
}

impl<'a> MdBuilder<'a> {
    fn new(schema: &'a Schema, source: &'a str, strict: bool) -> Self {
        let mut line_starts = vec![0];
        line_starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
        Self {
            schema,
            source,
            strict,
            line_starts,
            range: 0..0,
            containers: vec![Container::new("doc", Attrs::new(), 0)],
            inline: None,
            marks: Vec::new(),
            html_marks: Vec::new(),
            image: None,
            link_carried: None,
            table_aligns: Vec::new(),
            in_table_head: false,
            cell_index: 0,
            html_block: None,
            flat: Vec::new(),
            flat_tasks: flat_task::FlatTasks::default(),
            kept_markers: std::collections::BTreeMap::new(),
        }
    }

    /// Note that `construct` (at `range`) is being dropped: an error when strict.
    fn refuse_at(&self, construct: Construct, range: Range<usize>) -> Result<(), MarkdownError> {
        if !self.strict {
            return Ok(());
        }
        let line = self.line_starts.partition_point(|&s| s <= range.start);
        let raw = self.source.get(range).unwrap_or("").trim();
        let mut source: String = raw.chars().take(80).collect();
        if source.len() < raw.len() {
            source.push('…');
        }
        Err(MarkdownError::Unsupported {
            construct,
            line,
            source,
        })
    }

    fn refuse(&self, construct: Construct) -> Result<(), MarkdownError> {
        self.refuse_at(construct, self.range.clone())
    }

    fn handle(&mut self, event: Event<'_>) -> Result<(), MarkdownError> {
        self.settle_task_marker(&event);
        if self.place_flat_marker(&event)? {
            return Ok(());
        }
        match event {
            Event::Start(tag) => self.start(tag)?,
            Event::End(tag_end) => self.end(tag_end)?,
            Event::Text(t) => self.push_text(&t)?,
            Event::Code(t) => self.push_code(&t)?,
            Event::SoftBreak => self.push_text(" ")?,
            Event::HardBreak => self.push_hard_break()?,
            Event::Rule => self.push_rule()?,
            Event::InlineHtml(h) => self.inline_html(&h)?,
            Event::Html(h) => match &mut self.html_block {
                Some((buf, _)) => buf.push_str(&h),
                None => self.refuse(Construct::HtmlBlock)?,
            },
            Event::FootnoteReference(_) => self.refuse(Construct::Footnote)?,
            // An item's marker is found when the item opens (pulldown emits
            // it inside whatever paragraph comes first, or not at all).
            Event::TaskListMarker(checked) => self.claim_task_marker(checked)?,
            _ => self.refuse(Construct::Other)?, // math (not enabled)
        }
        Ok(())
    }

    fn start(&mut self, tag: Tag<'_>) -> Result<(), MarkdownError> {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush_inline()?;
                let attrs = Attrs::from_iter([("level", AttrValue::Int(heading_level(level)))]);
                self.open_inline("heading", attrs, false);
            }
            Tag::Paragraph => {
                self.flush_inline()?;
                self.open_inline("paragraph", Attrs::new(), false);
            }
            Tag::CodeBlock(kind) => {
                self.flush_inline()?;
                let attrs = match kind {
                    CodeBlockKind::Fenced(lang) if !lang.is_empty() => {
                        Attrs::from_iter([("language", AttrValue::from(lang.to_string()))])
                    }
                    _ => Attrs::new(),
                };
                self.open_inline("code_block", attrs, true);
            }
            // Each container asks for the levels it and the containers its
            // children must be take, so a list kept has room for its items
            // and a table for its rows and cells (`depth.rs`).
            Tag::BlockQuote(_) => {
                self.flush_inline()?;
                self.open_container("blockquote", Attrs::new(), 1)?;
            }
            Tag::List(start) => {
                self.flush_inline()?;
                match start {
                    Some(s) => self.open_container(
                        "ordered_list",
                        Attrs::from_iter([("start", AttrValue::Int(s as i64))]),
                        2,
                    )?,
                    None => self.open_container("bullet_list", Attrs::new(), 2)?,
                };
            }
            Tag::Item => {
                self.flush_inline()?;
                let task = task_marker_at(self.source, self.range.start);
                if self.open_container("list_item", Attrs::new(), 1)? {
                    self.top_mut().task = task;
                } else {
                    self.flatten_task_marker(task);
                }
            }
            Tag::Table(aligns) => {
                self.flush_inline()?;
                self.table_aligns.push(aligns);
                self.open_container("table", Attrs::new(), 3)?;
            }
            Tag::TableHead => {
                self.in_table_head = true;
                self.cell_index = 0;
                self.open_container("table_row", Attrs::new(), 2)?;
            }
            Tag::TableRow => {
                self.cell_index = 0;
                self.open_container("table_row", Attrs::new(), 2)?;
            }
            Tag::TableCell => {
                let cell = if self.in_table_head {
                    "table_header_cell"
                } else {
                    "table_cell"
                };
                self.open_container(cell, Attrs::new(), 1)?;
                // GFM cells hold inline content directly; the schema's cells hold
                // blocks, so the content goes into one paragraph.
                let align = self
                    .table_aligns
                    .last()
                    .and_then(|a| a.get(self.cell_index))
                    .copied()
                    .unwrap_or(Alignment::None);
                let mut attrs = Attrs::new();
                // `:---` is an explicit left (GFM's `align="left"`), kept apart
                // from an unaligned `---` column, as in HTML (#2210).
                let align = match align {
                    Alignment::Left => Some("left"),
                    Alignment::Center => Some("center"),
                    Alignment::Right => Some("right"),
                    Alignment::None => None,
                };
                if let Some(a) = align
                    && self
                        .schema
                        .node_type("paragraph")
                        .is_some_and(|nt| nt.spec().attrs.contains_key("text_align"))
                {
                    attrs = Attrs::from_iter([("text_align", AttrValue::from(a.to_string()))]);
                }
                self.open_inline("paragraph", attrs, false);
            }
            Tag::HtmlBlock => {
                self.flush_inline()?;
                self.html_block = Some((String::new(), self.range.clone()));
            }
            Tag::Strong => self.add_md_mark("bold", Attrs::new())?,
            Tag::Emphasis => self.add_md_mark("italic", Attrs::new())?,
            Tag::Strikethrough => self.add_md_mark("strike", Attrs::new())?,
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                // Mirror the HTML ingress whitelist: a javascript:/vbscript:/data:
                // href never enters the model. On rejection the link mark is simply
                // not pushed (children parse transparently); the matching End(Link)
                // `remove_mark("link")` is then a harmless no-op.
                if self.image.is_some() {
                    // A link inside an image's alt text: only the text survives.
                } else if is_safe_url(&dest_url, false) {
                    let href = if link_type == LinkType::Email {
                        format!("mailto:{dest_url}")
                    } else {
                        dest_url.to_string()
                    };
                    let mut pairs: Vec<(&str, AttrValue)> = vec![("href", AttrValue::from(href))];
                    if !title.is_empty() {
                        pairs.push(("title", AttrValue::from(title.to_string())));
                    }
                    self.add_md_mark("link", Attrs::from_iter(pairs))?;
                    self.link_carried = Some(false);
                } else {
                    self.refuse(Construct::UnsafeLink)?;
                }
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                if self.image.is_none() {
                    self.image = Some((dest_url.to_string(), title.to_string(), String::new()));
                }
            }
            Tag::FootnoteDefinition(_) => self.refuse(Construct::Footnote)?,
            _ => self.refuse(Construct::Other)?,
        }
        Ok(())
    }

    fn end(&mut self, tag_end: TagEnd) -> Result<(), MarkdownError> {
        match tag_end {
            TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::CodeBlock => self.flush_inline()?,
            TagEnd::List(_) => {
                self.flush_inline()?;
                if !self.close_flattened()? {
                    self.pop_list()?;
                }
            }
            TagEnd::BlockQuote(_) | TagEnd::Item => {
                self.flush_inline()?;
                self.close_container()?;
            }
            TagEnd::TableCell => {
                self.flush_inline()?;
                self.close_container()?;
                self.cell_index += 1;
            }
            TagEnd::TableHead => {
                self.close_container()?;
                self.in_table_head = false;
            }
            TagEnd::TableRow => self.close_container()?,
            TagEnd::Table => {
                self.close_container()?;
                self.table_aligns.pop();
            }
            TagEnd::HtmlBlock => {
                if let Some((html, range)) = self.html_block.take() {
                    let breaks = br_only_block(&html);
                    if breaks.is_none()
                        && let Some(blocks) = self.html_br_led(&html, &range)?
                    {
                        return self.place_br_led(blocks, range);
                    }
                    // A flattened item's task marker this block follows
                    // starts the paragraph it is, or is a line of its own.
                    self.place_flat_marker_at_html(breaks.is_some())?;
                    if let Some(breaks) = breaks {
                        // `<br>` alone on a line is CommonMark's HTML block; the
                        // writer writes a textblock of only hard breaks that way.
                        // The block's start flushed any paragraph, so the only
                        // one open here is the one a flattened marker started.
                        self.ensure_inline();
                        for _ in 0..breaks {
                            self.push_hard_break()?;
                        }
                        self.flush_inline()?;
                        return Ok(());
                    }
                    if let Some(atoms) = self.html_div_atoms(&html) {
                        self.top_mut().children.extend(atoms);
                        return Ok(());
                    }
                    match self.html_tables(&html, &range)? {
                        Some(tables) => self.place_html_blocks(tables, range)?,
                        None => self.refuse_at(Construct::HtmlBlock, range)?,
                    }
                }
            }
            TagEnd::Image => {
                if let Some((src, title, alt)) = self.image.take() {
                    // Unsafe src → drop the image entirely. The alt text was captured
                    // into the image buffer (not leaked into the paragraph) so nothing
                    // dangerous and nothing stray remains.
                    if is_safe_url(&src, true) {
                        self.push_image(&src, &title, &alt)?;
                    } else {
                        self.refuse(Construct::UnsafeImage)?;
                    }
                }
            }
            TagEnd::Strong => self.remove_mark("bold"),
            TagEnd::Emphasis => self.remove_mark("italic"),
            TagEnd::Strikethrough => self.remove_mark("strike"),
            // A link inside an image's alt text never opened.
            TagEnd::Link if self.image.is_none() => {
                self.remove_mark("link");
                // A link with nothing in it is dropped, `href` and all.
                if self.link_carried.take() == Some(false) {
                    self.refuse(Construct::Other)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Node, MarkdownError> {
        self.flush_inline()?;
        // Close any containers the (malformed) input left open.
        self.flat.clear();
        while self.containers.len() > 1 {
            self.pop_container()?;
        }
        let doc = self.containers.pop().expect("doc container");
        let children = self.ensure_block_plus(doc.children)?;
        Ok(self.make_node("doc", Attrs::new(), Fragment::from_children(children))?)
    }
}

impl Container {
    fn new(type_name: &'static str, attrs: Attrs, start: usize) -> Self {
        Self {
            type_name,
            attrs,
            children: Vec::new(),
            start,
            task: None,
            task_settled: false,
            item_tasks: Vec::new(),
        }
    }
}

/// The task marker a list item starting at `start` opens with, if its source
/// does: the bullet (`-`, `*`, `+`, or up to nine digits and `.` or `)`),
/// spaces or tabs, then `[ ]`, `[x]` or `[X]` and a space, tab, VT or FF
/// (pulldown-cmark's rule), or the end of the line (a `bare` marker, which
/// pulldown reads as text).
fn task_marker_at(source: &str, start: usize) -> Option<TaskMarker> {
    let bytes = source.as_bytes();
    let mut i = start;
    let skip_ws = |mut i: usize| {
        while matches!(bytes.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        i
    };
    i = skip_ws(i);
    match bytes.get(i)? {
        b'-' | b'*' | b'+' => i += 1,
        b'0'..=b'9' => {
            let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(bytes.get(i + digits), Some(b'.' | b')')) {
                return None;
            }
            i += digits + 1;
        }
        _ => return None,
    }
    let after_bullet = skip_ws(i);
    if after_bullet == i {
        return None;
    }
    i = after_bullet;
    let checked = match bytes.get(i..i + 3)? {
        // pulldown takes a tab, VT or FF between the brackets too.
        [b'[', b' ' | b'\t' | 0x0b | 0x0c, b']'] => false,
        b"[x]" | b"[X]" => true,
        _ => return None,
    };
    let range = i..i + 3;
    let bare = match bytes.get(i + 3) {
        Some(b' ' | b'\t' | 0x0b | 0x0c) => false,
        None | Some(b'\n' | b'\r') => true,
        Some(_) => return None,
    };
    Some(TaskMarker {
        checked,
        range,
        bare,
    })
}

fn heading_level(level: HeadingLevel) -> i64 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

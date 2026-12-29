//! How each mark is written: Markdown delimiters, HTML tags, links, images and code spans.

use super::escape::*;
use super::inline::Ctx;
use crate::model::{Mark, Node};
use crate::schema::SpanAttrs;
use crate::serialize::html::{is_safe_css_color, mark_span_attrs, span_tag};

/// The marks of `node` written as Markdown runs (bold, italic, strike, link)
/// and as HTML tags, each in schema order. `code` is written as the text itself.
pub(super) fn syntax_marks(node: &Node) -> (Vec<Mark>, Vec<Mark>) {
    let mut md = Vec::new();
    let mut html = Vec::new();
    for m in node.marks() {
        match m.type_name() {
            "bold" | "italic" | "strike" | "link" => md.push(m.clone()),
            // A colour that would not read back is not written (see `open_mark`).
            "text_color" if !mark_color(m).is_some_and(is_safe_css_color) => {}
            "underline" | "highlight" | "text_color" | "subscript" | "superscript" => {
                html.push(m.clone())
            }
            _ if mark_span_attrs(m).is_some() => html.push(m.clone()),
            _ => {}
        }
    }
    (md, html)
}

/// How many inline nodes from `i` on carry `mark` (hard breaks continue a run).
pub(super) fn run_length(nodes: &[Node], i: usize, mark: &Mark) -> usize {
    nodes[i..]
        .iter()
        .take_while(|n| n.type_name() == "hard_break" || n.marks().contains(mark))
        .count()
}

/// A delimiter mark's Markdown syntax and the HTML tag written when that would
/// not flank; `None` for any other mark.
pub(super) fn delim_syntax(mark: &Mark) -> Option<(&'static str, &'static str)> {
    match mark.type_name() {
        "bold" => Some(("**", "strong")),
        "italic" => Some(("*", "em")),
        "strike" => Some(("~~", "s")),
        _ => None,
    }
}

/// A run of `len` delimiter characters `ch` between `prev` and `next` (`None`:
/// the start or end of the inline content), with whether each neighbour counts
/// as punctuation.
pub(super) struct Run {
    pub(super) ch: char,
    pub(super) len: usize,
    pub(super) prev: Option<char>,
    pub(super) next: Option<char>,
    pub(super) prev_punct: bool,
    pub(super) next_punct: bool,
    pub(super) cell: bool,
}

impl Run {
    /// Whether the run can open emphasis or strikethrough, as pulldown-cmark 0.12
    /// decides it (`delim_run_can_open`).
    pub(super) fn can_open(&self) -> bool {
        let Some(next) = self.next else {
            return false;
        };
        if next.is_whitespace() {
            return false;
        }
        let Some(prev) = self.prev else {
            return true;
        };
        if self.cell && next == '|' {
            return false;
        }
        if (self.ch == '*' && !self.next_punct) || (self.ch == '~' && self.len > 1) {
            return true;
        }
        prev.is_whitespace() || self.prev_punct
    }

    /// Whether the run can close (`delim_run_can_close`).
    pub(super) fn can_close(&self) -> bool {
        let Some(prev) = self.prev else {
            return false;
        };
        if prev.is_whitespace() {
            return false;
        }
        let Some(next) = self.next else {
            return true;
        };
        if self.cell && next == '|' {
            return true;
        }
        if (self.ch == '*' || (self.ch == '~' && self.len > 1)) && !self.prev_punct {
            return true;
        }
        next.is_whitespace() || self.next_punct
    }
}

/// Whether CommonMark counts `c` as punctuation: one answer for ASCII, letters,
/// digits and whitespace, both for any other character (Unicode punctuation and
/// symbols, which this crate has no table for), so a run is written as Markdown
/// only when it flanks either way.
pub(super) fn punctuation_readings(c: Option<char>) -> &'static [bool] {
    match c {
        Some(c) if c.is_ascii() => {
            if c.is_ascii_punctuation() {
                &[true]
            } else {
                &[false]
            }
        }
        Some(c) if !c.is_alphanumeric() && !c.is_whitespace() => &[false, true],
        _ => &[false],
    }
}

/// A mark written as a Markdown delimiter run, which whitespace must not touch.
pub(in crate::serialize::markdown) fn is_delimiter(mark: &Mark) -> bool {
    matches!(mark.type_name(), "bold" | "italic" | "strike")
}

pub(in crate::serialize::markdown) fn open_mark(mark: &Mark) -> String {
    match mark.type_name() {
        "bold" => "**".to_string(),
        "italic" => "*".to_string(),
        "strike" => "~~".to_string(),
        "link" => "[".to_string(),
        "underline" => "<u>".to_string(),
        // Only a colour `is_safe_css_color` accepts is written: the attribute
        // can arrive unchecked (a `DocNode`, a collaboration peer), and the
        // value lands inside raw HTML. A `text_color` without one is not
        // written at all (`syntax_marks`).
        "highlight" => match mark_color(mark).filter(|c| is_safe_css_color(c)) {
            Some(c) => format!("<mark style=\"background-color:{c}\">"),
            None => "<mark>".to_string(),
        },
        "text_color" => match mark_color(mark).filter(|c| is_safe_css_color(c)) {
            Some(c) => format!("<span style=\"color:{c}\">"),
            None => String::new(),
        },
        "subscript" => "<sub>".to_string(),
        "superscript" => "<sup>".to_string(),
        // An app's own mark (`MarkSpan`).
        _ => mark_span_attrs(mark).map_or(String::new(), |attrs| markdown_span_tag(&attrs)),
    }
}

/// The opening `<span>` of an app's own mark, on one line and safe in a table
/// cell: a `|` in a value would split the row and a blank line would end the
/// paragraph, inside the tag, so both are written as character references.
fn markdown_span_tag(attrs: &SpanAttrs) -> String {
    span_tag(attrs)
        .replace('|', "&#124;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

/// A colour mark's `color`, trimmed.
pub(super) fn mark_color(mark: &Mark) -> Option<&str> {
    mark.attrs.get_str("color").map(str::trim)
}

pub(in crate::serialize::markdown) fn close_mark(mark: &Mark, ctx: Ctx) -> String {
    match mark.type_name() {
        "bold" => "**".to_string(),
        "italic" => "*".to_string(),
        "strike" => "~~".to_string(),
        "link" => {
            let href = mark.attrs.get_str("href").unwrap_or("");
            let title = mark.attrs.get_str("title").unwrap_or("");
            format!("]({})", link_target(href, title, ctx))
        }
        "underline" => "</u>".to_string(),
        "highlight" => "</mark>".to_string(),
        "text_color" => "</span>".to_string(),
        "subscript" => "</sub>".to_string(),
        "superscript" => "</sup>".to_string(),
        _ if mark_span_attrs(mark).is_some() => "</span>".to_string(),
        _ => String::new(),
    }
}

/// `href "title"`, with the href in angle brackets when it holds spaces or
/// parentheses.
pub(super) fn link_target(href: &str, title: &str, ctx: Ctx) -> String {
    let mut s = if href.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>'))
    {
        let inner = href
            .replace('\\', "\\\\")
            .replace('<', "\\<")
            .replace('>', "\\>");
        format!("<{inner}>")
    } else {
        href.to_string()
    };
    if !title.is_empty() {
        let t = title
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "&#10;")
            .replace('\r', "&#13;");
        s.push_str(&format!(" \"{t}\""));
    }
    if ctx == Ctx::Cell {
        s = s.replace('|', "\\|");
    }
    s
}

pub(super) fn image_md(node: &Node, ctx: Ctx) -> String {
    let src = node.attrs().get_str("src").unwrap_or("");
    let alt = node.attrs().get_str("alt").unwrap_or("");
    let title = node.attrs().get_str("title").unwrap_or("");
    format!(
        "![{}]({})",
        escape_text(alt, ctx, false),
        link_target(src, title, ctx)
    )
}

/// A code span that reads back as exactly `text`.
pub(super) fn code_span(text: &str, ctx: Ctx) -> String {
    let text = if ctx == Ctx::Cell {
        text.replace('|', "\\|")
    } else {
        text.to_string()
    };
    let ticks = "`".repeat(longest_run(&text, '`') + 1);
    // CommonMark strips one space from each side when both sides have one, and a
    // backtick at an edge would join the fence: pad with a space either way.
    let pad = text.starts_with('`')
        || text.ends_with('`')
        || (text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty());
    if pad {
        format!("{ticks} {text} {ticks}")
    } else {
        format!("{ticks}{text}{ticks}")
    }
}

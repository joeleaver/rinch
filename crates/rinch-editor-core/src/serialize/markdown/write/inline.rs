//! Inline content: text, marks and atoms of one textblock.

use super::escape::*;
use super::marks::*;
use crate::model::{Mark, Node};

/// Where inline content is written: escaping differs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::serialize::markdown) enum Ctx {
    /// A paragraph: its first text starts a line.
    Block,
    /// A heading: as a paragraph, and a trailing `#` run must not close it.
    Heading,
    /// A pipe-table cell: `|` must be escaped; nothing starts a line.
    Cell,
}

/// Inline markdown for a textblock's content.
///
/// Every mark is one element of a single stack, the way the HTML it stands
/// for must nest: the delimiter runs (bold, italic, strike), a link's brackets
/// and the HTML tags (`<u>`, `<mark>`, …) alike. Marks are opened and closed
/// as runs, not per text node, so `**a *b* c**` comes out as written. The stack
/// is kept in the order the marks end, the one that runs longest outermost
/// (ties: a tag outside a link, a link outside a delimiter): a mark that opens
/// and runs past the end of ones already open closes those first and reopens
/// them inside itself, so each mark closes only where it ends and nothing ever
/// closes across another (`<u>a</u><mark><u>b</u>c</mark>`, `**a**<u>**b**c</u>`,
/// #3543). A link is never split: what it outlives is closed before its `[`
/// and reopened inside, and a mark opened inside it that runs on past it is
/// closed before its `](url)` and reopened after (`[a <u>b</u>](u)<u>c</u>`,
/// #3534). Whitespace at the edge of a bold, italic or strike run is moved
/// outside its delimiters (CommonMark does not read `**a **` as bold), but
/// stays inside a link and a tag, which flank nothing (`[a ](u)`, and `[ ](u)`
/// for a link on white space alone). Where a delimiter still would not flank,
/// [`InlineWriter::finish`] writes its run as tags.
pub(super) fn inline_to_md(block: &Node, ctx: Ctx) -> String {
    let nodes = block.content().children();
    let mut w = InlineWriter {
        out: String::new(),
        open: Vec::new(),
        pending_ws: String::new(),
        line_start: ctx != Ctx::Cell,
        ctx,
        delims: Vec::new(),
        pairs: 0,
    };
    for (i, node) in nodes.iter().enumerate() {
        if node.type_name() == "hard_break" {
            // A `\` break needs a line after it with something on it, and a
            // heading has one line: a `<br>` instead (the reader takes it).
            let content_follows = nodes[i + 1..].iter().any(|n| match n.text() {
                Some(t) => !t.trim_matches([' ', '\t']).is_empty(),
                None => n.type_name() != "hard_break",
            });
            if ctx == Ctx::Heading || !content_follows {
                w.flush_ws();
                w.write_raw("<br>");
                continue;
            }
            // A delimiter cannot close at the start of the next line: close the
            // marks the content after the break does not continue.
            let next = nodes[i + 1..]
                .iter()
                .find(|n| n.type_name() != "hard_break")
                .map(written_marks)
                .unwrap_or_default();
            let keep = w.common_prefix(&next);
            w.close_to(keep, &next);
            w.flush_ws();
            w.out.push_str("\\\n");
            w.line_start = ctx != Ctx::Cell;
            continue;
        }
        let marks = written_marks(node);
        // The marks of the run before (a hard break continues a run): a
        // delimiter it has as well is reopened here, not started.
        let before = nodes[..i]
            .iter()
            .rev()
            .find(|n| n.type_name() != "hard_break")
            .map(written_marks)
            .unwrap_or_default();
        let is_code_text = node.is_text() && node.marks().iter().any(|m| m.type_name() == "code");
        let keep = w.common_prefix(&marks);
        w.close_to(keep, &marks);
        // Pending whitespace belongs to the previous run: inside the marks it
        // continues and, as `close_to` placed it, the tags and link it ends.
        w.flush_ws();
        if let Some(text) = node.text()
            && !is_code_text
            && text.chars().all(char::is_whitespace)
        {
            // A whitespace-only run starts no delimiter (`** **` is not bold),
            // but it does open its tags and its link: `[ ](url)` reads back as
            // a link on the space, and the `href` would otherwise be lost
            // (#3523). It reopens a delimiter the run before also has.
            for m in w.marks_to_open(nodes, i, &marks, Some(&before)) {
                w.start_mark(&m);
            }
            w.pending_ws.push_str(text);
            continue;
        }
        let to_open = w.marks_to_open(nodes, i, &marks, None);
        let (lead, core, trail) = match node.text() {
            Some(t) if !is_code_text => split_ws(t),
            _ => ("", node.text().unwrap_or(""), ""),
        };
        // Leading whitespace goes inside every link and tag opened here (`**[
        // a](u)`, `[ **a**](u)` and `<u> **a**</u>` all flank, and the space
        // keeps its marks), and inside a delimiter the run before also has,
        // reopened here, the white space being in the middle of its run
        // (`**a**<mark><strong> c</strong>d</mark>`: `finish` writes tags where
        // the delimiter would not flank); outside the delimiters that start
        // here, inside those.
        let ws_at = to_open
            .iter()
            .rposition(|m| !is_delimiter(m) || before.contains(m))
            .map_or(0, |k| k + 1);
        for (k, m) in to_open.iter().enumerate() {
            if k == ws_at {
                w.write_ws(lead);
            }
            w.start_mark(m);
        }
        if ws_at == to_open.len() {
            w.write_ws(lead);
        }
        if is_code_text {
            w.write_raw(&code_span(core, ctx));
        } else if node.is_text() {
            let escaped = escape_text(core, ctx, w.line_start);
            w.write_raw(&escaped);
        } else if node.type_name() == "image" {
            w.write_raw(&image_md(node, ctx));
        }
        w.pending_ws.push_str(trail);
    }
    w.close_to(0, &[]);
    w.flush_ws();
    w.finish()
}

/// The marks of `node` that are written: the Markdown runs, then the HTML
/// tags, each in schema order ([`syntax_marks`]).
fn written_marks(node: &Node) -> Vec<Mark> {
    let (mut md, html) = syntax_marks(node);
    md.extend(html);
    md
}

/// Which of the marks open at a tie is written outermost: a tag, then a link,
/// then a delimiter.
fn nesting_kind(m: &Mark) -> u8 {
    match m.type_name() {
        "link" => 1,
        _ if is_delimiter(m) => 2,
        _ => 0,
    }
}

pub(super) struct InlineWriter {
    out: String,
    /// Open marks, outermost first: delimiter runs, a link and HTML tags.
    open: Vec<Mark>,
    /// Trailing whitespace of the last run, written once its delimiters close.
    pending_ws: String,
    line_start: bool,
    ctx: Ctx,
    /// Where each bold, italic and strike delimiter goes in `out`, in order. They
    /// are written by [`InlineWriter::finish`], which can only tell once the
    /// characters on both sides are known whether a delimiter run flanks.
    delims: Vec<Delim>,
    /// Pairs opened so far (the next pair's id).
    pairs: usize,
}

/// A bold, italic or strike delimiter, written at `pos` in the output.
pub(super) struct Delim {
    pos: usize,
    /// Its opening and closing delimiter share the id.
    pair: usize,
    /// `*`, `**` or `~~`.
    md: &'static str,
    /// The tag written instead when the delimiter would not flank.
    tag: &'static str,
    open: bool,
}

impl InlineWriter {
    /// The marks of node `i` to open, outermost first, from `marks`, the
    /// node's written marks; any open mark that ends before one of them is
    /// closed here and returned among them, so the stack stays in the order
    /// its marks end. An open link is never closed early: inside it, the marks
    /// count as ending where it does, and the ones that run on past it close
    /// at its `](url)`. With `reopen_only` (a whitespace-only run, given the
    /// marks of the run before) no delimiter is opened but one of those.
    fn marks_to_open(
        &mut self,
        nodes: &[Node],
        i: usize,
        marks: &[Mark],
        reopen_only: Option<&[Mark]>,
    ) -> Vec<Mark> {
        let link = self.open.iter().position(|m| m.type_name() == "link");
        let cap = link.map(|k| run_length(nodes, i, &self.open[k]));
        let floor = link.map_or(0, |k| k + 1);
        let run = |m: &Mark| {
            let r = run_length(nodes, i, m);
            cap.map_or(r, |c| r.min(c))
        };
        let mut to_open: Vec<Mark> = marks
            .iter()
            .filter(|m| !self.open.contains(m))
            .cloned()
            .collect();
        if let Some(longest) = to_open.iter().map(run).max()
            && let Some(j) = (floor..self.open.len()).find(|&k| run(&self.open[k]) < longest)
        {
            // Nothing is pending: the caller flushed it.
            to_open.extend(self.close_to(j, marks));
        }
        to_open.retain(|m| !is_delimiter(m) || reopen_only.is_none_or(|b| b.contains(m)));
        let rank = |m: &Mark| marks.iter().position(|x| x == m);
        to_open.sort_by(|a, b| {
            run(b)
                .cmp(&run(a))
                .then(nesting_kind(a).cmp(&nesting_kind(b)))
                .then(rank(a).cmp(&rank(b)))
        });
        to_open
    }

    /// Open a mark: a delimiter recorded for [`Self::finish`], a link's `[`
    /// or an HTML tag.
    fn start_mark(&mut self, m: &Mark) {
        match delim_syntax(m) {
            Some((md, tag)) => {
                self.delims.push(Delim {
                    pos: self.out.len(),
                    pair: self.pairs,
                    md,
                    tag,
                    open: true,
                });
                self.pairs += 1;
                self.line_start = false;
            }
            None => {
                if m.type_name() == "link" {
                    self.escape_trailing_bang();
                }
                self.write_raw(&open_mark(m));
            }
        }
        self.open.push(m.clone());
    }

    /// Close a mark opened with [`Self::start_mark`].
    fn end_mark(&mut self, m: &Mark) {
        match delim_syntax(m) {
            Some((md, tag)) => {
                let pair = self
                    .delims
                    .iter()
                    .rev()
                    .find(|d| d.open && d.md == md)
                    .map(|d| d.pair)
                    .expect("a closed delimiter was opened");
                self.delims.push(Delim {
                    pos: self.out.len(),
                    pair,
                    md,
                    tag,
                    open: false,
                });
                self.line_start = false;
            }
            None => {
                let s = close_mark(m, self.ctx);
                self.write_raw(&s);
            }
        }
    }

    /// The output with every delimiter written: as Markdown where the run it
    /// joins flanks the way CommonMark needs (an opener left-flanking, a closer
    /// right-flanking, never both kinds in one run), and otherwise, for both ends
    /// of its pair, as the HTML tag the reader also takes (`<strong>`, `<em>`,
    /// `<s>`). So `x**[a](u)**s` and `*~~a~~*b`, which CommonMark reads as
    /// literal asterisks, are written with tags instead.
    fn finish(self) -> String {
        let delims = self.delims;
        if delims.is_empty() {
            return self.out;
        }
        let out = self.out;
        let mut as_tag = vec![false; self.pairs];
        let rendered = |d: &Delim, as_tag: &[bool]| -> String {
            match (as_tag[d.pair], d.open) {
                (false, _) => d.md.to_string(),
                (true, true) => format!("<{}>", d.tag),
                (true, false) => format!("</{}>", d.tag),
            }
        };
        let slot = |ch: char| usize::from(ch == '~');
        loop {
            let mut changed = false;
            // Markdown runs of each character (`*`, `~`) open before `i`.
            let mut open = [0usize; 2];
            let mut counted = vec![false; self.pairs];
            let mut i = 0;
            while i < delims.len() {
                if as_tag[delims[i].pair] {
                    let d = &delims[i];
                    if !d.open && counted[d.pair] {
                        open[slot(d.md.chars().next().unwrap_or('*'))] -= 1;
                    }
                    i += 1;
                    continue;
                }
                // The run: adjacent Markdown delimiters of one character.
                let ch = delims[i].md.chars().next().unwrap_or('*');
                let mut j = i + 1;
                while j < delims.len()
                    && delims[j].pos == delims[i].pos
                    && !as_tag[delims[j].pair]
                    && delims[j].md.starts_with(ch)
                {
                    j += 1;
                }
                let pos = delims[i].pos;
                let prev = if i > 0 && delims[i - 1].pos == pos {
                    rendered(&delims[i - 1], &as_tag).chars().last()
                } else {
                    out[..pos].chars().last()
                };
                let next = if j < delims.len() && delims[j].pos == pos {
                    rendered(&delims[j], &as_tag).chars().next()
                } else {
                    out[pos..].chars().next()
                };
                let len: usize = delims[i..j].iter().map(|d| d.md.len()).sum();
                let cell = self.ctx == Ctx::Cell;
                let opens = delims[i..j].iter().any(|d| d.open);
                let closes = delims[i..j].iter().any(|d| !d.open);
                // Runs of this character still open, other than the ones
                // this run closes.
                let others_open = open[slot(ch)]
                    - delims[i..j]
                        .iter()
                        .filter(|d| !d.open && counted[d.pair])
                        .count()
                    > 0;
                // Whichever way an unknown character counts as punctuation.
                let ok = !(opens && closes)
                    && punctuation_readings(prev).iter().all(|&pp| {
                        punctuation_readings(next).iter().all(|&np| {
                            let run = Run {
                                ch,
                                len,
                                prev,
                                next,
                                prev_punct: pp,
                                next_punct: np,
                                cell,
                            };
                            let wanted = if opens {
                                run.can_open()
                            } else {
                                run.can_close()
                            };
                            // A run that can both open and close is paired by
                            // CommonMark's rule of 3, which the writer does not
                            // model: with another run of its character open it
                            // can pair with that one (`***b*é*c***`), and
                            // between two punctuation characters with one it
                            // was not written for (`***'#*<…*\\*<***`).
                            let both = run.can_open() && run.can_close() && others_open;
                            wanted && !both
                        })
                    });
                if !ok {
                    for d in &delims[i..j] {
                        as_tag[d.pair] = true;
                    }
                    changed = true;
                }
                for d in &delims[i..j] {
                    if d.open && !as_tag[d.pair] {
                        counted[d.pair] = true;
                        open[slot(ch)] += 1;
                    } else if !d.open && counted[d.pair] {
                        open[slot(ch)] -= 1;
                    }
                }
                i = j;
            }
            if !changed {
                break;
            }
        }
        let mut s = String::with_capacity(out.len() + delims.len() * 4);
        let mut at = 0;
        for d in &delims {
            s.push_str(&out[at..d.pos]);
            at = d.pos;
            s.push_str(&rendered(d, &as_tag));
        }
        s.push_str(&out[at..]);
        s
    }

    fn write_raw(&mut self, s: &str) {
        // Spaces and tabs at the start of a line are CommonMark's to strip, and
        // written they would move the block: `-  a` puts a list item's content
        // one column right of its next block, four make a code block.
        let s = if self.line_start && self.ctx != Ctx::Cell {
            s.trim_start_matches([' ', '\t'])
        } else {
            s
        };
        if !s.is_empty() {
            self.out.push_str(s);
            self.line_start = false;
        }
    }

    /// Escape a `!` the output ends with, unless it is escaped already: `![`
    /// would open an image where a link was meant.
    fn escape_trailing_bang(&mut self) {
        if self.delims.last().is_some_and(|d| d.pos == self.out.len()) {
            // A delimiter goes between the `!` and the link.
            return;
        }
        let Some(head) = self.out.strip_suffix('!') else {
            return;
        };
        let backslashes = head.len() - head.trim_end_matches('\\').len();
        if backslashes % 2 == 0 {
            self.out.insert(self.out.len() - 1, '\\');
        }
    }

    fn flush_ws(&mut self) {
        let ws = std::mem::take(&mut self.pending_ws);
        self.write_ws(&ws);
    }

    /// Write whitespace from the text, a line break as an entity, as
    /// `escape_text` writes it.
    fn write_ws(&mut self, ws: &str) {
        if ws.contains(['\n', '\r']) {
            let ws = ws.replace('\n', "&#10;").replace('\r', "&#13;");
            self.write_raw(&ws);
        } else {
            self.write_raw(ws);
        }
    }

    /// How many of the open marks (from the outside) `marks` keeps.
    fn common_prefix(&self, marks: &[Mark]) -> usize {
        self.open.iter().take_while(|m| marks.contains(m)).count()
    }

    /// Close open marks down to `keep`, innermost first, and return them,
    /// outermost first. Pending whitespace lands inside every link and tag
    /// that closes and every delimiter that `next` (the marks of what follows)
    /// continues, the white space being in the middle of its run there, and
    /// outside every delimiter that ends: before the innermost of the others
    /// that closes (`[**a** ](u)`, `**[a ](u)**`, whose `**` follows the `)`,
    /// `<u>**a** </u>`), and with none closing, once the last delimiter is
    /// closed.
    fn close_to(&mut self, keep: usize, next: &[Mark]) -> Vec<Mark> {
        if self.open.len() <= keep {
            return Vec::new();
        }
        let mut closing: Vec<Mark> = self.open.drain(keep..).rev().collect();
        let first_other = closing
            .iter()
            .position(|m| !is_delimiter(m) || next.contains(m));
        let last_delim = closing.iter().rposition(is_delimiter);
        for (k, m) in closing.iter().enumerate() {
            if Some(k) == first_other {
                self.flush_ws();
            }
            self.end_mark(m);
            if first_other.is_none() && Some(k) == last_delim {
                self.flush_ws();
            }
        }
        closing.reverse();
        closing
    }
}

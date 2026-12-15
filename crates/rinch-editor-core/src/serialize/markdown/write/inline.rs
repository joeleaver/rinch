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
/// Markdown marks (bold, italic, strike, link) are opened and closed as runs,
/// not per text node, so `**a *b* c**` comes out as written; the one that runs
/// longer is opened outside. The HTML marks are tags the reader takes one at a
/// time, so they need not nest with the delimiter runs and are opened and
/// closed where they start and end; but they nest with a link, as an `<a>`
/// must: a tag that does not run over the whole link is closed before its `[`
/// and reopened inside, and one opened inside is closed before its `](url)`
/// and reopened after (`[a <u>b</u>](u)<u>c</u>`, #3534). Whitespace at the
/// edge of a bold, italic or strike run is moved outside its delimiters
/// (CommonMark does not read `**a **` as bold), but stays inside a link, whose
/// brackets flank nothing (`[a ](u)`, and `[ ](u)` for a link on white space
/// alone). Where a delimiter still would not flank, [`InlineWriter::finish`]
/// writes its run as tags.
pub(super) fn inline_to_md(block: &Node, ctx: Ctx) -> String {
    let nodes = block.content().children();
    let mut w = InlineWriter {
        out: String::new(),
        active: Vec::new(),
        html: Vec::new(),
        pending_ws: String::new(),
        line_start: ctx != Ctx::Cell,
        ctx,
        delims: Vec::new(),
        pairs: 0,
        link_floor: 0,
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
            // runs the content after the break does not continue.
            let next_md = nodes[i + 1..]
                .iter()
                .find(|n| n.type_name() != "hard_break")
                .map(|n| syntax_marks(n).0)
                .unwrap_or_default();
            let keep = w.common_prefix(&next_md);
            w.close_md_to(keep);
            w.flush_ws();
            w.out.push_str("\\\n");
            w.line_start = ctx != Ctx::Cell;
            continue;
        }
        let (md_marks, html_marks) = syntax_marks(node);
        let is_code_text = node.is_text() && node.marks().iter().any(|m| m.type_name() == "code");
        if let Some(text) = node.text()
            && !is_code_text
            && text.chars().all(char::is_whitespace)
        {
            // A whitespace-only run opens no delimiters (`** **` is not bold),
            // but it does open its link: `[ ](url)` reads back as a link on the
            // space, and the `href` would otherwise be lost (#3523).
            let keep = w.common_prefix(&md_marks);
            w.close_md_to(keep);
            // Whitespace still pending belongs to the run before, as below.
            w.flush_ws();
            w.set_html(&html_outside_link(
                nodes,
                i,
                &w.active,
                &md_marks,
                &html_marks,
            ));
            for m in &md_marks {
                if m.type_name() == "link" && !w.active.contains(m) {
                    w.open_link(m, &html_marks);
                }
            }
            w.pending_ws.push_str(text);
            continue;
        }
        let keep = w.common_prefix(&md_marks);
        w.close_md_to(keep);
        // Pending whitespace belongs to the previous run: inside its HTML marks.
        w.flush_ws();
        w.set_html(&html_outside_link(
            nodes,
            i,
            &w.active,
            &md_marks,
            &html_marks,
        ));
        // Open the missing Markdown marks, the longest-running outermost.
        let mut to_open: Vec<(usize, usize, Mark)> = md_marks
            .iter()
            .enumerate()
            .filter(|(_, m)| !w.active.contains(m))
            .map(|(rank, m)| (run_length(nodes, i, m), rank, m.clone()))
            .collect();
        to_open.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then((b.2.type_name() == "link").cmp(&(a.2.type_name() == "link")))
                .then(a.1.cmp(&b.1))
        });
        let (lead, core, trail) = match node.text() {
            Some(t) if !is_code_text => split_ws(t),
            _ => ("", node.text().unwrap_or(""), ""),
        };
        // Leading whitespace goes inside the first link opened here (`**[ a](u)`
        // and `[ **a**](u)` both flank, and the space keeps its link), and
        // with none, before the first delimiter opened here.
        let ws_at = match to_open.iter().position(|(_, _, m)| m.type_name() == "link") {
            Some(link) => link + 1,
            None => to_open
                .iter()
                .position(|(_, _, m)| is_delimiter(m))
                .unwrap_or(to_open.len()),
        };
        for (k, (_, _, m)) in to_open.iter().enumerate() {
            if k == ws_at {
                w.write_ws(lead);
            }
            if m.type_name() == "link" {
                w.open_link(m, &html_marks);
            } else {
                w.open_md(m);
            }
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
    w.close_md_to(0);
    w.flush_ws();
    w.set_html(&[]);
    w.finish()
}

/// The HTML marks of node `i` to open before its Markdown marks: all of
/// `html`, except, where the node opens a link, the ones that do not run over
/// the whole link, which [`InlineWriter::open_link`] opens inside it.
fn html_outside_link(
    nodes: &[Node],
    i: usize,
    active: &[Mark],
    md: &[Mark],
    html: &[Mark],
) -> Vec<Mark> {
    match md
        .iter()
        .find(|m| m.type_name() == "link" && !active.contains(m))
    {
        Some(link) => {
            let spanning = html_marks_spanning(nodes, i, link);
            html.iter()
                .filter(|m| spanning.contains(m))
                .cloned()
                .collect()
        }
        None => html.to_vec(),
    }
}

pub(super) struct InlineWriter {
    out: String,
    /// Open Markdown marks, outermost first.
    active: Vec<Mark>,
    /// Open HTML marks, in the order they were opened.
    html: Vec<Mark>,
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
    /// How many of `html` were open when the open link's `[` was written: the
    /// ones above it are closed before its `](url)`. Set by each
    /// [`Self::open_link`]; meaningful only while a link is open.
    link_floor: usize,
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
    /// Open a link's `[`, then the HTML marks of `want` not open outside it
    /// (the caller opened those that run over the whole link, with
    /// [`html_outside_link`]).
    fn open_link(&mut self, m: &Mark, want: &[Mark]) {
        self.escape_trailing_bang();
        self.open_md(m);
        self.link_floor = self.html.len();
        self.set_html(want);
    }

    /// Open a Markdown mark: a delimiter recorded for [`Self::finish`], or a
    /// link's `[`.
    fn open_md(&mut self, m: &Mark) {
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
            None => self.write_raw(&open_mark(m)),
        }
        self.active.push(m.clone());
    }

    /// Close a Markdown mark opened with [`Self::open_md`].
    fn close_md(&mut self, m: &Mark) {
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
                // The tags opened inside the link close inside it, innermost
                // first; the next run reopens those it continues.
                let floor = self.link_floor.min(self.html.len());
                for h in self.html.split_off(floor).iter().rev() {
                    let s = close_mark(h, self.ctx);
                    self.write_raw(&s);
                }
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

    /// How many of the open Markdown marks (from the outside) `marks` keeps.
    fn common_prefix(&self, marks: &[Mark]) -> usize {
        self.active.iter().take_while(|m| marks.contains(m)).count()
    }

    /// Close open Markdown marks down to `keep`, innermost first. Pending
    /// whitespace lands outside every delimiter mark that closes and inside
    /// every link: before the innermost link that closes (`[**a** ](u)`,
    /// `**[a ](u)**`, whose `**` follows the `)`), and with no link closing,
    /// once the last delimiter is closed.
    fn close_md_to(&mut self, keep: usize) {
        if self.active.len() <= keep {
            return;
        }
        let closing: Vec<Mark> = self.active.drain(keep..).rev().collect();
        let first_link = closing.iter().position(|m| m.type_name() == "link");
        let last_delim = closing.iter().rposition(is_delimiter);
        for (k, m) in closing.iter().enumerate() {
            if Some(k) == first_link {
                self.flush_ws();
            }
            self.close_md(m);
            if first_link.is_none() && Some(k) == last_delim {
                self.flush_ws();
            }
        }
    }

    /// Close the HTML marks not in `want` and open the ones not yet open.
    fn set_html(&mut self, want: &[Mark]) {
        let mut k = 0;
        while k < self.html.len() {
            if want.contains(&self.html[k]) {
                k += 1;
            } else {
                let m = self.html.remove(k);
                let s = close_mark(&m, self.ctx);
                self.write_raw(&s);
            }
        }
        for m in want {
            if !self.html.contains(m) {
                self.write_raw(&open_mark(m));
                self.html.push(m.clone());
            }
        }
    }
}

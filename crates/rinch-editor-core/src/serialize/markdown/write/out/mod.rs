//! The Markdown writer's output: every line written once, already at its full
//! depth.
//!
//! A list item's and a blockquote's lines carry a prefix (the item's marker on
//! its first line and its indent on the rest, `> ` on every line of a quote),
//! and containers nest. The writer used to write a container's content to a
//! string of its own and then prefix every line of it, so each level copied
//! everything under it again: writing cost the depth times the output, and a
//! paragraph 60 lists deep allocated 3.5 GB for 12 MB of Markdown. [`MdOut`]
//! keeps the open containers as a stack of [`Frame`]s instead, and writes a
//! line's prefixes, outermost first, when its first character arrives.
//!
//! What a container used to do to its content, it still does, in the stream:
//!
//! - **Trailing whitespace is trimmed** at the end of every container and of
//!   the document: spaces, tabs and line endings, not a no-break space or
//!   other white space CommonMark keeps as text. Whitespace is held back ([`MdOut::write`] keeps it pending)
//!   until something that is not whitespace follows it, and dropped when the
//!   container it was written in closes first. The one space a trim kept, the
//!   one after an empty task item's `[ ]` (without it the marker is the text
//!   `[ ]`), is written with [`MdOut::write_solid`], never trimmed. (The old
//!   trim kept a space after any `[ ]` a line ended in; text never ends one in
//!   an unescaped `[ ]` or `[x]`, as `[` and `]` are always escaped, so only a
//!   marker did.)
//! - **Line endings**: each container split its content with [`str::lines`],
//!   which reads `\r\n` as a line ending and drops the `\r`. So a line ending
//!   inside `k` containers loses up to `k` of the `\r`s it ends with, one per
//!   level, as it did.
//! - **Blank lines**: an item writes nothing on a blank line of its content (no
//!   indent, no trailing spaces), a quote writes `>` and a space. A line is
//!   blank to every level inside the innermost quote around it, and not blank
//!   to that quote and every level outside it.
//! - **An item's first line** carries its marker, even when blank; newlines
//!   before an item's first line are dropped (an empty first paragraph would
//!   otherwise leave `- ` before a blank line, which ends the item). A task
//!   item whose first block is not a paragraph writes its marker alone on a
//!   line before it ([`MdOut::open_task_block`]), and a rule as that first
//!   block as `***` (`---` under the marker's line is a setext heading).
//!
//! Every container begins on a line of its own: each block ends in a newline,
//! so the whitespace before a container's first line always ends one.

/// The white space a block's end strips, and the only white space a trim
/// drops: CommonMark's spaces, tabs and line endings.
const MD_WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];

/// Spaces to write an indent from.
const SPACES: &str = "                                                                ";

enum Kind {
    /// A blockquote: `> ` on every line.
    Quote,
    /// A list item: `marker` on its first line, then `indent` spaces on each
    /// line that is not blank.
    Item { marker: String, indent: usize },
    /// A task item whose first block is not a paragraph: `header` alone on a
    /// line, then `indent` spaces on each line of its content that is not
    /// blank.
    TaskBlock { header: String, indent: usize },
}

struct Frame {
    kind: Kind,
    /// Something of the container's content has been written (an item's
    /// marker, a quote's first `> `). An item that ends unstarted wrote
    /// nothing: it is empty.
    started: bool,
}

impl Frame {
    /// An item that has not written its first line: newlines before it are
    /// dropped, and a blank first line still carries the marker.
    fn fresh_item(&self) -> bool {
        !self.started && !matches!(self.kind, Kind::Quote)
    }
}

/// The Markdown being written, with the containers open around the write
/// position. See the module docs.
pub(super) struct MdOut {
    out: String,
    frames: Vec<Frame>,
    /// The indices in `frames` of the open quotes, innermost last.
    quotes: Vec<usize>,
    /// Whitespace written and not yet followed by anything else, by segment:
    /// `(depth, start in pending_text)`. Depths never decrease along it: a
    /// container that closes drops what was written in it.
    pending: Vec<(usize, usize)>,
    pending_text: String,
    /// No prefix of the current line is written yet.
    at_bol: bool,
    /// Where the current line's own text (after its prefixes) starts in `out`.
    body_start: usize,
    /// `\r`s that start the current line, held back with its prefixes: a line
    /// of one `\r` is blank to the levels that drop it.
    cr: usize,
    /// How many writes so far held something other than whitespace.
    solid_writes: usize,
}

impl MdOut {
    pub(super) fn new() -> Self {
        Self {
            out: String::new(),
            frames: Vec::new(),
            quotes: Vec::new(),
            pending: Vec::new(),
            pending_text: String::new(),
            at_bol: true,
            body_start: 0,
            cr: 0,
            solid_writes: 0,
        }
    }

    /// The Markdown, with the whitespace it ends with trimmed.
    pub(super) fn finish(self) -> String {
        debug_assert!(self.frames.is_empty(), "a container was left open");
        self.out
    }

    /// How many writes so far held something other than whitespace: a block
    /// that leaves it unchanged wrote nothing but whitespace.
    pub(super) fn solid_writes(&self) -> usize {
        self.solid_writes
    }

    /// Write `s` at the current depth: what it ends with that is whitespace is
    /// held back until something else follows it.
    ///
    /// Whitespace here is CommonMark's: spaces, tabs and line endings, which a
    /// block's end strips. Other white space, such as a no-break space, is text
    /// it keeps, so it is written (#3523).
    pub(super) fn write(&mut self, s: &str) {
        let solid = s.trim_end_matches(MD_WHITESPACE);
        if !solid.is_empty() {
            self.write_solid(solid);
        }
        let ws = &s[solid.len()..];
        if !ws.is_empty() {
            let depth = self.frames.len();
            if self.pending.last().is_none_or(|&(d, _)| d != depth) {
                self.pending.push((depth, self.pending_text.len()));
            }
            self.pending_text.push_str(ws);
        }
    }

    /// Write `s` at the current depth, all of it, none of it trimmed later.
    pub(super) fn write_solid(&mut self, s: &str) {
        self.flush_pending();
        let depth = self.frames.len();
        self.commit(s, depth);
        self.solid_writes += 1;
    }

    /// Open a blockquote.
    pub(super) fn open_quote(&mut self) {
        self.quotes.push(self.frames.len());
        self.push(Kind::Quote);
    }

    /// Open a list item whose first line starts with `marker`, and whose other
    /// lines are indented by `indent` spaces.
    pub(super) fn open_item(&mut self, marker: String, indent: usize) {
        self.push(Kind::Item { marker, indent });
    }

    /// Open a task item whose `header` (`- [ ] `) stands alone on a line before
    /// its content, which is indented by `indent` spaces.
    pub(super) fn open_task_block(&mut self, header: String, indent: usize) {
        self.push(Kind::TaskBlock { header, indent });
    }

    fn push(&mut self, kind: Kind) {
        debug_assert!(
            self.cr == 0 && (self.at_bol || self.pending_text.ends_with('\n')),
            "a container starts a line"
        );
        self.frames.push(Frame {
            kind,
            started: false,
        });
    }

    /// Close the innermost container, trimming the whitespace its content ends
    /// with. `false`: it wrote nothing (an empty item writes its marker).
    pub(super) fn close(&mut self) -> bool {
        let frame = self.frames.pop().expect("a container is open");
        if matches!(frame.kind, Kind::Quote) {
            self.quotes.pop();
        }
        let depth = self.frames.len();
        while let Some(&(d, start)) = self.pending.last() {
            if d <= depth {
                break;
            }
            self.pending.pop();
            self.pending_text.truncate(start);
        }
        debug_assert!(self.cr == 0, "a held-back `\\r` ends no content");
        frame.started
    }

    /// Write the whitespace held back, each segment at the depth it was
    /// written at: something that is not whitespace follows it.
    fn flush_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let text = std::mem::take(&mut self.pending_text);
        for (i, &(depth, start)) in pending.iter().enumerate() {
            let end = pending.get(i + 1).map_or(text.len(), |&(_, s)| s);
            self.commit(&text[start..end], depth);
        }
        // Keep the buffers' capacity.
        self.pending = pending;
        self.pending.clear();
        self.pending_text = text;
        self.pending_text.clear();
    }

    /// Write `text`, which is content at `depth` (inside `frames[..depth]`).
    fn commit(&mut self, text: &str, depth: usize) {
        for (i, piece) in text.split('\n').enumerate() {
            if i > 0 {
                self.newline(depth);
            }
            if !piece.is_empty() {
                self.line_text(piece, depth);
            }
        }
    }

    /// Text with no newline in it, on the current line.
    fn line_text(&mut self, piece: &str, depth: usize) {
        if !self.at_bol {
            self.out.push_str(piece);
            return;
        }
        if depth == 0 {
            self.at_bol = false;
            self.body_start = self.out.len();
            self.out.push_str(piece);
            return;
        }
        let rest = piece.trim_start_matches('\r');
        self.cr += piece.len() - rest.len();
        if rest.is_empty() {
            return;
        }
        // `---` first in a task item's content, under the marker's line.
        let rule = self.cr == 0
            && matches!(self.frames[depth - 1].kind, Kind::TaskBlock { .. })
            && !self.frames[depth - 1].started
            && rest.starts_with("---");
        write_prefixes(&mut self.out, &mut self.frames[..depth]);
        self.body_start = self.out.len();
        push_crs(&mut self.out, std::mem::take(&mut self.cr));
        if rule {
            self.out.push_str("***");
            self.out.push_str(&rest[3..]);
        } else {
            self.out.push_str(rest);
        }
        self.at_bol = false;
    }

    /// A line ending at `depth`.
    fn newline(&mut self, depth: usize) {
        if depth == 0 {
            debug_assert!(self.cr == 0, "a `\\r` is held back only in a container");
        } else if self.at_bol {
            let innermost = &self.frames[depth - 1];
            if self.cr == 0 && innermost.fresh_item() {
                // A newline before an item's first line.
                return;
            }
            let cr = std::mem::take(&mut self.cr);
            if cr <= 1 {
                // Blank once the innermost level drops its `\r`.
                self.blank_prefixes(depth);
            } else {
                write_prefixes(&mut self.out, &mut self.frames[..depth]);
                push_crs(&mut self.out, cr - cr.min(depth));
            }
        } else {
            // Each level the line ends in drops one `\r` before the newline.
            let body = &self.out[self.body_start..];
            let crs = body.len() - body.trim_end_matches('\r').len();
            self.out.truncate(self.out.len() - crs.min(depth));
        }
        self.out.push('\n');
        self.at_bol = true;
    }

    /// The prefixes of a line that is blank at `depth`: those of the levels
    /// that write something on it (the innermost quote, or an item's first
    /// line) and of every level outside them.
    fn blank_prefixes(&mut self, depth: usize) {
        let writer = if self.frames[depth - 1].fresh_item() {
            Some(depth - 1)
        } else {
            let n = self.quotes.partition_point(|&q| q < depth);
            n.checked_sub(1).map(|i| self.quotes[i])
        };
        let Some(level) = writer else {
            return;
        };
        let (outer, rest) = self.frames.split_at_mut(level);
        let frame = &mut rest[0];
        if !frame.started
            && let Kind::TaskBlock { header, .. } = &frame.kind
        {
            // The marker's line, then the line, blank to this item.
            write_prefixes(&mut self.out, outer);
            self.out.push_str(header);
            self.out.push('\n');
            frame.started = true;
            if level > 0 {
                self.blank_prefixes(level);
            }
            return;
        }
        write_prefixes(&mut self.out, &mut self.frames[..=level]);
    }
}

/// The prefixes of a line that is not blank, inside `frames`, outermost first.
fn write_prefixes(out: &mut String, frames: &mut [Frame]) {
    for j in 0..frames.len() {
        let (outer, rest) = frames.split_at_mut(j);
        let frame = &mut rest[0];
        let started = std::mem::replace(&mut frame.started, true);
        match &frame.kind {
            Kind::Quote => out.push_str("> "),
            Kind::Item { indent, .. } if started => push_spaces(out, *indent),
            Kind::Item { marker, .. } => out.push_str(marker),
            Kind::TaskBlock { indent, .. } if started => push_spaces(out, *indent),
            Kind::TaskBlock { header, indent } => {
                // The marker alone on its line; the content starts the next.
                out.push_str(header);
                out.push('\n');
                write_prefixes(out, outer);
                push_spaces(out, *indent);
            }
        }
    }
}

fn push_spaces(out: &mut String, mut n: usize) {
    while n > 0 {
        let k = n.min(SPACES.len());
        out.push_str(&SPACES[..k]);
        n -= k;
    }
}

fn push_crs(out: &mut String, n: usize) {
    out.extend(std::iter::repeat_n('\r', n));
}

#[cfg(test)]
mod tests;

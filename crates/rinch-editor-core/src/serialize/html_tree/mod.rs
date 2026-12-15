//! The HTML reader's tree builder ([`super::html`]): a zero-dependency
//! tokenizer that turns a clipboard-sourced HTML fragment, however broken,
//! into a tree of [`ParsedNode`]s.
//!
//! It never fails and never stops early: markup it does not understand is
//! skipped where a browser shows nothing for it and kept as text where a
//! browser shows it. What it follows of the HTML parsing rules:
//!
//! - A tag name runs to the next whitespace, `/` or `>`, so Word's `<o:p>`
//!   and `<st1:place>` and a custom element are elements like any other.
//!   A `<` that starts no tag (`a < b`, `<3`) is text.
//! - Comments, conditional comments, `<!DOCTYPE>`, `<![if …]>` / `<![endif]>`
//!   and `<?xml …>` give nothing. Neither do `<script>`, `<style>`,
//!   `<title>`, `<iframe>`, `<noscript>`, `<noembed>`, `<noframes>` and
//!   `<template>` with their content, nor `<meta>` and `<link>`.
//! - `<html>` and `<body>` tags are skipped (their content stays) with the
//!   whitespace after them and the line end before their end tags, and a
//!   `<head>` ends at its end tag or at the first thing that is not head
//!   content.
//! - End tags are implied as a browser implies them: a `<p>` ends at the next
//!   block, an `<li>` at the next `<li>`, a cell at the next cell or row, a
//!   row at the next row. An end tag closes the nearest open element of its
//!   name, unless a table cell (or, for an inline element, a block) is in
//!   between; one that closes nothing is skipped.
//! - The end tag of a formatting element (`<b>`, `<i>`, `<a>`, …: the HTML
//!   parser's list) that has a block open between it and its start tag ends
//!   the element there, as a browser's adoption agency algorithm does: what
//!   the open elements in between hold so far keeps the formatting, what is
//!   read after it does not. With more than [`MAX_ADOPT_BLOCKS`] blocks open
//!   in between (a browser's limit), or more than [`MAX_ADOPT`] elements of
//!   any kind (this reader's), the end tag is skipped.
//! - A `</p>` with no `<p>` to close ends the line (in a browser it is an
//!   empty `<p>`).
//! - `<textarea>` holds text, not markup.
//! - The tree is at most [`MAX_DEPTH`] elements deep (two more for a block
//!   read past it and an element with no content in that), because everything that walks it recurses. An element
//!   opened deeper is still open, so its end tag is its own, but it is
//!   flattened into the element at the limit: an inline one gives its
//!   content and no element (its mark is lost), a block is a child of the
//!   element at the limit, split around the blocks inside it, and what the
//!   reader drops whole (an `<svg>`) is dropped. So no depth changes the text or
//!   where a line ends; what is lost past the limit is nesting.
//! - An open `<svg>` or `<math>` ends at the first HTML start tag the HTML
//!   parser ends foreign content at (`<p>`, `<div>`, `<span>`, `<b>`, …),
//!   unless a `<foreignObject>`, `<desc>` or `<annotation-xml>` is open
//!   inside it; and a start tag inside one implies no end tag outside it.
//! - A tag finds the element it closes however many are open: it looks
//!   through the innermost [`MAX_SCAN`], and past those asks an index of
//!   where each name is open, so no tag costs more than a fixed amount.
//!
//! Not followed: a self-closing `<x/>` is an empty element whatever `x` is
//! (in HTML only a void element is), whitespace-only text opens no closed
//! formatting element again ([`HtmlFragmentParser::reconstruct`], #1445), and
//! content that has no place in a table stays where it is written for the
//! reader to move.

mod end;
mod formatting;
mod names;
mod open;
mod start;
#[cfg(test)]
mod tests;
mod tokens;

use super::html_entities::{decode_attribute, decode_entities};
use formatting::*;
pub(in crate::serialize) use names::*;

/// How deep the tree is built. A valid document is far shallower (a list
/// costs three elements a level, a quote one), and Chrome's own limit
/// (`kMaximumHTMLParserDOMTreeDepth`) is 512, past which it too keeps every
/// element and stops nesting them. This one is lower because of what a level
/// costs here: the reader, the fitter and everything else that walks a
/// document recurse once or more per level. Reading `<ul><ul>…`, the
/// costliest shape, an unoptimized build with debug info spends about 3.5 KB
/// of stack a level, 2.3 KB for nested quotes (1.5 KB and 1.3 KB optimized;
/// measured on x86-64, #3397), so this depth reads in 680 KB, inside the
/// 1 MiB a Windows main thread has, and 512 would not. A debug wasm32 build
/// reads it in 258 KB in Chrome (#3439), whose wasm stack is also 1 MiB.
/// Pinned by `the_depth_limit_reads_on_a_small_stack`, and the editor's
/// mount, load, typing and paste at this depth by `rinch-editor-view`'s
/// `view_depth_stack.rs`.
pub(in crate::serialize) const MAX_DEPTH: usize = 192;

/// The most open elements a tag looks through one by one for the one it
/// closes. A well nested document closes the innermost. Past these the
/// answer comes from `open_at` — the same answer, at a fixed cost — so
/// thousands of open elements make a tag no dearer and change nothing it
/// closes.
pub(in crate::serialize) const MAX_SCAN: usize = MAX_DEPTH;

/// The most blocks that may be open above a formatting element for its
/// misnested end tag to end it ([`HtmlFragmentParser::end_under`]). Chrome
/// 153's number, measured: with 7 `<div>` open between `<b>` and `</b>` the
/// bold ends at the end tag, with 8 it runs on (its adoption agency loop
/// runs 8 times, one a block and one to finish).
pub(in crate::serialize::html_tree) const MAX_ADOPT_BLOCKS: usize = 7;

/// The most elements of any kind that may be open above it. Each is
/// visited, and each that holds content gets a copy of the element around
/// it, so this bounds what one end tag costs and how many copies of one
/// element's attributes are made. A browser has no such limit.
pub(in crate::serialize::html_tree) const MAX_ADOPT: usize = 32;

/// The most formatting elements the reader remembers to open again
/// ([`HtmlFragmentParser::reconstruct`]) since the last table cell (or
/// other marker) opened. What one text costs is bounded by it. A browser
/// bounds only elements alike (three, its Noah's Ark clause, kept here too).
pub(in crate::serialize::html_tree) const MAX_ACTIVE: usize = 32;

// An element the scan does not reach has more than `MAX_ADOPT` open above it.
const _: () = assert!(MAX_ADOPT < MAX_SCAN);

thread_local! {
    static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// [`MAX_DEPTH`], for tests.
#[doc(hidden)]
pub fn html_reader_max_depth() -> usize {
    MAX_DEPTH
}

/// The work the HTML reader has done on this thread: one for every tag,
/// text run and comment read, every open element looked at to place a tag,
/// and every node the reader visits to build content. A count, so that a
/// test can pin how reading scales without a clock.
#[doc(hidden)]
pub fn html_reader_steps() -> u64 {
    STEPS.with(std::cell::Cell::get)
}

pub(in crate::serialize) fn step() {
    steps(1);
}

pub(in crate::serialize::html_tree) fn steps(n: u64) {
    STEPS.with(|c| c.set(c.get() + n));
}

/// A parsed HTML node.
#[derive(Debug, Clone)]
pub(in crate::serialize) enum ParsedNode {
    Text(String),
    Element {
        tag: String,
        attributes: Vec<(String, String)>,
        children: Vec<ParsedNode>,
        /// Whether an element under this one is a block: set by the reader
        /// ([`super::html`]), which knows the schema.
        holds_block: bool,
    },
}

/// An entry in the list of active formatting elements: a formatting element
/// that was opened and whose end tag has not been read, which is opened
/// again for the inline content after a block's end closed it; or a
/// marker, which a table cell (or an `<object>`, `<marquee>`, `<applet>`)
/// puts down so that nothing opened outside it is opened again inside it.
pub(in crate::serialize::html_tree) enum Active {
    Marker,
    Element {
        tag: String,
        attributes: Vec<(String, String)>,
        /// Where it is open: its [`Open::id`] at `Self::at` in the stack.
        id: u64,
        at: usize,
    },
}

/// An element whose end tag has not been read.
pub(in crate::serialize::html_tree) struct Open {
    /// Which element this is, for [`Active`] to find it by.
    pub(in crate::serialize::html_tree) id: u64,
    /// Empty for an element that was ended while elements above it were
    /// open ([`HtmlFragmentParser::end_under`]): what closes under it from
    /// then on is its parent's content.
    pub(in crate::serialize::html_tree) tag: String,
    pub(in crate::serialize::html_tree) attributes: Vec<(String, String)>,
    /// For an element past [`MAX_DEPTH`] that is flattened as a block: the
    /// part of it being read. Empty for one flattened as inline; for one
    /// the reader drops, everything in it, which goes nowhere.
    pub(in crate::serialize::html_tree) children: Vec<ParsedNode>,
    /// Past [`MAX_DEPTH`]: a part of this block has been handed over, or a
    /// block inside it has, so an empty rest is nothing.
    pub(in crate::serialize::html_tree) split: bool,
}

pub(in crate::serialize) struct HtmlFragmentParser<'a> {
    pub(in crate::serialize::html_tree) input: &'a str,
    pub(in crate::serialize::html_tree) pos: usize,
    /// Keep every attribute rather than [`filter_attributes`](tokens::filter_attributes)' set: for
    /// `dropped_table_attr`, which reports what the filter would drop.
    pub(in crate::serialize) all_attributes: bool,
    pub(in crate::serialize::html_tree) root: Vec<ParsedNode>,
    pub(in crate::serialize::html_tree) stack: Vec<Open>,
    /// The open elements past [`MAX_DEPTH`] that are flattened as blocks,
    /// by index in `stack`, outermost first.
    pub(in crate::serialize::html_tree) flat_blocks: Vec<usize>,
    /// The index of an open element past [`MAX_DEPTH`] that the reader drops
    /// with its content: what is read inside it is not kept.
    pub(in crate::serialize::html_tree) flat_dropped: Option<usize>,
    /// How many `<svg>` and `<math>` elements are open.
    pub(in crate::serialize::html_tree) foreign: usize,
    /// Where each tag name is open: indices into `stack`, ascending.
    pub(in crate::serialize::html_tree) open_at: std::collections::HashMap<String, Vec<usize>>,
    /// Inside a `<head>`.
    pub(in crate::serialize::html_tree) in_head: bool,
    /// An `<html>`, `<head>` or `<body>` tag was the last tag read: the
    /// whitespace after it is the source's layout, not content.
    pub(in crate::serialize::html_tree) after_document_tag: bool,
    /// HTML's list of active formatting elements (#1445).
    pub(in crate::serialize::html_tree) active: Vec<Active>,
    /// The next [`Open::id`].
    pub(in crate::serialize::html_tree) next_id: u64,
}

impl<'a> HtmlFragmentParser<'a> {
    pub(in crate::serialize) fn new(input: &'a str) -> Self {
        Self {
            input,
            pos: 0,
            all_attributes: false,
            root: Vec::new(),
            stack: Vec::new(),
            flat_blocks: Vec::new(),
            flat_dropped: None,
            foreign: 0,
            open_at: std::collections::HashMap::new(),
            in_head: false,
            after_document_tag: false,
            active: Vec::new(),
            next_id: 0,
        }
    }

    pub(in crate::serialize) fn parse(mut self) -> Vec<ParsedNode> {
        let bytes = self.input.as_bytes();
        while self.pos < bytes.len() {
            step();
            if bytes[self.pos] != b'<' {
                self.text();
                continue;
            }
            match bytes.get(self.pos + 1) {
                Some(b) if b.is_ascii_alphabetic() => self.start_tag(),
                Some(b'/') => self.end_tag(),
                Some(b'!') => self.comment(),
                Some(b'?') => self.skip_past(b'>'),
                // Not markup: `a < b`.
                _ => {
                    self.pos += 1;
                    self.append_text("<");
                }
            }
        }
        self.close_to(0);
        self.root
    }

    pub(in crate::serialize::html_tree) fn text(&mut self) {
        let start = self.pos;
        let bytes = self.input.as_bytes();
        while self.pos < bytes.len() && bytes[self.pos] != b'<' {
            self.pos += 1;
        }
        let mut raw = &self.input[start..self.pos];
        if self.after_document_tag {
            raw = raw.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if raw.is_empty() {
                return;
            }
            self.after_document_tag = false;
        }
        let text = decode_entities(raw);
        // Whitespace alone reopens nothing: the reader keeps whitespace
        // (#1406), and a formatting element around the line end between
        // two blocks would be a paragraph of its own.
        if text.chars().any(|c| !c.is_ascii_whitespace()) {
            self.reconstruct();
        }
        self.append_text(&text);
    }

    pub(in crate::serialize::html_tree) fn append_text(&mut self, text: &str) {
        if self.in_head {
            if text.trim().is_empty() {
                return;
            }
            self.in_head = false;
        }
        if text.is_empty() {
            return;
        }
        let siblings = self.siblings();
        if let Some(ParsedNode::Text(last)) = siblings.last_mut() {
            last.push_str(text);
        } else {
            siblings.push(ParsedNode::Text(text.to_string()));
        }
    }

    /// Before `</body>` or `</html>`: the line end the source puts in front
    /// of the tag (with the whitespace around it) is its layout, not text.
    pub(in crate::serialize::html_tree) fn trim_line_end(&mut self) {
        let siblings = self.siblings();
        let Some(ParsedNode::Text(last)) = siblings.last_mut() else {
            return;
        };
        let kept = last
            .trim_end_matches(|c: char| c.is_ascii_whitespace())
            .len();
        if last[kept..].contains('\n') {
            last.truncate(kept);
            if last.is_empty() {
                siblings.pop();
            }
        }
    }

    /// Where content read now goes: the innermost open element, or past
    /// [`MAX_DEPTH`] the innermost one flattened as a block, or the element
    /// at the limit.
    pub(in crate::serialize::html_tree) fn siblings(&mut self) -> &mut Vec<ParsedNode> {
        let len = self.stack.len();
        if len == 0 {
            return &mut self.root;
        }
        let at = if len <= MAX_DEPTH {
            len - 1
        } else if let Some(dropped) = self.flat_dropped {
            dropped
        } else {
            self.flat_blocks.last().copied().unwrap_or(MAX_DEPTH - 1)
        };
        &mut self.stack[at].children
    }
}

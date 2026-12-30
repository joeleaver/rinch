//! Formatting that ends with the block it is in, for a text read a second
//! time ([`Manner::InBlocks`](crate::parse::Manner)).
//!
//! HTML opens a `<font>` that was never closed again in every block after its
//! own, so a mail that closes none carries all it had before into each
//! paragraph. Here a block's end also ends the formatting opened in it. What
//! was opened around the block stays open, and a link is left as HTML has it.
//!
//! This follows the tags, not the parser's tree. Where they differ, an end tag
//! the parser has no use for changes nothing, and formatting that stays open
//! still counts towards the parse's budget.

use std::cell::RefCell;

use html5ever::LocalName;
use html5ever::tokenizer::{Tag, TagKind};

use crate::flat::{is_block, is_formatting};

/// The blocks and the formatting open, in the order they were opened.
#[derive(Default)]
pub(crate) struct Blocks(RefCell<Vec<LocalName>>);

impl Blocks {
    pub(crate) fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// Takes note of `tag`; the formatting to end before it, innermost first.
    pub(crate) fn before(&self, tag: &Tag) -> Vec<LocalName> {
        let mut open = self.0.borrow_mut();
        let start = tag.kind == TagKind::StartTag;
        let mut ended = Vec::new();
        if is_scope(&tag.name) {
            if start {
                while let Some(last) = open.iter().rposition(|name| is_scope(name))
                    && ends(&open[last], &tag.name)
                {
                    ended.extend(open.drain(last..).skip(1).rev());
                }
                open.push(tag.name.clone());
            } else if let Some(at) = open.iter().rposition(|name| *name == tag.name) {
                let inside = open.drain(at..).skip(1).rev();
                ended.extend(inside.filter(|name| !is_scope(name)));
            }
        } else if is_formatting(&tag.name) && &*tag.name != "a" {
            if start {
                open.push(tag.name.clone());
            } else if let Some(at) = open.iter().rposition(|name| *name == tag.name) {
                open.remove(at);
            }
        }
        ended
    }
}

fn is_scope(name: &str) -> bool {
    is_block(name) || matches!(name, "td" | "th")
}

/// Whether a `<new>` ends the innermost block open, an `open`.
fn ends(open: &str, new: &str) -> bool {
    let row = matches!(new, "tr" | "tbody" | "thead" | "tfoot");
    match open {
        "p" => new != "table",
        "li" => new == "li",
        "dd" | "dt" => matches!(new, "dd" | "dt"),
        "td" | "th" => row || matches!(new, "td" | "th"),
        "tr" => row,
        "tbody" | "thead" | "tfoot" => row && new != "tr",
        _ => false,
    }
}

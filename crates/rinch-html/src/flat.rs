//! The rest of a text, once parsing it any further would cost too much
//! ([`parse`](crate::parse)): its words, in a flat row of blocks.
//!
//! Each block (`<p>`, `<li>`, a table's row) becomes one, with its own
//! attributes, straight under the root. Links, pictures and line breaks stay;
//! nesting and formatting go. Nothing is ever open but a block and a link in
//! it, so a tag costs the same however long the text is.

use std::cell::{Cell, RefCell};

use html5ever::interface::TreeSink;
use html5ever::tokenizer::states::{Rawtext, Rcdata, ScriptData};
use html5ever::tokenizer::{Tag, TagKind, Token, TokenSinkResult};
use html5ever::tree_builder::NodeOrText;
use html5ever::{Attribute, LocalName, QualName, local_name, ns};

use crate::depth::{Arena, Id, is_unshown};

/// Whether text after this element's start or end is on a line of its own.
pub(crate) fn is_block(name: &str) -> bool {
    is_kept(name)
        || matches!(
            name,
            "address"
                | "article"
                | "aside"
                | "body"
                | "caption"
                | "center"
                | "dd"
                | "details"
                | "dir"
                | "div"
                | "dl"
                | "dt"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "header"
                | "legend"
                | "li"
                | "listing"
                | "main"
                | "menu"
                | "nav"
                | "ol"
                | "option"
                | "section"
                | "summary"
                | "table"
                | "tbody"
                | "tfoot"
                | "thead"
                | "tr"
                | "ul"
                | "xmp"
        )
}

/// The blocks that keep their name; the others become `<div>`s.
fn is_kept(name: &str) -> bool {
    matches!(
        name,
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "blockquote"
    )
}

/// The elements html5ever opens again after a block they were left open in.
pub(crate) fn is_formatting(name: &str) -> bool {
    matches!(
        name,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

/// Builds the blocks.
pub(crate) struct Flat {
    root: Id,
    /// The next block, made when there is something to put in it.
    next: RefCell<(LocalName, Vec<Attribute>)>,
    block: Cell<Option<Id>>,
    link: Cell<Option<Id>>,
    /// In an `<svg>` or a `<math>`, where a CDATA section is text and no
    /// element's text is raw.
    foreign: Cell<bool>,
    /// In a `<title>` or the like there.
    hidden: Cell<bool>,
}

impl Flat {
    /// Blocks at the end of `root`; `foreign` if they start in an `<svg>`.
    pub(crate) fn new(root: Id, foreign: bool) -> Self {
        Self {
            root,
            next: RefCell::new((local_name!("div"), Vec::new())),
            block: Cell::new(None),
            link: Cell::new(None),
            foreign: Cell::new(foreign),
            hidden: Cell::new(false),
        }
    }

    pub(crate) fn is_foreign(&self) -> bool {
        self.foreign.get()
    }

    pub(crate) fn take(&self, arena: &Arena, token: Token) -> TokenSinkResult<Id> {
        if let Token::TagToken(tag) = &token {
            let start = tag.kind == TagKind::StartTag;
            if matches!(&*tag.name, "svg" | "math") {
                self.foreign.set(start && !tag.self_closing);
            }
            let hidden = self.foreign.get() && start && !tag.self_closing;
            self.hidden.set(hidden && is_unshown(&tag.name));
        }
        match token {
            Token::CharacterTokens(_) if self.hidden.get() => {}
            Token::CharacterTokens(text) => {
                let blank = text.bytes().all(|b| b.is_ascii_whitespace());
                if self.block.get().is_some() || !blank {
                    arena.append(&self.inside(arena), NodeOrText::AppendText(text));
                }
            }
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => return self.start(arena, tag),
            Token::TagToken(tag) if is_block(&tag.name) => self.new_block(None),
            Token::TagToken(tag) if &*tag.name == "a" => self.link.set(None),
            _ => {}
        }
        TokenSinkResult::Continue
    }

    fn start(&self, arena: &Arena, tag: Tag) -> TokenSinkResult<Id> {
        match &*tag.name {
            // (HTML has no `<style/>`: that opens one.)
            name if is_unshown(name) && !self.foreign.get() => {
                return TokenSinkResult::RawData(match name {
                    "script" => ScriptData,
                    "title" => Rcdata,
                    _ => Rawtext,
                });
            }
            "a" => {
                self.link.set(None);
                let link = add(arena, self.inside(arena), tag);
                self.link.set(Some(link));
            }
            "br" | "img" => {
                add(arena, self.inside(arena), tag);
            }
            "td" | "th" if self.block.get().is_some() => {
                arena.append(&self.inside(arena), NodeOrText::AppendText(" ".into()));
            }
            name if is_block(name) => self.new_block(Some(tag)),
            _ => {}
        }
        TokenSinkResult::Continue
    }

    /// What comes next goes into a new block, `tag`'s if there is one.
    fn new_block(&self, tag: Option<Tag>) {
        self.block.set(None);
        self.link.set(None);
        *self.next.borrow_mut() = match tag {
            Some(tag) if is_kept(&tag.name) => (tag.name, tag.attrs),
            Some(tag) => (local_name!("div"), tag.attrs),
            None => (local_name!("div"), Vec::new()),
        };
    }

    /// The element to put text into, a block made for it if need be.
    fn inside(&self, arena: &Arena) -> Id {
        if let Some(open) = self.link.get().or(self.block.get()) {
            return open;
        }
        let (name, attrs) = self.next.replace((local_name!("div"), Vec::new()));
        let name = QualName::new(None, ns!(html), name);
        let block = arena.create_element(name, attrs, Default::default());
        arena.append(&self.root, NodeOrText::AppendNode(block));
        self.block.set(Some(block));
        block
    }
}

/// `tag`'s element, put into `parent`.
fn add(arena: &Arena, parent: Id, tag: Tag) -> Id {
    let name = QualName::new(None, ns!(html), tag.name);
    let id = arena.create_element(name, tag.attrs, Default::default());
    arena.append(&parent, NodeOrText::AppendNode(id));
    id
}

//! A document parsed exactly as the next step will parse it, within limits.
//!
//! [`read`] runs html5ever's own tokenizer and tree builder over the whole
//! text, as css-inline and ammonia do, into [`Arena`], which
//! nothing recurses over. The same text through the same parser gives the
//! same tree, so what holds for a [`Reading`]'s tree holds for the one the
//! next step builds. Two things a parse depends on differ between them, and
//! [`As`] names both: whether the text is read as a document or as a
//! fragment, and whether an `<annotation-xml>` can hold HTML (ammonia's tree
//! says so, css-inline's doesn't).
//!
//! **A parse has a budget** ([`Budget`]) that grows with the text. html5ever
//! walks its open elements for nearly every tag, and opens unclosed
//! formatting elements again in each block that follows, attributes
//! included, so a short text can take minutes or make a tree of any size.
//! What is spent is the parser's own count, not a guess from the tags. An
//! element opened again counts as the tags it will be written as, which the
//! next step reads: a text within its budget stays within it once written.
//! Past the budget the parser is given no more, and **the rest of the text
//! goes into flat blocks without its formatting** ([`flat`](crate::flat)): no
//! words are lost. [`depth::cap`](crate::depth::cap) then reads the text in
//! another [`Manner`].

use std::cell::{Cell, OnceCell};

use html5ever::interface::Tracer;
use html5ever::tokenizer::{
    Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tree_builder::{TreeBuilder, TreeSink, create_element};
use html5ever::{QualName, local_name, ns};

use crate::blocks::Blocks;
use crate::depth::{Arena, Id, Kind, MAX_ATTRS};
use crate::feed::{Progress, feed};
use crate::flat::{Flat, is_formatting};

/// The most elements open at once, each formatting element (`<b>`) counted
/// twice: html5ever keeps those on a second list.
const MAX_OPEN: usize = 2048;
/// How many tokens apart the open elements are counted.
const EVERY: usize = 64;

/// What a parse may cost.
#[derive(Clone, Copy)]
struct Budget {
    /// How many bytes the elements may come to, written out.
    size: usize,
    /// How many steps the parser may take over its open elements.
    steps: usize,
}

impl Budget {
    fn of(text: &str) -> Self {
        Self {
            size: (1 << 20) + text.len().saturating_mul(2),
            steps: (1 << 27) + text.len().saturating_mul(32),
        }
    }
}

/// What a text is parsed as: how the step that reads it next parses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum As {
    /// A document, as css-inline parses it.
    Document,
    /// What is inside a `<div>`, as ammonia parses it.
    Fragment,
}

/// How much of a text's nesting and formatting is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Manner {
    /// All, as the next step reads it.
    Whole,
    /// Formatting ends with the block it is in ([`blocks`](crate::blocks)).
    InBlocks,
    /// None: a flat row of blocks ([`flat`](crate::flat)).
    Flat,
}

/// A text, parsed.
pub(crate) struct Reading {
    pub(crate) arena: Arena,
    /// Whether this is the tree the next parser makes of the text: false past
    /// the budget, and when attributes were left out ([`MAX_ATTRS`]).
    pub(crate) whole: bool,
    /// Whether the budget ran out.
    pub(crate) over: bool,
    /// Whether that was because the elements came to too many bytes.
    pub(crate) grown: bool,
    how: As,
}

impl Reading {
    /// The node whose children are the text's: the document, or the element
    /// a fragment is parsed into.
    pub(crate) fn root(&self) -> Id {
        root(&self.arena, self.how)
    }
}

fn root(arena: &Arena, how: As) -> Id {
    match how {
        As::Document => 0,
        // The parser always makes the fragment's `html` element.
        As::Fragment => arena.nodes.borrow()[0]
            .children
            .first()
            .copied()
            .unwrap_or(0),
    }
}

/// `text` parsed as `how` says, within its budget (see the module docs).
pub(crate) fn read(text: &str, how: As) -> Reading {
    read_in(Manner::Whole, text, how)
}

/// As [`read`], but in this `manner`. In any but [`Manner::Whole`] the tree is
/// not the one the next parser makes of `text`: write it, and read that.
pub(crate) fn read_in(manner: Manner, text: &str, how: As) -> Reading {
    let budget = Budget::of(text);
    let arena = Arena::new(how == As::Fragment);
    let (tree, state) = match how {
        As::Document => (TreeBuilder::new(arena, Default::default()), None),
        As::Fragment => {
            let div = QualName::new(None, ns!(html), local_name!("div"));
            let context = create_element(&arena, div, Vec::new());
            let tree = TreeBuilder::new_for_fragment(arena, context, None, Default::default());
            let state = tree.tokenizer_state_for_context_elem(false);
            (tree, Some(state))
        }
    };
    let limited = Limited {
        tree,
        budget,
        progress: Progress::default(),
        seen: Cell::new(0),
        steps: Cell::new(0),
        open: Count::default(),
        unshown: Cell::new(false),
        rest: OnceCell::new(),
        blocks: (manner == Manner::InBlocks).then(Blocks::default),
        how,
    };
    if manner == Manner::Flat {
        limited.go_flat();
    }
    let tokenizer = Tokenizer::new(
        limited,
        TokenizerOpts {
            initial_state: state,
            ..Default::default()
        },
    );
    let left_out = feed(&tokenizer, &tokenizer.sink.progress, text);
    tokenizer.end();
    let Limited { tree, rest, .. } = tokenizer.sink;
    let arena = tree.sink.finish();
    let over = manner != Manner::Flat && rest.get().is_some();
    Reading {
        whole: manner == Manner::Whole && !over && !left_out && !arena.trimmed.get(),
        over,
        grown: over && arena.size() > budget.size,
        arena,
        how,
    }
}

/// html5ever's tree builder, given no more tokens once the budget is spent.
struct Limited {
    tree: TreeBuilder<Id, Arena>,
    budget: Budget,
    /// Where the tokenizer is.
    progress: Progress,
    /// Tokens read.
    seen: Cell<usize>,
    /// About how many open elements the parser has walked over.
    steps: Cell<usize>,
    open: Count,
    /// In a raw text element (`<style>`), whose text is not shown.
    unshown: Cell<bool>,
    /// Where the rest goes, past the budget.
    rest: OnceCell<Flat>,
    /// What is open, if formatting is to end with its block.
    blocks: Option<Blocks>,
    how: As,
}

/// Counts what the tree builder holds.
#[derive(Default)]
struct Count {
    all: Cell<usize>,
    /// The formatting elements, each with its attributes: the parser compares
    /// a new one with all of them.
    formatting: Cell<usize>,
}

struct Counting<'a>(&'a Count, &'a Arena);

impl Tracer for Counting<'_> {
    type Handle = Id;

    fn trace_handle(&self, &node: &Id) {
        let Self(count, arena) = self;
        count.all.set(count.all.get() + 1);
        if let Kind::Element { name, attrs, .. } = &arena.nodes.borrow()[node].kind
            && is_formatting(&name.local)
        {
            let cost = 8 + 16 * attrs.len();
            count.formatting.set(count.formatting.get() + cost);
        }
    }
}

impl Limited {
    /// Puts what comes from here on into flat blocks.
    fn go_flat(&self) {
        let _ = self.rest.set(Flat::new(
            root(&self.tree.sink, self.how),
            self.tree
                .adjusted_current_node_present_but_not_in_html_namespace(),
        ));
    }

    /// Adds up what `token` costs; whether that is past the budget.
    fn spend(&self, token: &Token) -> bool {
        let open = &self.open;
        if self.seen.get().is_multiple_of(EVERY) {
            open.all.set(0);
            open.formatting.set(0);
            self.tree.trace_handles(&Counting(open, &self.tree.sink));
        }
        let all = open.all.get();
        let steps = match token {
            Token::TagToken(tag) if is_formatting(&tag.name) => match tag.kind {
                TagKind::StartTag => all + open.formatting.get(),
                // What is open may be taken apart and put together again.
                TagKind::EndTag => 8 * all,
            },
            // Its attributes are looked for among the element's.
            Token::TagToken(tag) if matches!(&*tag.name, "html" | "body") => all + 16 * MAX_ATTRS,
            _ => all,
        };
        self.steps.set(self.steps.get().saturating_add(steps));
        self.steps.get() > self.budget.steps
            // A text or a tag can open every formatting element again.
            || self.tree.sink.size() > self.budget.size
            || all > MAX_OPEN
    }

    /// Gives the parser `token`, and adds up what it opened again.
    fn parse(&self, token: Token, line: u64) -> TokenSinkResult<Id> {
        let arena = &self.tree.sink;
        let own = matches!(&token, Token::TagToken(tag)
            if tag.kind == TagKind::StartTag && is_formatting(&tag.name));
        let before = arena.formatting.get() + usize::from(own);
        let result = self.tree.process_token(token, line);
        let again = arena.formatting.get().saturating_sub(before);
        // Written, each is a start tag and an end tag (see `spend`), with half
        // of the others open on average.
        let each = (9 * self.open.all.get() + self.open.formatting.get()) / 2;
        let steps = again.saturating_mul(each);
        self.steps.set(self.steps.get().saturating_add(steps));
        result
    }

    /// Ends the formatting that ends before `tag`, if it is to end with its
    /// block.
    fn end_formatting(&self, tag: &Tag, line: u64) {
        let Some(blocks) = &self.blocks else { return };
        for name in blocks.before(tag) {
            let end = Token::TagToken(Tag {
                kind: TagKind::EndTag,
                name,
                self_closing: false,
                attrs: Vec::new(),
                had_duplicate_attributes: false,
            });
            if self.spend(&end) {
                return self.go_flat();
            }
            let _ = self.parse(end, line);
        }
        if blocks.len() > MAX_OPEN {
            self.go_flat();
        }
    }
}

impl TokenSink for Limited {
    type Handle = Id;

    fn process_token(&self, mut token: Token, line: u64) -> TokenSinkResult<Id> {
        self.progress.note(&token);
        if matches!(token, Token::ParseError(_)) {
            return TokenSinkResult::Continue;
        }
        self.seen.set(self.seen.get() + 1);
        let arena = &self.tree.sink;
        let mut starts = false;
        if let Token::TagToken(tag) = &mut token {
            starts = tag.kind == TagKind::StartTag;
            if tag.attrs.len() > MAX_ATTRS {
                tag.attrs.truncate(MAX_ATTRS);
                arena.trimmed.set(true);
            }
            if !starts {
                self.unshown.set(false);
            }
        }
        if self.rest.get().is_none() {
            if let Token::TagToken(tag) = &token {
                self.end_formatting(tag, line);
            }
            if self.spend(&token) {
                self.go_flat();
            }
        }
        let result = match self.rest.get() {
            Some(_) if self.unshown.get() => TokenSinkResult::Continue,
            Some(rest) => rest.take(arena, token),
            None => self.parse(token, line),
        };
        if starts && matches!(result, TokenSinkResult::RawData(_)) {
            self.unshown.set(true);
        }
        result
    }

    fn end(&self) {
        self.tree.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        match self.rest.get() {
            Some(rest) => rest.is_foreign(),
            None => self
                .tree
                .adjusted_current_node_present_but_not_in_html_namespace(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{As, read};
    use crate::depth::write_children;

    /// A text is fed in pieces; where they end changes nothing but how much
    /// of a long tag is kept.
    #[test]
    fn a_long_tag_changes_nothing_after_it() {
        let many =
            |between: &str| -> String { (0..3_000).map(|n| format!("a{n}{between}")).collect() };
        let rest = "\u{feff}<b>x</b><svg><![CDATA[<p>]]><a/></svg><!-- <p -->y&amp;<i>z</i>";
        for between in [" ", "/", "='>'", "=\">\" ", "=1 ", " = '<!--'"] {
            let long = many(between);
            for (before, tag, end) in [
                ("", "p", ">"),
                ("<svg>", "g", "/>"),
                ("<i>", "/i", ">"),
                ("<svg><![CDATA[\0]]>", "g", ">"),
                ("a << b", "p", ">"),
            ] {
                let read = |text: &str| read(text, As::Fragment);
                let cut = read(&format!("{before}<{tag} {long}{end}{rest}"));
                // As many as are kept.
                let short: String = long.split_inclusive(between).take(256).collect();
                let whole = read(&format!("{before}<{tag} {short}{end}{rest}"));
                assert!(!cut.whole && whole.whole, "{before}<{tag} {between:?}");
                let write = |r: &super::Reading| write_children(&r.arena, r.root(), 100, 0);
                assert_eq!(write(&cut), write(&whole), "{before}<{tag} {between:?}");
            }
        }
        // What only looks like a tag is text.
        let text = format!("<svg a\"><![CDATA[\0<p {}>]]></svg>", many(" "));
        assert!(read(&text, As::Fragment).whole);
    }

    #[test]
    fn real_mails_unclosed_cells_and_paragraphs_are_read_whole() {
        let rows = "<tr><td><p>one<td><p>two<li>x<li>y".repeat(5_000);
        let sloppy = "<div><font>x</div><p><b>y<i>z</b></i>".repeat(3_000);
        let select = "<select><option>a<option>b</select>".repeat(2_000);
        let svg = "<svg><title>t</title><path/><path/></svg><style>p{}</style>".repeat(2_000);
        let doc = format!("<table>{rows}</table>{select}{svg}<font><b>bold</font></b>{sloppy}");
        for how in [As::Document, As::Fragment] {
            assert!(read(&doc, how).whole, "{how:?}");
        }
    }

    #[test]
    fn a_parse_that_would_cost_too_much_goes_flat() {
        let attributes: String = (0..3_000).map(|n| format!("<b i={n}>")).collect();
        for (what, doc) in [
            ("open elements", "<div>".repeat(3_000)),
            ("open templates", "<template><div>".repeat(1_500)),
            ("formatting elements", attributes),
            ("attributes", {
                (0..300).map(|n| format!("<html a{n}>")).collect()
            }),
            ("reopened elements", {
                let open: String = (0..400).map(|n| format!("<b i={n}>")).collect();
                format!("<p>{open}{}", "<p>x".repeat(5_000))
            }),
        ] {
            for how in [As::Document, As::Fragment] {
                assert!(!read(&doc, how).whole, "{what}, {how:?}");
            }
        }
        // Each looks through all the open elements.
        let end_tags = "<span>".repeat(1_900) + &"</x>".repeat(120_000);
        assert!(!read(&end_tags, As::Document).whole);
    }
}

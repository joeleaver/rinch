//! A document's nesting, cut short before anything recursive reads it.
//!
//! css-inline serializes recursively: ~16k nested elements (80 KB) overflow
//! an 8 MB stack and abort the process, and rinch lays out recursively too.
//! Mail is a few dozen levels deep, so [`cap`] takes every element nested
//! deeper than [`MAX_DEPTH`] away, and leaves its text where it was.
//!
//! The depth is the real one: the text is parsed with html5ever, exactly as
//! the step that reads it next parses it ([`read`](crate::parse::read)), into
//! a flat arena ([`Arena`]), and written back with html5ever's serializer
//! from an explicit stack. Nothing here recurses on the document's depth.
//!
//! **What is checked is the text the next step gets**: [`cap`] gives a text
//! back only when that very text has been parsed and found shallow, and every
//! step that writes the document is followed by another [`cap`].

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};
use std::collections::HashSet;

use html5ever::serialize::{Serialize, SerializeOpts, Serializer, TraversalScope};
use html5ever::tendril::StrTendril;
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{Attribute, QualName, expanded_name, local_name, ns};

use crate::feed::piece;
use crate::flat::is_formatting;
use crate::parse::{As, Manner, Reading, read, read_in};

/// The deepest nesting kept, in elements below the document.
pub const MAX_DEPTH: usize = 512;

/// The most attributes kept on one element. The parsers compare each new one
/// with all before it.
pub(crate) const MAX_ATTRS: usize = 256;

/// What each try at a text that is still too deep is cut to. Cutting once is
/// nearly always enough.
const CUTS: [usize; 4] = [MAX_DEPTH, MAX_DEPTH, MAX_DEPTH / 2, MAX_DEPTH / 8];

/// A text the next step can parse, and its tree.
pub(crate) struct Capped<'a> {
    pub(crate) text: Cow<'a, str>,
    /// `text`, parsed.
    pub(crate) arena: Arena,
}

/// `text`, about to be parsed `how`, without the elements nested deeper than
/// [`MAX_DEPTH`] and within [`read`]'s limits; as it was when there is nothing
/// to change. No words, links or pictures are left out. A document that is cut
/// comes back as html5ever writes a parsed document (`<html><head>…<body>…`),
/// and one whose sheets can't be matched ([`chain`](crate::chain)) without
/// them.
///
/// A text over its budget is read again **from the start**, its formatting
/// ending with each block, never from what was made of it so far, which holds
/// that formatting many times over. If that is too much as well, what comes
/// back is a flat row of its blocks.
///
/// The text returned has been parsed as it is, and its tree is at most
/// [`MAX_DEPTH`] deep.
pub(crate) fn cap(text: Cow<'_, str>, how: As) -> Capped<'_> {
    let reading = read(&text, how);
    if fits(&reading, how) {
        let arena = reading.arena;
        return Capped { text, arena };
    }
    let cut = if reading.over {
        None
    } else {
        cut(reading, how)
    };
    cut.or_else(|| in_blocks(&text, how))
        .unwrap_or_else(|| flat_row(&text, how))
}

/// Whether the next step can parse the text `reading` is of. If its sheets are
/// too much to match, they are emptied in `reading`.
pub(crate) fn fits(reading: &Reading, how: As) -> bool {
    let unmatched = how == As::Document && crate::chain::too_much(&reading.arena);
    if unmatched {
        reading.arena.empty_sheets();
    }
    reading.whole && !unmatched && reading.arena.depth() <= MAX_DEPTH
}

/// `reading` written without what is nested too deep, if that comes out
/// within the limits.
fn cut<'a>(mut reading: Reading, how: As) -> Option<Capped<'a>> {
    for deepest in CUTS {
        let text = write_children(&reading.arena, reading.root(), deepest, 0);
        reading = read(&text, how);
        if fits(&reading, how) {
            return Some(Capped {
                text: Cow::Owned(text),
                arena: reading.arena,
            });
        }
        if reading.over {
            break;
        }
    }
    None
}

/// `text` with its formatting ending with each block, if that comes out within
/// the limits.
pub(crate) fn in_blocks<'a>(text: &str, how: As) -> Option<Capped<'a>> {
    let reading = read_in(Manner::InBlocks, text, how);
    if reading.grown {
        return None;
    }
    fits(&reading, how);
    cut(reading, how)
}

/// `text` as a flat row of blocks, which is always within the limits: nothing
/// is open in it but a block and a link.
pub(crate) fn flat_row<'a>(text: &str, how: As) -> Capped<'a> {
    let row = read_in(Manner::Flat, text, how);
    let text = write_children(&row.arena, row.root(), MAX_DEPTH, text.len());
    let arena = read(&text, how).arena;
    Capped {
        text: Cow::Owned(text),
        arena,
    }
}

/// A parsed document written back as html5ever writes one
/// (`<html><head>…<body>…`), without the elements nested deeper than
/// [`MAX_DEPTH`]; empty if it cannot be written.
pub(crate) fn write(arena: &Arena, capacity: usize) -> String {
    write_children(arena, 0, MAX_DEPTH, capacity)
}

/// What is inside `root` (a node of `arena`), written as [`write()`] writes a
/// document, without the elements nested deeper than `deepest` in it: their
/// text stays, on a line of its own for each block. Empty if it cannot be
/// written.
pub(crate) fn write_children(arena: &Arena, root: Id, deepest: usize, capacity: usize) -> String {
    let mut out = Vec::with_capacity(capacity);
    let opts = SerializeOpts {
        traversal_scope: TraversalScope::ChildrenOnly(None),
        ..Default::default()
    };
    let children = Children {
        arena,
        root,
        deepest,
    };
    if html5ever::serialize(&mut out, &children, opts).is_err() {
        return String::new();
    }
    String::from_utf8(out).unwrap_or_default()
}

/// The children of one node of an arena, to serialize.
struct Children<'a> {
    arena: &'a Arena,
    root: Id,
    deepest: usize,
}

pub(crate) type Id = usize;

pub(crate) enum Kind {
    Document,
    Doctype(String),
    Element {
        name: QualName,
        attrs: Vec<Attribute>,
        /// A `<template>`'s contents, a fragment of its own.
        contents: Option<Id>,
    },
    Text(StrTendril),
    Comment(StrTendril),
    Pi(StrTendril, StrTendril),
}

pub(crate) struct Node {
    pub(crate) kind: Kind,
    pub(crate) parent: Option<Id>,
    pub(crate) children: Vec<Id>,
}

/// A parsed document as html5ever builds it, in one vector.
pub(crate) struct Arena {
    pub(crate) nodes: RefCell<Vec<Node>>,
    /// The `<annotation-xml>`s that hold HTML, when the parse asks.
    html_in_math: Option<RefCell<HashSet<Id>>>,
    /// About how many bytes the elements made come to, written out.
    size: Cell<usize>,
    /// How many formatting elements (`<b>`) were made.
    pub(crate) formatting: Cell<usize>,
    /// Whether an element had more than [`MAX_ATTRS`] attributes, and lost
    /// the rest.
    pub(crate) trimmed: Cell<bool>,
}

impl Arena {
    /// An empty document. `html_in_math`: whether the parser is told which
    /// `<annotation-xml>` can hold HTML.
    pub(crate) fn new(html_in_math: bool) -> Self {
        Self {
            html_in_math: html_in_math.then(RefCell::default),
            size: Cell::new(0),
            formatting: Cell::new(0),
            trimmed: Cell::new(false),
            nodes: RefCell::new(vec![Node {
                kind: Kind::Document,
                parent: None,
                children: Vec::new(),
            }]),
        }
    }
}

impl Arena {
    /// About how many bytes the elements made so far come to, written out.
    pub(crate) fn size(&self) -> usize {
        self.size.get()
    }

    /// Take the text out of every `<style>`.
    fn empty_sheets(&self) {
        for node in self.nodes.borrow_mut().iter_mut() {
            if let Kind::Element { name, .. } = &node.kind
                && name.expanded() == expanded_name!(html "style")
            {
                node.children.clear();
            }
        }
    }

    fn push(&self, kind: Kind) -> Id {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Node {
            kind,
            parent: None,
            children: Vec::new(),
        });
        nodes.len() - 1
    }

    /// Put `child` under `parent` at `at` (the end when `None`), joining text
    /// to a text node just before it, as the parser expects.
    fn insert(&self, parent: Id, at: Option<usize>, child: NodeOrText<Id>) {
        let id = match child {
            NodeOrText::AppendNode(id) => id,
            NodeOrText::AppendText(text) => {
                let before = {
                    let nodes = self.nodes.borrow();
                    match at {
                        Some(i) => i.checked_sub(1).map(|i| nodes[parent].children[i]),
                        None => nodes[parent].children.last().copied(),
                    }
                };
                if let Some(b) = before
                    && let Kind::Text(t) = &mut self.nodes.borrow_mut()[b].kind
                {
                    t.push_tendril(&text);
                    return;
                }
                self.push(Kind::Text(text))
            }
        };
        self.detach(id);
        let mut nodes = self.nodes.borrow_mut();
        nodes[id].parent = Some(parent);
        let children = &mut nodes[parent].children;
        match at {
            Some(i) => children.insert(i, id),
            None => children.push(id),
        }
    }

    fn detach(&self, id: Id) {
        let mut nodes = self.nodes.borrow_mut();
        if let Some(p) = nodes[id].parent.take() {
            // From the end: what the parser moves was put in last.
            let children = &mut nodes[p].children;
            if let Some(at) = children.iter().rposition(|&c| c == id) {
                children.remove(at);
            }
        }
    }

    /// The deepest element, counted from the document.
    pub(crate) fn depth(&self) -> usize {
        let nodes = self.nodes.borrow();
        let mut deepest = 0;
        let mut stack = vec![(0usize, 0usize)];
        while let Some((id, depth)) = stack.pop() {
            deepest = deepest.max(depth);
            let contents = match &nodes[id].kind {
                Kind::Element { contents, .. } => *contents,
                _ => None,
            };
            let below = depth + usize::from(matches!(nodes[id].kind, Kind::Element { .. }));
            stack.extend(nodes[id].children.iter().map(|&c| (c, below)));
            stack.extend(contents.map(|c| (c, below)));
        }
        deepest
    }
}

impl TreeSink for Arena {
    type Handle = Id;
    type Output = Self;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Self {
        self
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Id {
        0
    }

    fn elem_name<'a>(&'a self, target: &'a Id) -> Ref<'a, QualName> {
        Ref::map(self.nodes.borrow(), |n| match &n[*target].kind {
            Kind::Element { name, .. } => name,
            _ => unreachable!("html5ever asks only elements their name"),
        })
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Id {
        let written: usize = attrs
            .iter()
            .map(|a| a.name.local.len() + a.value.len() + 4)
            .sum();
        self.size
            .set(self.size.get() + 2 * name.local.len() + 5 + written);
        if is_formatting(&name.local) {
            self.formatting.set(self.formatting.get() + 1);
        }
        let contents = flags.template.then(|| self.push(Kind::Document));
        let id = self.push(Kind::Element {
            name,
            attrs,
            contents,
        });
        if flags.mathml_annotation_xml_integration_point
            && let Some(html_in_math) = &self.html_in_math
        {
            html_in_math.borrow_mut().insert(id);
        }
        id
    }

    fn create_comment(&self, text: StrTendril) -> Id {
        self.push(Kind::Comment(text))
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> Id {
        self.push(Kind::Pi(target, data))
    }

    fn append(&self, parent: &Id, child: NodeOrText<Id>) {
        self.insert(*parent, None, child);
    }

    fn append_based_on_parent_node(&self, element: &Id, prev: &Id, child: NodeOrText<Id>) {
        if self.nodes.borrow()[*element].parent.is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        _public: StrTendril,
        _system: StrTendril,
    ) {
        let id = self.push(Kind::Doctype(name.to_string()));
        self.insert(0, None, NodeOrText::AppendNode(id));
    }

    fn get_template_contents(&self, target: &Id) -> Id {
        match &self.nodes.borrow()[*target].kind {
            Kind::Element {
                contents: Some(c), ..
            } => *c,
            _ => *target,
        }
    }

    fn same_node(&self, x: &Id, y: &Id) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Id, child: NodeOrText<Id>) {
        let Some(parent) = self.nodes.borrow()[*sibling].parent else {
            return;
        };
        let at = self.nodes.borrow()[parent]
            .children
            .iter()
            .rposition(|c| c == sibling);
        self.insert(parent, at, child);
    }

    fn add_attrs_if_missing(&self, target: &Id, attrs: Vec<Attribute>) {
        if let Kind::Element { attrs: have, .. } = &mut self.nodes.borrow_mut()[*target].kind {
            for a in attrs {
                if have.len() >= MAX_ATTRS {
                    self.trimmed.set(true);
                    return;
                }
                if !have.iter().any(|h| h.name == a.name) {
                    have.push(a);
                }
            }
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, target: &Id) -> bool {
        self.html_in_math
            .as_ref()
            .is_some_and(|ids| ids.borrow().contains(target))
    }

    fn remove_from_parent(&self, target: &Id) {
        self.detach(*target);
    }

    fn reparent_children(&self, node: &Id, new_parent: &Id) {
        let children = std::mem::take(&mut self.nodes.borrow_mut()[*node].children);
        for c in children {
            self.nodes.borrow_mut()[c].parent = None;
            self.insert(*new_parent, None, NodeOrText::AppendNode(c));
        }
    }
}

impl Serialize for Children<'_> {
    /// The root's children, without the elements deeper than `deepest` below
    /// it. The text of those goes into the last one kept, a `<br>` before
    /// each block, so the last level is left for those.
    fn serialize<S: Serializer>(&self, s: &mut S, _scope: TraversalScope) -> std::io::Result<()> {
        enum Step {
            Open(Id, usize),
            Close(Id),
        }
        let nodes = self.arena.nodes.borrow();
        let mut stack: Vec<Step> = nodes[self.root]
            .children
            .iter()
            .rev()
            .map(|&c| Step::Open(c, 1))
            .collect();
        while let Some(step) = stack.pop() {
            match step {
                Step::Close(id) => {
                    if let Kind::Element { name, .. } = &nodes[id].kind {
                        s.end_elem(name.clone())?;
                    }
                }
                Step::Open(id, depth) => match &nodes[id].kind {
                    Kind::Element {
                        name,
                        attrs,
                        contents,
                    } => {
                        if depth > self.deepest
                            || depth == self.deepest && has_elements(&nodes, &nodes[id])
                        {
                            if is_unshown(&name.local) {
                                continue;
                            }
                            let void = matches!(&*name.local, "br" | "img");
                            if void {
                                s.start_elem(
                                    name.clone(),
                                    attrs.iter().map(|a| (&a.name, a.value.as_ref())),
                                )?;
                                s.end_elem(name.clone())?;
                            } else if crate::flat::is_block(&name.local) {
                                let br = QualName::new(None, ns!(html), local_name!("br"));
                                s.start_elem(br.clone(), std::iter::empty())?;
                                s.end_elem(br)?;
                            }
                            let inside = nodes[id].children.iter().rev();
                            stack.extend(inside.map(|&c| Step::Open(c, depth + 1)));
                            continue;
                        }
                        s.start_elem(
                            name.clone(),
                            attrs.iter().map(|a| (&a.name, a.value.as_ref())),
                        )?;
                        stack.push(Step::Close(id));
                        let inside = contents.map_or(&nodes[id].children, |c| &nodes[c].children);
                        if drops_a_leading_newline(name)
                            && inside.first().is_some_and(
                                |&c| matches!(&nodes[c].kind, Kind::Text(t) if t.starts_with('\n')),
                            )
                        {
                            // The parser drops a newline straight after
                            // `<pre>`, so a text that starts with one is
                            // written with another in front, or every
                            // parse would lose one.
                            s.write_text("\n")?;
                        }
                        stack.extend(inside.iter().rev().map(|&c| Step::Open(c, depth + 1)));
                    }
                    Kind::Text(t) => {
                        // In pieces, as it is read.
                        let mut rest = &**t;
                        while !rest.is_empty() {
                            let (now, later) = rest.split_at(piece(rest).len());
                            s.write_text(now)?;
                            rest = later;
                        }
                    }
                    Kind::Comment(t) => s.write_comment(t)?,
                    Kind::Doctype(name) => s.write_doctype(name)?,
                    Kind::Pi(target, data) => s.write_processing_instruction(target, data)?,
                    Kind::Document => {}
                },
            }
        }
        Ok(())
    }
}

/// Whether an element's text is never shown.
pub(crate) fn is_unshown(name: &str) -> bool {
    matches!(name, "style" | "script" | "title")
}

/// Whether there are elements in `node`.
fn has_elements(nodes: &[Node], node: &Node) -> bool {
    matches!(node.kind, Kind::Element { contents: Some(c), .. } if !nodes[c].children.is_empty())
        || node
            .children
            .iter()
            .any(|&c| matches!(nodes[c].kind, Kind::Element { .. }))
}

/// Whether the parser drops a newline straight after this element's start
/// tag (HTML's `pre`, `textarea` and `listing`).
fn drops_a_leading_newline(name: &QualName) -> bool {
    name.ns == ns!(html) && matches!(&*name.local, "pre" | "textarea" | "listing")
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::MAX_DEPTH;
    use crate::parse::{As, read};

    fn cap(document: &str) -> Cow<'_, str> {
        super::cap(document.into(), As::Document).text
    }

    /// `document` parsed and written.
    fn written(document: &str) -> String {
        super::write(&read(document, As::Document).arena, 0)
    }

    #[test]
    fn ordinary_documents_are_untouched() {
        let doc = "<table><tr><td><p>one<p>two<ul><li>a<li>b</ul></td><td>x</table><!-- <div> -->\
                   <style>div > p { }</style><img src=x><br>";
        assert!(matches!(cap(doc), Cow::Borrowed(_)));
        let mut many_ps = "<p>x".repeat(5_000);
        many_ps.push_str("<div>end</div>");
        assert!(matches!(cap(&many_ps), Cow::Borrowed(_)));
    }

    #[test]
    fn what_is_nested_too_deep_keeps_its_text_only() {
        let depth = MAX_DEPTH + 100;
        let doc = format!(
            "<style>p {{ color: red }}</style><p>before</p>{}one<p>two<b>three<script>no</script>{}<p>after</p>",
            "<div>".repeat(depth),
            "</div>".repeat(depth)
        );
        let out = cap(&doc);
        assert!(out.contains("<br>one<br>twothree</div>"), "{out}");
        assert!(out.contains("before") && out.contains("after"));
        assert!(
            out.contains("<style>p { color: red }</style>"),
            "raw text kept"
        );
        // `<html>` and `<body>` are two of the levels, the last is the text's.
        assert_eq!(out.matches("<div>").count(), MAX_DEPTH - 3);
    }

    #[cfg_attr(debug_assertions, ignore = "large inputs, timed: run with --release")]
    #[test]
    fn the_depth_is_the_parsers_not_the_tags() {
        // The second review of #2213: each of these nests deeper than a scan
        // of the tags said, and overflowed css-inline's stack.
        for (unit, n) in [
            ("<div/>", 16_000),
            ("<span><table><tbody><tr><td></span>", 2_000),
            ("<div><table><tr><td></div>", 2_000),
            ("<b><i></b>", 16_000),
        ] {
            let doc = unit.repeat(n);
            let out = cap(&doc);
            let depth = read(&out, As::Document).arena.depth();
            assert!(depth <= MAX_DEPTH, "{unit}: {depth}");
        }
    }

    /// The flat row keeps what a reader sees of a text, and is within the
    /// limits itself.
    #[test]
    fn a_flat_row_keeps_words_links_and_pictures() {
        for (text, row) in [
            (
                "<table><tr><td>a<td>b</table><p id=x>c<b>d</b>",
                "<div>a b</div><p id=\"x\">cd</p>",
            ),
            (
                "<li><a href=y>e<img src=z></a><br>f",
                "<div><a href=\"y\">e<img src=\"z\"></a><br>f</div>",
            ),
            ("<svg><![CDATA[g]]></svg><![CDATA[h]]>", "<div>g</div>"),
            ("<svg><title>i</title><style/>j</svg>", "<div>j</div>"),
            ("<style/>p{}</style>k", "<div>k</div>"),
        ] {
            for how in [As::Document, As::Fragment] {
                let flat = super::flat_row(text, how).text;
                assert_eq!(flat, row, "{text}");
                assert!(super::fits(&read(&flat, how), how), "{text}");
            }
        }
    }

    #[test]
    fn a_preformatted_texts_leading_newline_survives_a_write() {
        let doc = "<pre>\n\nx</pre><textarea>\ny</textarea><listing>\n\nz</listing>";
        let once = written(doc);
        let twice = written(&once);
        assert_eq!(once, twice);
        assert!(once.contains("<pre>\n\nx</pre>"), "{once}");
    }
}

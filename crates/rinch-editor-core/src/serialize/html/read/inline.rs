//! Inline content: text, marks, and inline leaves and atoms.

use super::*;

/// How [`HtmlParser::parse_inline_node`] reads an element.
enum InlineRead {
    /// Read whole: dropped, or an atom.
    Done,
    /// Its content, with these marks.
    Inside(Vec<Mark>),
    /// Its content, with the marks around it.
    Through,
}

/// An `<img width>` the import keeps: the value HTML's dimension rules read
/// (`"320"`, `"320px"`, `" 320.4"` and `"320abc"` are all 320 px), when it is a
/// length (not a percentage) that rounds to 1 px or more, rounded to whole
/// pixels and clamped to [`IMAGE_MAX_WIDTH`]. An error (`"+5"`, `"-5"`,
/// `"\u{a0}64"`, `".5"`) or a percentage is no width.
pub(in crate::serialize::html) fn image_width(value: &str) -> Option<i64> {
    match parse_html_dimension(value)? {
        HtmlDimension::Length(px) => {
            let px = px.round();
            (px >= 1.0).then(|| (px.min(IMAGE_MAX_WIDTH as f64)) as i64)
        }
        HtmlDimension::Percentage(_) => None,
    }
}

/// `active` with `mark` in place of any mark of its type: of two links, or
/// two colours, one inside the other, the inner one is what the text has.
pub(in crate::serialize::html) fn with_mark(active: &[Mark], mark: Mark) -> Vec<Mark> {
    if active.iter().any(|m| m.type_name() == mark.type_name()) {
        let others: Vec<Mark> = active
            .iter()
            .filter(|m| m.type_name() != mark.type_name())
            .cloned()
            .collect();
        mark.add_to_set(&others)
    } else {
        mark.add_to_set(active)
    }
}

/// `nodes` as inline content: neighbouring text with the same marks is one
/// text node, as it is everywhere else in a document.
pub(in crate::serialize::html) fn inline_fragment(nodes: Vec<Node>) -> Fragment {
    let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
    // The text gathered onto the last node of `out`, when more than its own.
    let mut joined: Option<String> = None;
    fn settle(out: &mut [Node], joined: &mut Option<String>) {
        if let (Some(text), Some(last)) = (joined.take(), out.last_mut()) {
            *last = last.with_text(text.into());
        }
    }
    for node in nodes {
        match (out.last(), node.text()) {
            (Some(last), Some(text)) if last.is_text() && last.same_markup(&node) => {
                joined
                    .get_or_insert_with(|| last.text().unwrap_or_default().to_string())
                    .push_str(text);
            }
            _ => {
                settle(&mut out, &mut joined);
                out.push(node);
            }
        }
    }
    settle(&mut out, &mut joined);
    Fragment::from_children(out)
}

/// `node` with `mark` added to every inline node inside it that the inline
/// reader would have put it on, had the mark's element been inside the
/// block: text and images, where the parent allows the mark and the node
/// carries no mark of that type already (an inner link keeps its own href).
/// A hard break carries no mark, there as here (#1401), so
/// `<strong><p>a<br>b</p></strong>` and `<p><strong>a<br>b</strong></p>` are
/// one document.
pub(in crate::serialize::html) fn with_mark_inside(node: &Node, mark: &Mark) -> Node {
    // Counted (#1417): a walk per level of marks around nested blocks was
    // the cost the step counter did not see.
    step();
    if node.is_leaf() || node.is_text() {
        return node.clone();
    }
    let allowed = node.node_type().spec().marks.allows(mark.type_name());
    let children: Vec<Node> = node
        .content()
        .children()
        .iter()
        .map(|child| {
            if !child.is_inline() {
                with_mark_inside(child, mark)
            } else if allowed
                && child.type_name() != "hard_break"
                && !child
                    .marks()
                    .iter()
                    .any(|m| m.type_name() == mark.type_name())
            {
                child.with_marks(mark.add_to_set(child.marks()))
            } else {
                child.clone()
            }
        })
        .collect();
    if node.is_textblock() {
        // Text that differed only by this mark is one node now.
        node.copy_with_content(inline_fragment(children))
    } else {
        node.copy_with_content(Fragment::from_children(children))
    }
}

/// Whether a `<b>` / `<strong>` says in its own style that it is not bold:
/// Google Docs wraps everything it copies in `<b style="font-weight:normal">`.
fn weight_is_normal(attributes: &[(String, String)]) -> bool {
    attr(attributes, "style")
        .and_then(|style| parse_style(style, "font-weight"))
        .is_some_and(|w| matches!(w.trim().to_ascii_lowercase().as_str(), "normal" | "400"))
}

impl<'a> HtmlParser<'a> {
    /// The content of a textblock element. Its last `<br>` is the line end a
    /// browser draws no line for, so it is no `hard_break` (#3096):
    /// `<p><br></p>` is an empty paragraph, `<p>a<br><br></p>` (how the
    /// writer writes a paragraph ending in a hard break) `a` and one break.
    pub(in crate::serialize::html) fn parse_inline_children(
        &self,
        children: &[ParsedNode],
    ) -> Result<Fragment, ReadError> {
        let mut out = Inline::default();
        self.parse_inline(children, &[], &mut out)?;
        drop_line_end_break(&mut out, self.hard_break, LineEnd::Closed);
        Ok(inline_fragment(out.nodes))
    }

    /// Add `node` to `out`, after the space owed before it.
    pub(in crate::serialize::html) fn push_inline(
        &self,
        out: &mut Inline,
        node: Node,
    ) -> Result<(), ReadError> {
        if let Some(space) = out.space.take()
            && !out.nodes.is_empty()
        {
            out.nodes.push(self.schema.text(&space)?);
        }
        out.nodes.push(node);
        out.wbr_after = false;
        Ok(())
    }

    /// Read `nodes` as inline content. Every element is read through: one
    /// that is a mark, a leaf or a styled `<span>` as that, any other for
    /// its content alone.
    pub(in crate::serialize::html) fn parse_inline(
        &self,
        nodes: &[ParsedNode],
        active: &[Mark],
        out: &mut Inline,
    ) -> Result<(), ReadError> {
        for n in nodes {
            step();
            self.parse_inline_node(n, active, out)?;
        }
        Ok(())
    }

    /// One node of [`Self::parse_inline`].
    fn parse_inline_node(
        &self,
        n: &ParsedNode,
        active: &[Mark],
        out: &mut Inline,
    ) -> Result<(), ReadError> {
        let children = match n {
            ParsedNode::Text(t) => return self.push_text(t, active, out),
            ParsedNode::Element { children, .. } => children,
        };
        match self.inline_read(n, active, out)? {
            InlineRead::Done => Ok(()),
            InlineRead::Inside(next) => self.parse_inline(children, &next, out),
            InlineRead::Through => self.parse_inline(children, active, out),
        }
    }

    /// How [`Self::parse_inline_node`] reads the element `n`, inside the
    /// marks `active`. A leaf, or an atom, is added to `out` here.
    fn inline_read(
        &self,
        n: &ParsedNode,
        active: &[Mark],
        out: &mut Inline,
    ) -> Result<InlineRead, ReadError> {
        let ParsedNode::Element {
            tag, attributes, ..
        } = n
        else {
            return Ok(InlineRead::Done);
        };
        if is_dropped(tag) {
            return Ok(InlineRead::Done);
        }
        // An inline atom the writer wrote as a `<span>` (a claimed
        // image's export fallback): the atom; what is inside it is
        // the app's markup, not content. A span that names the atom
        // but makes none (an image with no usable `src` — what a live
        // editor's own DOM holds for a claimed image, whose `src` is
        // in the model, not on the host) is read as the inline
        // element it is, so its text is kept: the reader is total
        // about text (#1397), and an image with no source is none.
        if let Some(nt) = self.span_atom(tag, attributes)
            && let Some(leaf) = self.build_inline_leaf(nt, attributes, active)?
        {
            self.push_inline(out, leaf)?;
            return Ok(InlineRead::Done);
        }
        Ok(match self.inline_marks(tag, attributes, active, out)? {
            Some(next) => InlineRead::Inside(next),
            None => InlineRead::Through,
        })
    }

    fn push_text(&self, t: &str, active: &[Mark], out: &mut Inline) -> Result<(), ReadError> {
        if t.is_empty() {
            return Ok(());
        }
        self.push_inline(out, self.schema.text_with_marks(t, active.to_vec())?)
    }

    /// The marks on the content of an inline `tag` element, when they are
    /// not `active`. A leaf (br, img) is added to `out` here: it has no
    /// content.
    fn inline_marks(
        &self,
        tag: &str,
        attributes: &[(String, String)],
        active: &[Mark],
        out: &mut Inline,
    ) -> Result<Option<Vec<Mark>>, ReadError> {
        // A word-break opportunity: no node, but the line it is on is drawn.
        if tag == "wbr" {
            out.wbr_after = true;
            return Ok(None);
        }
        // Inline leaves (br, img).
        if let Some(nt) = self.inline_leaf.get(tag) {
            if let Some(leaf) = self.build_inline_leaf(nt, attributes, active)? {
                self.push_inline(out, leaf)?;
            }
            return Ok(None);
        }
        // Mark-bearing tags (strong, em, a, mark, …). One that makes no mark
        // (an <a> with no or an unsafe href) is transparent: its text is kept.
        if self.marks.contains_key(tag) {
            return Ok(self
                .mark_for(tag, attributes)?
                .map(|mark| with_mark(active, mark)));
        }
        // <span style>: style-derived marks (color → text_color, bg → highlight).
        if tag == "span" {
            return self.span_marks(attributes, active);
        }
        // Any other element → transparent.
        Ok(None)
    }

    fn build_inline_leaf(
        &self,
        nt: &NodeType,
        attributes: &[(String, String)],
        active: &[Mark],
    ) -> Result<Option<Node>, ReadError> {
        match nt.name() {
            "hard_break" => Ok(Some(self.make_node(
                nt,
                Attrs::from_iter(self.data_attr_pairs(nt, attributes)),
                Fragment::empty(),
            )?)),
            "image" => {
                // An empty `src` is no image: the writer writes no empty
                // attribute, so an image with one would not read back.
                let Some(src) = attr(attributes, "src").filter(|v| !v.is_empty()) else {
                    return Ok(None);
                };
                if !is_safe_url(src, true) {
                    return Ok(None);
                }
                let mut pairs: Vec<(&str, AttrValue)> = vec![("src", AttrValue::from(src))];
                // An empty `alt` or `title` is none: the writer writes
                // neither, so this reads back the same.
                if let Some(alt) = attr(attributes, "alt").filter(|v| !v.is_empty()) {
                    pairs.push(("alt", AttrValue::from(alt)));
                }
                if let Some(title) = attr(attributes, "title").filter(|v| !v.is_empty()) {
                    pairs.push(("title", AttrValue::from(title)));
                }
                if let Some(width) = attr(attributes, "width").and_then(image_width) {
                    pairs.push(("width", AttrValue::Int(width)));
                }
                pairs.extend(self.data_attr_pairs(nt, attributes));
                let img = self.make_node(nt, Attrs::from_iter(pairs), Fragment::empty())?;
                Ok(Some(if active.is_empty() {
                    img
                } else {
                    img.with_marks(active.to_vec())
                }))
            }
            _ => Ok(None),
        }
    }

    /// Resolve a mark-bearing tag to a `Mark`, or `None` if it cannot be formed
    /// (e.g. a link with no safe href → transparent passthrough).
    pub(in crate::serialize::html) fn mark_for(
        &self,
        tag: &str,
        attributes: &[(String, String)],
    ) -> Result<Option<Mark>, ReadError> {
        let Some(mt) = self.marks.get(tag).copied() else {
            return Ok(None);
        };
        match mt.name() {
            "link" => {
                let Some(href) = attr(attributes, "href") else {
                    return Ok(None);
                };
                if !is_safe_url(href, false) {
                    return Ok(None);
                }
                let mut pairs: Vec<(&str, AttrValue)> = vec![("href", AttrValue::from(href))];
                if let Some(title) = attr(attributes, "title")
                    && !title.is_empty()
                {
                    pairs.push(("title", AttrValue::from(title)));
                }
                if let Some(target) = attr(attributes, "target")
                    && !target.is_empty()
                {
                    pairs.push(("target", AttrValue::from(target)));
                }
                let attrs = mt.compute_attrs(&Attrs::from_iter(pairs))?;
                Ok(Some(Mark::new(mt.clone(), attrs)))
            }
            "highlight" => {
                let mut pairs: Vec<(&str, AttrValue)> = Vec::new();
                if let Some(style) = attr(attributes, "style")
                    && let Some(bg) =
                        parse_style(style, "background-color").filter(|c| is_safe_css_color(c))
                {
                    pairs.push(("color", AttrValue::from(bg)));
                }
                let attrs = mt.compute_attrs(&Attrs::from_iter(pairs))?;
                Ok(Some(Mark::new(mt.clone(), attrs)))
            }
            "bold" if weight_is_normal(attributes) => Ok(None),
            _ => {
                let attrs = mt.compute_attrs(&Attrs::new())?;
                Ok(Some(Mark::new(mt.clone(), attrs)))
            }
        }
    }

    /// Marks contributed by a `<span style>`: `color` → `text_color`,
    /// `background-color` → `highlight`, and the character formatting
    /// Google Docs writes as CSS (#1407): `font-weight` (`bold`, `bolder`,
    /// 600 and up; `normal`, `lighter` and below 600 take bold off, as a
    /// browser shows them), `font-style` (`italic` / `oblique`; `normal`
    /// takes italic off), `text-decoration` / `text-decoration-line`
    /// (`underline`, `line-through`) and `vertical-align` (`sub`, `super`),
    /// each as the mark the schema reads `<b>`, `<em>`, `<u>`, `<s>`,
    /// `<sub>` and `<sup>` as. A known source's default text colour was
    /// taken out of its copy before this reads it (`html_sources`, #3096).
    /// The marks of an app's own that read the span come first ([`MarkSpan`](crate::schema::MarkSpan)).
    /// Returns the new active mark set, or `None` for a span that says nothing.
    pub(in crate::serialize::html) fn span_marks(
        &self,
        attributes: &[(String, String)],
        active: &[Mark],
    ) -> Result<Option<Vec<Mark>>, ReadError> {
        let mut next = active.to_vec();
        // The app's own marks (`MarkSpan`), in name order: a mark set is a list.
        for mt in &self.span_marks {
            let read = mt.spec().span.map(|span| span.read);
            // Without an attribute the type requires it is no mark: an app's `read`
            // must not fail the whole paste.
            if let Some(attrs) = read
                .and_then(|read| read(attributes))
                .and_then(|attrs| mt.compute_attrs(&attrs).ok())
            {
                next = with_mark(&next, Mark::new((*mt).clone(), attrs));
            }
        }
        let Some(style) = attr(attributes, "style") else {
            return Ok((next != active).then_some(next));
        };
        if let (Some(color), Some(mt)) = (
            parse_style(style, "color").filter(|c| is_safe_css_color(c)),
            self.schema.mark_type("text_color"),
        ) {
            let attrs = mt.compute_attrs(&Attrs::from_iter([("color", AttrValue::from(color))]))?;
            next = with_mark(&next, Mark::new(mt.clone(), attrs));
        }
        // `transparent` is no highlight: Google Docs says it on every span.
        if let (Some(bg), Some(mt)) = (
            parse_style(style, "background-color")
                .filter(|c| is_safe_css_color(c) && !c.trim().eq_ignore_ascii_case("transparent")),
            self.schema.mark_type("highlight"),
        ) {
            let attrs = mt.compute_attrs(&Attrs::from_iter([("color", AttrValue::from(bg))]))?;
            next = with_mark(&next, Mark::new(mt.clone(), attrs));
        }
        let lower =
            |property: &str| parse_style(style, property).map(|v| v.trim().to_ascii_lowercase());
        if let Some(weight) = lower("font-weight") {
            let bold = match weight.as_str() {
                "bold" | "bolder" => Some(true),
                "normal" | "lighter" => Some(false),
                n => n.parse::<f32>().ok().map(|n| n >= 600.0),
            };
            next = self.style_mark(next, "strong", bold)?;
        }
        if let Some(font_style) = lower("font-style") {
            let italic = if font_style == "normal" {
                Some(false)
            } else if font_style.starts_with("italic") || font_style.starts_with("oblique") {
                Some(true)
            } else {
                None
            };
            next = self.style_mark(next, "em", italic)?;
        }
        // A decoration is drawn over an inner element's text whatever that
        // element says, so `none` takes nothing off.
        for property in ["text-decoration", "text-decoration-line"] {
            if let Some(line) = lower(property) {
                for word in line.split_ascii_whitespace() {
                    match word {
                        "underline" => next = self.style_mark(next, "u", Some(true))?,
                        "line-through" => next = self.style_mark(next, "s", Some(true))?,
                        _ => {}
                    }
                }
            }
        }
        match lower("vertical-align").as_deref() {
            Some("sub") => next = self.style_mark(next, "sub", Some(true))?,
            Some("super") => next = self.style_mark(next, "sup", Some(true))?,
            _ => {}
        }
        Ok(Some(next))
    }

    /// `active` with the mark the schema reads `tag` as added (`Some(true)`)
    /// or taken off (`Some(false)`); unchanged for `None` or a schema that
    /// reads no mark from `tag`.
    fn style_mark(
        &self,
        active: Vec<Mark>,
        tag: &str,
        on: Option<bool>,
    ) -> Result<Vec<Mark>, ReadError> {
        let (Some(on), Some(mt)) = (on, self.marks.get(tag)) else {
            return Ok(active);
        };
        if on {
            let attrs = mt.compute_attrs(&Attrs::new())?;
            Ok(with_mark(&active, Mark::new((*mt).clone(), attrs)))
        } else {
            Ok(active
                .into_iter()
                .filter(|m| m.type_name() != mt.name())
                .collect())
        }
    }
}

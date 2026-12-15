//! An end tag, and the elements it and the end of input close.

use super::*;

impl<'a> HtmlFragmentParser<'a> {
    /// At `</`.
    pub(in crate::serialize::html_tree) fn end_tag(&mut self) {
        let bytes = self.input.as_bytes();
        match bytes.get(self.pos + 2) {
            Some(b) if b.is_ascii_alphabetic() => {}
            // `</>` is nothing; `</ x>` is a comment.
            _ => {
                self.pos += 2;
                self.skip_past(b'>');
                return;
            }
        }
        self.pos += 2;
        let tag = self.tag_name();
        self.skip_past(b'>');
        self.after_document_tag = matches!(tag.as_str(), "html" | "head" | "body");
        match tag.as_str() {
            "html" | "body" => {
                self.trim_line_end();
                return;
            }
            "head" => {
                self.in_head = false;
                return;
            }
            // `</br>` is a `<br>`.
            "br" => {
                self.push_closed(tag, Vec::new(), String::new());
                return;
            }
            _ => {}
        }
        self.end_element(&tag);
    }

    /// The end tag of `tag`, for an element that is no document tag.
    pub(in crate::serialize::html_tree) fn end_element(&mut self, tag: &str) {
        let heading = is_heading(tag);
        let table_part = is_table_part(tag);
        let special = is_special(tag);
        let formatting = is_formatting(tag);
        // The part of an `<svg>` or `<math>` that holds HTML is a scope too.
        // Across one, with no block open, the end tag still closes its
        // element and the drawing with it, as it always has: what follows
        // would be read into the drawing otherwise, and dropped with it.
        let drawing_scope = |open: &str| {
            self.foreign > 0 && matches!(open, "foreignobject" | "desc" | "annotation-xml")
        };
        // What an end tag does not reach across.
        let barrier = |open: &str| match open {
            "table" => tag != "table",
            // A row or a row group with no `<table>` around it stands for
            // its table.
            "td" | "th" | "caption" | "tr" | "tbody" | "thead" | "tfoot" => {
                tag != "table" && !table_part
            }
            // A formatting element's end tag reaches across a block
            // (`end_under`), and not out of what HTML calls a scope.
            // (Nor out of a `<select>`, where a browser skips it too.)
            _ if formatting => matches!(open, "applet" | "marquee" | "object" | "select"),
            "ul" | "ol" => tag == "li" || !special,
            _ => !special && is_special(open),
        };
        // The element the tag ends, and whether a block is open above it.
        let mut found = None;
        let mut across_block = false;
        let mut across_scope = false;
        let mut scanned = false;
        for i in (0..self.stack.len()).rev().take(MAX_SCAN) {
            step();
            let open = self.stack[i].tag.as_str();
            if open == tag || (heading && is_heading(open)) {
                found = Some(i);
                scanned = true;
                break;
            }
            if barrier(open) {
                scanned = true;
                break;
            }
            across_block |= is_special(open);
            across_scope |= drawing_scope(open);
        }
        if !scanned && self.stack.len() > MAX_SCAN {
            // Further up than the scan looks: the same rule, from the index.
            let nearest = if heading {
                self.nearest_scope(is_heading)
            } else {
                self.last_open(tag)
            };
            if let Some(nearest) = nearest
                && self.nearest_scope(barrier).is_none_or(|b| b <= nearest)
            {
                found = Some(nearest);
                across_block = self.nearest_scope(is_special).is_some_and(|b| b > nearest);
                // (Whether a drawing's scope is between does not matter
                // here: with a block between, an element this far up has
                // more open above it than `end_under` takes.)
            }
        }
        match found {
            // Out of a drawing's HTML part a browser skips the end tag.
            Some(_) if formatting && across_block && across_scope => {}
            Some(found) if formatting && across_block => self.end_under(found),
            Some(found) => {
                if formatting {
                    self.forget_active(found);
                }
                self.close_to(found);
            }
            // A formatting element a block's end closed already: it is
            // not opened again.
            None if formatting => {
                if let Some(i) = self.active_named(tag) {
                    self.active.remove(i);
                }
            }
            // In a browser a `</p>` with no `<p>` to close is an empty
            // `<p>`: the line ends there. An empty block that is no
            // paragraph says that and no more (an empty paragraph would be
            // a blank line of its own).
            None if tag == "p" => self.push_closed("div".to_string(), Vec::new(), String::new()),
            None => {}
        }
    }

    /// The end tag of the formatting element at `at`, read while a block is
    /// open above it (`<b>a<div>b</b>c</div>d`). As in a browser, the
    /// element ends there and what it held stays formatted: every element
    /// open above it gets a copy of it around what that element holds so
    /// far, and what is read from here on is outside it. An element open
    /// above the innermost block that is no formatting element ends too.
    ///
    /// The tree gets no deeper: the element leaves every path it was on,
    /// and a copy joins each such path once.
    pub(in crate::serialize::html_tree) fn end_under(&mut self, at: usize) {
        if self.stack.len() - 1 - at > MAX_ADOPT {
            return;
        }
        let blocks = self.stack[at + 1..]
            .iter()
            .filter(|open| is_special(&open.tag))
            .count();
        steps(blocks as u64);
        if blocks > MAX_ADOPT_BLOCKS {
            return;
        }
        // Above the innermost block: a browser pops these, and opens the
        // formatting elements among them again for what follows.
        let mut i = self.stack.len() - 1;
        while i > at {
            step();
            let open = self.stack[i].tag.as_str();
            if is_special(open)
                || is_foreign(open)
                || is_flat_block(open)
                || crate::serialize::html::is_dropped(open)
            {
                break;
            }
            if !open.is_empty() && !is_formatting(open) {
                self.end_one_under(i);
            }
            // Closing the innermost element takes the ended ones under it
            // along; the one at `at` is not ended yet.
            i = (i - 1).min(self.stack.len() - 1);
        }
        self.forget_active(at);
        self.end_one_under(at);
    }

    /// End the element at `at` and leave what is open above it open.
    fn end_one_under(&mut self, at: usize) {
        if at + 1 == self.stack.len() {
            self.close_to(at);
            return;
        }
        let tag = std::mem::take(&mut self.stack[at].tag);
        let attributes = std::mem::take(&mut self.stack[at].attributes);
        // It is the innermost open element of its name.
        let unlisted = self.open_at.get_mut(&tag).and_then(Vec::pop);
        debug_assert_eq!(unlisted, Some(at));
        // Past the depth limit an inline element is no element: it has
        // nothing to keep.
        if at >= MAX_DEPTH {
            return;
        }
        let bytes: usize = attributes.iter().map(|(k, v)| k.len() + v.len()).sum();
        for open in &mut self.stack[at..] {
            step();
            if open.children.is_empty() {
                continue;
            }
            steps((bytes / 64) as u64);
            open.children = vec![ParsedNode::Element {
                tag: tag.clone(),
                attributes: attributes.clone(),
                children: std::mem::take(&mut open.children),
                holds_block: false,
            }];
        }
    }

    /// Close every open element from index `to` up.
    pub(in crate::serialize::html_tree) fn close_to(&mut self, to: usize) {
        while self.stack.len() > to {
            self.pop_open();
        }
        // An element ended under the ones just closed (`end_under`) has
        // nothing open above it now: it is no longer in the way.
        while self.stack.last().is_some_and(|open| open.tag.is_empty()) {
            self.pop_open();
        }
    }

    /// Close the innermost open element.
    fn pop_open(&mut self) {
        let Some(mut open) = self.stack.pop() else {
            return;
        };
        if matches!(open.tag.as_str(), "svg" | "math") {
            self.foreign -= 1;
        }
        if is_marker(&open.tag)
            && let Some(marker) = self
                .active
                .iter()
                .rposition(|entry| matches!(entry, Active::Marker))
        {
            self.active.truncate(marker);
        }
        if let Some(indices) = self.open_at.get_mut(&open.tag) {
            indices.pop();
        }
        let at = self.stack.len();
        if open.tag.is_empty() {
            // Ended earlier: what it holds is its parent's.
            if at < MAX_DEPTH && !open.children.is_empty() {
                steps((open.children.len() / 8) as u64);
                // (It is closed as soon as the last element open above it
                // is, so these are the elements that closed under it.)
                self.siblings().append(&mut open.children);
            }
            return;
        }
        if at < MAX_DEPTH {
            self.siblings().push(ParsedNode::Element {
                tag: open.tag,
                attributes: open.attributes,
                children: open.children,
                holds_block: false,
            });
            return;
        }
        // Flattened: an inline element gave its content where it stood,
        // and a dropped one kept its own to itself.
        if self.flat_dropped == Some(at) {
            self.flat_dropped = None;
        } else if self.flat_blocks.last() == Some(&at) {
            self.flat_blocks.pop();
            self.push_flat(open.tag, open.attributes, open.children, open.split);
        }
    }

    /// Close the nearest open element `closes` accepts, looking no further
    /// than the first one `stops` accepts.
    fn close_nearest(&mut self, closes: impl Fn(&str) -> bool, stops: impl Fn(&str) -> bool) {
        for i in (0..self.stack.len()).rev().take(MAX_SCAN) {
            step();
            let open = self.stack[i].tag.as_str();
            if closes(open) {
                self.close_to(i);
                return;
            }
            if stops(open) {
                return;
            }
        }
        if self.stack.len() > MAX_SCAN
            && let Some(found) = self.nearest_scope(&closes)
            && self.nearest_scope(&stops).is_none_or(|stop| stop <= found)
        {
            self.close_to(found);
        }
    }

    /// Close the outermost open element `closes` accepts that is inside the
    /// nearest open `<table>` (or inside none).
    fn close_in_table(&mut self, closes: impl Fn(&str) -> bool) {
        if self.stack.len() > MAX_SCAN {
            let inside = self.last_open("table").map_or(0, |table| table + 1);
            let outermost = SCOPE_NAMES
                .iter()
                .filter(|name| closes(name))
                .filter_map(|name| {
                    step();
                    let indices = self.open_at.get(*name)?;
                    indices
                        .get(indices.partition_point(|i| *i < inside))
                        .copied()
                })
                .min();
            if let Some(i) = outermost {
                self.close_to(i);
            }
            return;
        }
        let mut outermost = None;
        for i in (0..self.stack.len()).rev().take(MAX_SCAN) {
            step();
            let open = self.stack[i].tag.as_str();
            if open == "table" {
                break;
            }
            if closes(open) {
                outermost = Some(i);
            }
        }
        if let Some(i) = outermost {
            self.close_to(i);
        }
    }

    /// The end tags a start tag of `tag` implies.
    pub(in crate::serialize::html_tree) fn imply_end_tags(&mut self, tag: &str) {
        if closes_p(tag) {
            self.close_nearest(
                |open| open == "p",
                |open| {
                    open == "button"
                        || open == "object"
                        || open == "table"
                        || is_table_part(open)
                        || is_foreign(open)
                },
            );
        }
        match tag {
            "li" => self.close_nearest(
                |open| open == "li",
                |open| {
                    is_foreign(open) || is_special(open) && !matches!(open, "address" | "div" | "p")
                },
            ),
            "dd" | "dt" => self.close_nearest(
                |open| matches!(open, "dd" | "dt"),
                |open| {
                    is_foreign(open) || is_special(open) && !matches!(open, "address" | "div" | "p")
                },
            ),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if self.stack.last().is_some_and(|open| is_heading(&open.tag)) {
                    self.close_to(self.stack.len() - 1);
                }
            }
            "td" | "th" => self.close_nearest(
                |open| matches!(open, "td" | "th" | "caption" | "colgroup"),
                |open| matches!(open, "tr" | "tbody" | "thead" | "tfoot" | "table"),
            ),
            "tr" => self
                .close_in_table(|open| matches!(open, "tr" | "td" | "th" | "caption" | "colgroup")),
            "tbody" | "thead" | "tfoot" | "caption" | "colgroup" => {
                self.close_in_table(is_table_part)
            }
            _ => {}
        }
    }
}

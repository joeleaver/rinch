//! Caret geometry in a text block.

use super::*;

impl WebDocument {
    /// The caret at flat UTF-8 `byte_offset` in `block`, as a viewport
    /// `(x, y, height)`, on `affinity`'s side of a soft wrap (#301).
    ///
    /// The browser draws a collapsed range at a soft-wrap point at the end of
    /// the upper line (measured, Chrome 153, after a hanging space and inside an
    /// `overflow-wrap`-broken word alike): that is the `Upstream` caret. A
    /// `Downstream` one there is drawn at the start of the character after it,
    /// on the lower line. A wrap point is recognised by that character sitting
    /// on a later line than the collapsed range; its start edge is its left for
    /// a left-to-right run and its right for a right-to-left one, told apart by
    /// where a caret just after it draws. A caret the browser gives no rect
    /// (beside a preserved `"\n"`) is drawn where what follows it starts
    /// ([`Self::caret_where_next_starts_at`]). `None` for a block with no text.
    pub(super) fn text_caret_viewport_rect(
        &self,
        block: &web_sys::Node,
        byte_offset: usize,
        affinity: CaretAffinity,
    ) -> Option<(f32, f32, f32)> {
        let (text_node, off) = find_text_node_at_byte_offset(block, byte_offset)?;
        let range = self.browser_doc.create_range().ok()?;
        range.set_start(&text_node, off).ok()?;
        range.set_end(&text_node, off).ok()?;
        let collapsed = range.get_bounding_client_rect();
        if collapsed.height() <= 0.0 {
            // Chrome gives no rect to a collapsed range in preserved-newline
            // text right before a `"\n"` (the empty line of a code block's
            // `ab\n\ncd`, the start of `\nab`) and at the end of a text node
            // ending in one (`ab\n`, #1172). The caret is drawn where what
            // follows it starts (#1202).
            return self.caret_where_next_starts_at(&text_node, off, block);
        }
        // Firefox does give that caret a rect, and for the one right after a
        // preserved `"\n"` it is the newline's own box: the line the newline
        // ends, one above the caret's (measured, Firefox 155 and 157: `ab\n\ncd`
        // in a `<pre>` at offset 3 answers the end of `ab`, and `ab\n` at 3,
        // before the trailing-break placeholder, the same). A hard line break
        // is not a soft wrap, so the caret after it has one line whatever its
        // affinity: where what follows starts, when that is a line further
        // down. Chrome's collapsed range is already there (or has no rect,
        // above), so nothing moves in it.
        if self.follows_a_preserved_newline(&text_node, off)
            && let Some(next) = self.caret_where_next_starts_at(&text_node, off, block)
            && next.1 as f64 >= collapsed.y() + collapsed.height() * 0.5
        {
            return Some(next);
        }
        let upstream = (
            collapsed.x() as f32,
            collapsed.y() as f32,
            collapsed.height() as f32,
        );
        if affinity == CaretAffinity::Upstream {
            return Some(upstream);
        }
        let Some((next_node, start, len)) = find_char_at_byte_offset(block, byte_offset) else {
            return Some(upstream);
        };
        match self.char_start_edge(&next_node, start, len) {
            Some(ch) if ch.1 as f64 >= collapsed.y() + collapsed.height() * 0.5 => Some(ch),
            _ => Some(upstream),
        }
    }

    /// Whether UTF-16 offset `off` of `text_node` is right after a `"\n"` the
    /// text's `white-space` preserves as a line break (`pre`, `pre-wrap`,
    /// `pre-line`, `break-spaces`: every editor block). In collapsing text a
    /// `"\n"` is a space, and the caret after it is an ordinary one.
    pub(super) fn follows_a_preserved_newline(&self, text_node: &web_sys::Node, off: u32) -> bool {
        if off == 0 {
            return false;
        }
        let text = text_node.text_content().unwrap_or_default();
        if text.encode_utf16().nth(off as usize - 1) != Some(u16::from(b'\n')) {
            return false;
        }
        let Some(parent) = text_node.parent_element() else {
            return false;
        };
        let Some(style) = self
            .browser_doc
            .default_view()
            .and_then(|w| w.get_computed_style(&parent).ok().flatten())
        else {
            return false;
        };
        let ws = style.get_property_value("white-space").unwrap_or_default();
        ws.starts_with("pre") || ws.contains("break-spaces") || ws.contains("preserve")
    }

    /// The start edge of the character at UTF-16 `start..start + len` of
    /// `text_node`, as a viewport `(x, y, height)`: its left for a
    /// left-to-right run and its right for a right-to-left one, told apart by
    /// where a caret just after it draws. `None` when the character has no
    /// box.
    pub(super) fn char_start_edge(
        &self,
        text_node: &web_sys::Node,
        start: u32,
        len: u32,
    ) -> Option<(f32, f32, f32)> {
        let range = self.browser_doc.create_range().ok()?;
        range.set_start(text_node, start).ok()?;
        range.set_end(text_node, start + len).ok()?;
        // The glyph's own box: the LAST client rect. After a hyphenated
        // soft-hyphen break the character's range also covers the break, so its
        // bounding rect spans both lines and starts on the upper one — which
        // read as "not on a later line" and answered upstream (#1115).
        let ch = match range.get_client_rects() {
            Some(list) if list.length() > 0 => list.item(list.length() - 1)?,
            _ => range.get_bounding_client_rect(),
        };
        if ch.height() <= 0.0 {
            return None;
        }
        // A caret just after the character is at its end edge; the start edge
        // is the other one. (A `"\n"`'s box has no width: either edge.)
        range.collapse_with_to_start(false);
        let after = range.get_bounding_client_rect().x();
        let x = if (after - ch.left()).abs() < (after - ch.right()).abs() {
            ch.right()
        } else {
            ch.left()
        };
        Some((x as f32, ch.y() as f32, ch.height() as f32))
    }

    /// Where whatever follows UTF-16 offset `off` of `text_node` in `block`
    /// starts, as a viewport `(x, y, height)`: the start edge of the
    /// character at `off`, else (at the node's end) the start of the next
    /// text or `<br>` in `block` ([`Self::caret_where_next_starts`]).
    ///
    /// This is the caret the browser gives no rect (#1202). Measured in
    /// Chrome 153, a collapsed range has none right before a preserved
    /// segment break (`"\n"`, `"\r"`), at the end of a text node ending in
    /// `"\n"`, and in an empty text node — though not at every such position
    /// (`pre`'s `a\n \nb` has one after the space, `pre-wrap`'s does not).
    /// The range over the character that follows does have one: for a
    /// newline, a zero-width box at its start, on the line the caret is on.
    pub(super) fn caret_where_next_starts_at(
        &self,
        text_node: &web_sys::Node,
        off: u32,
        block: &web_sys::Node,
    ) -> Option<(f32, f32, f32)> {
        let text = text_node.text_content().unwrap_or_default();
        let units: Vec<u16> = text.encode_utf16().collect();
        if let Some(&unit) = units.get(off as usize) {
            // A surrogate pair is one character.
            let len = if (0xD800..0xDC00).contains(&unit) {
                2
            } else {
                1
            };
            return self.char_start_edge(text_node, off, len);
        }
        self.caret_where_next_starts(text_node, block)
    }

    /// The caret beside the `<br>` `br` inside `block`, as a viewport
    /// `(x, y, height)`: before it (its own box: the end of its line), or
    /// after it — the start of the line it ends, which is where whatever comes
    /// next in `block` is drawn: the first character of the next text, or the
    /// next `<br>` when that line is empty (#1172).
    ///
    /// A `<br>` has no text bytes in the browser, so the byte offsets on its two
    /// sides are one number, and so are those around two in a row: the byte
    /// query drew the caret after a break at the next *character*, a line too
    /// far down after `a<br><br>b`'s first break, and at the end of line 1
    /// after a trailing one, where nothing follows but the editor's
    /// trailing-break placeholder. The rich-text view names the break instead
    /// ([`DomLayout::query_inline_box_caret_rect`](rinch_core::dom::DomLayout::query_inline_box_caret_rect)).
    ///
    /// `None` when `br` is not a `<br>` in `block`, or when what follows it is
    /// neither text nor a `<br>` (an image: the byte query answers that). A
    /// node view's inline host (a claimed image) and an `<img>` are answered
    /// from their box: the caret before one at its left edge, after it at its
    /// right, as tall as the box. An `<img>` has no bytes either, so the byte
    /// query drew a caret between two images that a soft wrap separates past
    /// the second one (#1712).
    pub(super) fn br_caret_viewport_rect(
        &self,
        block_id: u64,
        br_id: u64,
        after: bool,
    ) -> Option<(f32, f32, f32)> {
        let block = self.nodes.get(&block_id)?;
        let br = self.nodes.get(&br_id)?;
        let el = br.dyn_ref::<web_sys::Element>()?;
        if !block.contains(Some(br)) {
            return None;
        }
        let rect_of = |r: web_sys::DomRect| {
            (r.height() > 0.0).then(|| (r.x() as f32, r.y() as f32, r.height() as f32))
        };
        // An image, or a claimed one (a node view's inline-block `<span>`): the
        // caret before it is at its left edge, after it at its right, as tall
        // as its box.
        if is_node_view_host(br) || el.tag_name().eq_ignore_ascii_case("img") {
            let r = el.get_bounding_client_rect();
            let x = if after { r.right() } else { r.left() };
            return rect_of(r).map(|(_, y, h)| (x as f32, y, h));
        }
        if !el.tag_name().eq_ignore_ascii_case("br") {
            return None;
        }
        if !after {
            return rect_of(el.get_bounding_client_rect());
        }
        self.caret_where_next_starts(br, block)
    }

    /// The caret at the start of whatever comes after `node` in `block` —
    /// the first position of the next text, or the next `<br>`'s box — as a
    /// viewport `(x, y, height)`. `None` when that is neither (an image), or
    /// when nothing follows.
    pub(super) fn caret_where_next_starts(
        &self,
        node: &web_sys::Node,
        block: &web_sys::Node,
    ) -> Option<(f32, f32, f32)> {
        let rect_of = |r: web_sys::DomRect| {
            (r.height() > 0.0).then(|| (r.x() as f32, r.y() as f32, r.height() as f32))
        };
        let mut next = next_leaf_in(node, block);
        while let Some(node) = next {
            if node.node_type() == web_sys::Node::TEXT_NODE {
                if !node.text_content().unwrap_or_default().is_empty() {
                    let range = self.browser_doc.create_range().ok()?;
                    range.set_start(&node, 0).ok()?;
                    range.set_end(&node, 0).ok()?;
                    // A text beginning with a `"\n"` has no rect at its
                    // start either: that newline's own box (#1202).
                    return rect_of(range.get_bounding_client_rect())
                        .or_else(|| self.caret_where_next_starts_at(&node, 0, block));
                }
            } else if let Some(e) = node.dyn_ref::<web_sys::Element>() {
                if e.tag_name().eq_ignore_ascii_case("br") {
                    return rect_of(e.get_bounding_client_rect());
                }
                return None;
            }
            next = next_leaf_in(&node, block);
        }
        None
    }
}

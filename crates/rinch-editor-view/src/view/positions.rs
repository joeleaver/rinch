//! Mapping model positions to the host's textblocks and flat byte offsets,
//! and back.

use super::*;

impl RinchDomEditorView {
    /// Resolve a model [`Pos`] to its host caret address `(textblock element id,
    /// flat UTF-8 byte offset)` — the address app-side geometry (caret point,
    /// vertical movement) queries Parley with. `None` if `pos` isn't in a textblock.
    pub(crate) fn caret_address(&self, doc: &Node, pos: Pos) -> Option<(u64, usize)> {
        self.caret_target(doc, pos)
            .map(|(dom, byte)| (dom.node_id().0, byte))
    }

    /// Set the side of a soft wrap the next caret pass draws the caret on.
    pub(crate) fn set_caret_affinity(&mut self, affinity: CaretAffinity) {
        self.caret_affinity = affinity;
    }

    /// Whether an IME composition (preedit) is being shown — the input method
    /// owns the keyboard until it commits or cancels.
    pub(crate) fn is_composing(&self) -> bool {
        self.preedit.is_some()
    }

    /// The composition being shown, if any.
    pub(crate) fn preedit(&self) -> Option<&str> {
        self.preedit.as_deref()
    }

    /// Resolve a model [`Pos`] to the host caret address `(textblock element, flat
    /// UTF-8 byte offset)` for the Parley layout query (the A15 char→byte IFC map).
    /// `None` when the position is not inside a textblock.
    pub(super) fn caret_target(&self, doc: &Node, pos: Pos) -> Option<(NodeHandle, usize)> {
        let r = doc.resolve(pos).ok()?;
        if !r.parent().is_textblock() {
            return None;
        }
        // Walk the descriptor tree to the textblock that owns `pos`, mirroring the
        // resolved path's child indices.
        let mut desc = &self.root;
        for d in 0..r.depth() {
            desc = desc.children.get(r.index(d))?;
        }
        let flat_byte = textblock_flat_byte(&desc.node, r.parent_offset(), self.flat);
        let generated = self.generated_ranges(desc.dom.node_id().0);
        Some((desc.dom.clone(), host_flat_byte(&generated, flat_byte)))
    }

    /// The stretches of textblock `block_id`'s host flat bytes that hold CSS
    /// generated content ([`DomLayout::generated_flat_ranges`](rinch_core::dom::DomLayout::generated_flat_ranges), #891), which
    /// the model's text does not: [`host_flat_byte`] steps over them. None
    /// when the host is gone or busy (a document being written answers no
    /// geometry either).
    pub(super) fn generated_ranges(&self, block_id: u64) -> Vec<GeneratedFlatRange> {
        let Some(host) = self.doc.upgrade() else {
            return Vec::new();
        };
        let Ok(d) = host.try_borrow() else {
            return Vec::new();
        };
        d.generated_flat_ranges(block_id)
    }

    /// Map a host caret address — `(textblock element id, flat UTF-8 byte offset)`,
    /// as produced by a pointer hit-test — back to a model [`Pos`] (the inverse of
    /// [`Self::caret_target`]). `None` if `textblock_dom_id` isn't a known
    /// textblock in this view.
    pub(crate) fn pos_at(&self, textblock_dom_id: u64, ifc_byte: usize) -> Option<Pos> {
        let (content_start, block) = find_block(&self.root, textblock_dom_id, 0)?;
        let generated = self.generated_ranges(textblock_dom_id);
        let ifc_byte = model_flat_byte(&generated, ifc_byte);
        Some(Pos(
            content_start + ifc_byte_to_char(block, ifc_byte, self.flat)
        ))
    }

    /// The inverse of [`Self::pos_in_textblock`]: the textblock holding `pos` (its
    /// host element id) and `pos`'s offset into that block's content, a leaf
    /// counting one. `None` when `pos` is not inside a textblock.
    pub(crate) fn textblock_offset(&self, doc: &Node, pos: Pos) -> Option<(u64, usize)> {
        let r = doc.resolve(pos).ok()?;
        if !r.parent().is_textblock() {
            return None;
        }
        let mut desc = &self.root;
        for d in 0..r.depth() {
            desc = desc.children.get(r.index(d))?;
        }
        Some((desc.dom.node_id().0, r.parent_offset()))
    }

    /// The model position on `after`'s side of the inline leaf whose host
    /// element is `leaf_dom_id` — before it, or after it when `after`. `None`
    /// if that element is not an inline leaf in this view. What a pointer hit
    /// on an image's half resolves to (#1104), since the flat byte offset of
    /// [`Self::pos_at`] is the same number on both of its sides.
    pub(crate) fn pos_beside_inline_leaf(&self, leaf_dom_id: u64, after: bool) -> Option<Pos> {
        let (pos, node) = self.node_pos_for_host(leaf_dom_id)?;
        (node.is_inline() && node.node_type().is_leaf()).then_some(Pos(pos + usize::from(after)))
    }

    /// The model [`Pos`] `offset` positions into the textblock whose host element
    /// is `textblock_dom_id` — a text character and an inline leaf (image, hard
    /// break) each count one, as in the model. Clamped to the block's end. `None`
    /// if `textblock_dom_id` isn't a known textblock in this view.
    ///
    /// Unlike a flat byte offset ([`Self::pos_at`]), this names a side of a leaf:
    /// a leaf is one position wide and, in the browser (and for an image on
    /// rinch-dom), zero text bytes wide, so the byte offset just before it and
    /// the one just after it are the same number (#1025).
    pub(crate) fn pos_in_textblock(&self, textblock_dom_id: u64, offset: usize) -> Option<Pos> {
        let (content_start, block) = find_block(&self.root, textblock_dom_id, 0)?;
        Some(Pos(content_start + offset.min(block.content().size())))
    }
}

/// What the host's flat byte offsets make of the two things in a textblock
/// whose width there is not their UTF-8 length in the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FlatWidths {
    /// The bytes a hard break's `<br>` occupies
    /// ([`DomLayout::line_break_flat_bytes`](rinch_core::dom::DomLayout::line_break_flat_bytes)): `1` on rinch-dom, whose inline
    /// layout pushes `"\n"` for it, `0` in the browser.
    pub(super) line_break: usize,
    /// The bytes a tab occupies ([`DomLayout::tab_flat_bytes`](rinch_core::dom::DomLayout::tab_flat_bytes)): `1` on
    /// rinch-dom (a space widened to its tab stop, #1122) and in the browser.
    /// rinch-dom answered `4` while it laid a tab out as four spaces (#1109).
    pub(super) tab: usize,
    /// The chars the host lays out as something of another length, and its
    /// flat bytes for each ([`DomLayout::substituted_char_flat_bytes`](rinch_core::dom::DomLayout::substituted_char_flat_bytes)):
    /// rinch-dom's U+2028, U+2029, U+0085 and U+000C (#1181), none in the
    /// browser.
    pub(super) substituted: &'static [(char, usize)],
}

impl FlatWidths {
    /// Plain UTF-8 text with no bytes for a `<br>`: the browser, and a host
    /// that cannot be asked.
    pub(super) const UTF8: FlatWidths = FlatWidths {
        line_break: 0,
        tab: 1,
        substituted: &[],
    };

    pub(super) fn of(doc: &dyn DomDocument) -> FlatWidths {
        FlatWidths {
            line_break: doc.line_break_flat_bytes(),
            tab: doc.tab_flat_bytes(),
            substituted: doc.substituted_char_flat_bytes(),
        }
    }

    /// The flat bytes of one model char of text.
    fn char_bytes(&self, ch: char) -> usize {
        if ch == '\t' {
            return self.tab;
        }
        self.substituted
            .iter()
            .find(|&&(c, _)| c == ch)
            .map_or(ch.len_utf8(), |&(_, n)| n)
    }

    /// The flat bytes of a run of model text.
    fn text_bytes(&self, text: &str) -> usize {
        if self.tab == 1 && self.substituted.is_empty() {
            text.len()
        } else {
            text.chars().map(|ch| self.char_bytes(ch)).sum()
        }
    }
}

/// The model **char** offset within a textblock for a flat UTF-8 `ifc_byte` offset
/// — the inverse of [`textblock_flat_byte`], used to turn a pointer hit into a
/// cursor position. Leaves count as one char (matching `textblock_flat_byte`);
/// a byte inside a leaf's own flat bytes (a `<br>`'s `"\n"`) is the position
/// before it. A byte inside a tab's flat bytes (a host whose tab is several,
/// as rinch-dom's four spaces were until #1122) picks a side of the tab
/// (#1109): the first of them is before it, the rest after. With four, a press
/// landed before the tab on its first 3/8 and after it from 3/8 on, where a
/// browser splits at the middle; rinch-dom's tab is one byte now, one cluster
/// that a pointer hit splits at its middle.
/// A byte inside a substituted char's flat bytes (rinch-dom's NBSP + ZWSP for
/// U+2028, #1181) is after it: the first of them is the visible half.
pub(super) fn ifc_byte_to_char(block: &Node, ifc_byte: usize, flat: FlatWidths) -> usize {
    let mut bytes = 0usize;
    let mut chars = 0usize;
    for i in 0..block.child_count() {
        let child = block.child(i);
        if let Some(text) = child.text() {
            let run_bytes = flat.text_bytes(text);
            if ifc_byte <= bytes + run_bytes {
                let into_byte = ifc_byte - bytes;
                let mut b = 0usize;
                for ch in text.chars() {
                    if b >= into_byte {
                        return chars;
                    }
                    let width = flat.char_bytes(ch);
                    if ch == '\t' && 2 * (into_byte - b) < width {
                        return chars;
                    }
                    b += width;
                    chars += 1;
                }
                return chars;
            }
            bytes += run_bytes;
            chars += text.chars().count();
        } else {
            let width = leaf_flat_bytes(child, flat);
            if ifc_byte < bytes + width {
                return chars;
            }
            bytes += width;
            chars += 1;
        }
    }
    chars
}

/// The host's flat byte for the model's flat byte `model` of a textblock whose
/// host lays out CSS generated content in `generated` (#891): the model's
/// bytes with every generated stretch before them added. A stretch that starts
/// exactly there is passed when it is a `::before`'s, which belongs to the
/// content after it, and not when it is an `::after`'s, which belongs to the
/// content before it — so a caret at the start of a paragraph with a
/// `p::before` is drawn after that, and one at a link's end before the link's
/// `::after`. (Which side of an element's own generated text a caret at its
/// edge is on is the marks' call: [`RinchDomEditorView::mark_edges_beside`]
/// asks the host's edge carets, which count it.)
pub(super) fn host_flat_byte(generated: &[GeneratedFlatRange], model: usize) -> usize {
    let mut host = model;
    for g in generated {
        if g.start < host || (g.start == host && !g.after) {
            host += g.end - g.start;
        } else {
            break;
        }
    }
    host
}

/// The inverse of [`host_flat_byte`]: the model's flat byte for the host's
/// `host` — less every generated stretch before it; a byte inside one is the
/// byte where it starts, the position its text stands at in the model.
pub(super) fn model_flat_byte(generated: &[GeneratedFlatRange], host: usize) -> usize {
    let mut skipped = 0;
    for g in generated {
        if g.start >= host {
            break;
        }
        skipped += g.end.min(host) - g.start;
    }
    host - skipped
}

/// The flat bytes an inline leaf occupies in the host's offsets: the host's
/// line-break bytes for one rendered as `<br>`, zero for any other (an `<img>`
/// has no text).
pub(super) fn leaf_flat_bytes(leaf: &Node, flat: FlatWidths) -> usize {
    if flat.line_break > 0 && node_dom_tag(leaf) == "br" {
        flat.line_break
    } else {
        0
    }
}

/// The flat UTF-8 byte offset, within a textblock's concatenated inline text,
/// corresponding to the model **char** offset `char_off` — the A15 char→byte half
/// of the caret map. Walks the inline runs accumulating char and byte counts.
///
/// An inline leaf is one model char. Its flat-byte width is [`leaf_flat_bytes`]:
/// the host's line-break bytes for a hard break (`<br>`), which is what the host
/// gives it ([`DomLayout::line_break_flat_bytes`](rinch_core::dom::DomLayout::line_break_flat_bytes)), and zero for anything else
/// (an image is an inline box with no text). A zero-byte leaf shares its byte
/// with the position beside it, so a byte offset cannot say which side of it it
/// means: the caret beside one is drawn from its box instead
/// ([`RinchDomEditorView::inline_box_beside`], #1104). A tab in the text is the
/// host's tab bytes ([`DomLayout::tab_flat_bytes`](rinch_core::dom::DomLayout::tab_flat_bytes)) rather than its one UTF-8
/// byte (#1109), and a char the host substitutes its bytes for that
/// ([`DomLayout::substituted_char_flat_bytes`](rinch_core::dom::DomLayout::substituted_char_flat_bytes), #1181).
pub(super) fn textblock_flat_byte(block: &Node, char_off: usize, flat: FlatWidths) -> usize {
    let mut chars_seen = 0usize;
    let mut bytes = 0usize;
    for i in 0..block.child_count() {
        let child = block.child(i);
        if let Some(text) = child.text() {
            let run_chars = text.chars().count();
            if chars_seen + run_chars >= char_off {
                let into = char_off - chars_seen;
                let byte_in_run: usize =
                    text.chars().take(into).map(|ch| flat.char_bytes(ch)).sum();
                return bytes + byte_in_run;
            }
            chars_seen += run_chars;
            bytes += flat.text_bytes(text);
        } else {
            if chars_seen >= char_off {
                return bytes;
            }
            chars_seen += 1; // leaf occupies one model char
            bytes += leaf_flat_bytes(child, flat);
        }
    }
    bytes
}

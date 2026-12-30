//! The ranges and spans an inline formatting context records over its flat
//! text: which node each byte came from ([`IfcTextRange`]), backgrounds,
//! spelling marks, decorations, `vertical-align` and relative-position spans,
//! the `text-overflow: ellipsis` cut, and out-of-flow marks.

use peniko::Brush;

use super::RawNodeId;

/// Maps a range of bytes in the IFC flat text to a specific DOM node.
///
/// Built during `walk_inline_children()` so that IFC byte offsets can be
/// converted to/from `(node_id, offset_within_node)` pairs.
#[derive(Debug, Clone)]
pub struct IfcTextRange {
    /// Byte range start (inclusive) in the IFC `text_content`.
    pub flat_start: usize,
    /// Byte range end (exclusive) in the IFC `text_content`.
    pub flat_end: usize,
    /// DOM node ID: text node for text, `<br>` element for `<br>`.
    pub node_id: RawNodeId,
    /// Byte offset within the text node (0 for most; nonzero when a node
    /// is split across multiple style spans).
    pub node_offset: usize,
    /// True for `<br>` entries (which map to `"\n"` in the flat text).
    pub is_br: bool,
    /// Length of the DOM text content (after `text-transform`, before white
    /// space was collapsed or a tab expanded).
    pub dom_text_len: usize,
    /// Where this node's laid-out text stops being its DOM text byte for byte
    /// (#1180): each `(flat, dom)` pair, local to the range, starts a stretch
    /// in which both advance together. It is pushed where a collapsed run or
    /// an expanded tab leaves the two out of step, so it is empty for text
    /// pushed as is. Implicitly the stretches start at `(0, 0)` and end at
    /// `(flat_end - flat_start, dom_text_len)`; a position inside something
    /// removed or expanded maps to the end of it. Read it through
    /// [`Self::dom_for_flat`] and [`Self::flat_for_dom`].
    pub offset_map: Vec<(usize, usize)>,
    /// The colour this range's glyphs were shaped in — what
    /// `crate::ifc::text_color` answered for the text node when the layout
    /// was built. Paint asks again and draws in the answer it gets then, so
    /// a colour written with no re-shape (a transition or animation frame)
    /// is on screen without one (#679). Unused for a `<br>`.
    pub color: peniko::Color,
    /// The content area of the text's **primary** font, `(ascent, descent)`
    /// in px, each rounded ([`crate::computed_style::ComputedStyle::
    /// content_area_px`]): the font of the element the text is in (a `<br>`'s
    /// own), whatever face a glyph of it was drawn from. A selection's
    /// highlight reaches it above and below its baseline where it stands out
    /// of its line box (#3790). `None` where no font's metrics were read.
    /// Read when the layout was built: a font that changes it re-shapes.
    pub content_area: Option<(f32, f32)>,
}

impl IfcTextRange {
    /// The stretch starts, `(0, 0)` first unless the map starts at flat 0.
    fn stretches(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let implicit = match self.offset_map.first() {
            Some(&(0, _)) => None,
            _ => Some((0, 0)),
        };
        implicit.into_iter().chain(self.offset_map.iter().copied())
    }

    /// The DOM byte (local to the node, `node_offset` not added) that the
    /// range-local flat byte `flat` lays out.
    pub fn dom_for_flat(&self, flat: usize) -> usize {
        if self.offset_map.is_empty() && self.flat_end - self.flat_start == self.dom_text_len {
            return flat;
        }
        let end = (self.flat_end - self.flat_start, self.dom_text_len);
        let mut out = 0;
        let mut stretches = self.stretches().peekable();
        while let Some((f, d)) = stretches.next() {
            if f > flat {
                break;
            }
            let next = stretches.peek().copied().unwrap_or(end);
            out = (d + (flat - f)).min(next.1);
        }
        out
    }

    /// The range-local flat byte for the DOM byte `dom` (local to the node).
    pub fn flat_for_dom(&self, dom: usize) -> usize {
        let flat_len = self.flat_end - self.flat_start;
        if self.offset_map.is_empty() && flat_len == self.dom_text_len {
            return dom.min(flat_len);
        }
        let end = (flat_len, self.dom_text_len);
        let mut out = 0;
        let mut stretches = self.stretches().peekable();
        while let Some((f, d)) = stretches.next() {
            if d > dom {
                break;
            }
            let next = stretches.peek().copied().unwrap_or(end);
            out = (f + (dom - d)).min(next.0);
        }
        out
    }
}

/// A background span for inline elements within an IFC.
///
/// Records the byte range in the flat IFC text that has a background color,
/// along with padding values for visual extension of the background rect.
pub struct InlineBackgroundSpan {
    /// The inline element whose background this is. Paint reads its
    /// `visibility` at draw time, so hiding the element needs no re-layout
    /// (#829).
    pub owner: RawNodeId,
    /// Byte range start in the IFC `text_content`.
    pub start: usize,
    /// Byte range end (exclusive) in the IFC `text_content`.
    pub end: usize,
    /// Background color.
    pub color: peniko::Color,
    /// Padding left in pixels.
    pub padding_left: f32,
    /// Padding right in pixels.
    pub padding_right: f32,
    /// Padding top in pixels.
    pub padding_top: f32,
    /// Padding bottom in pixels.
    pub padding_bottom: f32,
    /// Border radius (top-left) in pixels.
    pub border_radius: f32,
}

/// The misspelled words of a text control's value (#2862): byte ranges of
/// `text`, the value they were found in. Paint draws them only while the
/// control still shows exactly `text`, so a value the app rewrote never shows
/// a squiggle under the wrong letters before the checker catches up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpellingMarks {
    /// The value the ranges are of.
    pub text: String,
    /// The misspelled words, sorted byte ranges of `text`.
    pub ranges: Vec<std::ops::Range<usize>>,
    /// Show them on a single-line `<input>` that does not have the keyboard
    /// too. `false` is Chrome's behaviour (hidden until it is focused again);
    /// a `<textarea>` always shows them.
    pub show_when_blurred: bool,
}

/// A **wavy underline** span within an IFC — the spellcheck squiggle.
///
/// Every other `text-decoration` is a straight line Parley already strokes from
/// the run metrics (`paint::text::paint_text::render_text`). A wave is not expressible as a
/// Parley style, so `text-decoration-style: wavy` is recorded here instead, as a
/// byte range over the flat IFC text, and painted as a zigzag path — the same
/// shape [`InlineBackgroundSpan`] takes, and for the same reason.
pub struct InlineDecorationSpan {
    /// The element whose underline this is. Paint reads the colour from its
    /// current style, as it reads a glyph's (#679).
    pub owner: RawNodeId,
    /// Byte range start in the IFC `text_content`.
    pub start: usize,
    /// Byte range end (exclusive) in the IFC `text_content`.
    pub end: usize,
    /// The line's colour, already resolved: `text-decoration-color` when the
    /// element set one, otherwise the element's own `color` (CSS `currentcolor`)
    /// — as of the build, and drawn only if `owner` is gone by paint.
    pub color: peniko::Color,
}

/// A `vertical-align: sub|super|<length>|<percentage>` span within an IFC
/// (#724).
///
/// Parley places the glyphs and grows the line for it (#1357: the span's
/// parley `VerticalAlign`, `ifc::span_vertical_align`); this records, as a byte
/// range over the flat IFC text, where it put them: `shift_px` is the offset of
/// the element's baseline from its line's, in *layout* pixels (positive = down,
/// rinch's Y-down convention — see `ifc::vertical_align_shift_px`'s doc for the
/// sign and the calibration), the shifts of the elements around it added up
/// and rounded as parley does (`ifc::composed_vertical_align_shift`). What is
/// measured from the line box rather than the glyphs reads it: the caret, the
/// glyph bounds, the element's background and border.
#[derive(Debug, Clone, Copy)]
pub struct InlineVerticalAlignSpan {
    /// The element whose `vertical-align` this is. Its background and border
    /// move with its text (`InlineLayout::element_shift`, #1817).
    pub owner: RawNodeId,
    /// Byte range start in the IFC `text_content`.
    pub start: usize,
    /// Byte range end (exclusive) in the IFC `text_content`.
    pub end: usize,
    /// The shift to apply to every glyph in this range, in unscaled layout
    /// pixels. Positive moves the glyph down (`sub`, a negative `<length>`),
    /// negative moves it up (`super`, a positive `<length>`/`<percentage>`).
    /// Unused when [`Self::from_layout`].
    pub shift_px: f32,
    /// Whether the shift is read from the layout (`InlineLayout::layout_baseline_shift`)
    /// rather than [`Self::shift_px`]: the element, or one around it, has a
    /// `vertical-align` parley places by font metrics or by the line
    /// (`top`/`middle`/`bottom`/`text-top`/`text-bottom`, #1357), so where its
    /// baseline goes depends on the line it lands on.
    pub from_layout: bool,
}

/// A `position: relative` **inline** element within an IFC (#1425, #2346).
///
/// Such an element has no box of its own: its text is part of the root's
/// lines and its atomic inlines are placed by them. CSS 2.1 §9.4.3 moves
/// everything it holds by its offset after the line is laid out, so like
/// [`InlineVerticalAlignSpan`] this is a post-layout move, recorded as a byte
/// range over the flat IFC text and applied by the painter, the text-position
/// queries and the selection rectangles; its atomic inlines are moved where
/// their boxes are written (`write_inline_positions`), so layout, hit testing
/// and the painted box follow them; a box it is the containing block of hangs
/// from its moved fragments (`out_of_flow`).
///
/// An **atomic inline** that is itself `position: relative` (#3956) is recorded
/// here too, over the empty range where it stands: it moves no text, and
/// `InlineLayout::inline_box_relative_offset` adds its offset to those around
/// it.
///
/// Unlike `vertical-align`, offsets **compose**: a relative span inside
/// another moves by both (`InlineLayout::relative_offset_at` sums every span
/// covering a byte).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InlineRelativeSpan {
    /// The relatively positioned inline element, or atomic inline.
    pub owner: RawNodeId,
    /// Byte range start in the IFC `text_content`.
    pub start: usize,
    /// Byte range end (exclusive) in the IFC `text_content`; equal to `start`
    /// for an element with no text (one holding only atomic inlines), which
    /// still moves them, and for an atomic inline.
    pub end: usize,
    /// The resolved horizontal offset in layout px, positive to the right:
    /// `left`, else the negated `right` (CSS 2.1 §9.4.3; `left` wins over an
    /// over-constrained `right` in a left-to-right block).
    pub dx: f32,
    /// The resolved vertical offset in layout px, positive down: `top`, else
    /// the negated `bottom`.
    pub dy: f32,
}

/// Where `text-overflow: ellipsis` cuts an IFC root's lines (#1100): what
/// paint hides on each line whose content overflows the box, and where it
/// draws the "…".
///
/// The cut is made at paint time over the lines as they were laid out, as
/// Chrome makes it: every grapheme (a ligature with every cluster its glyph
/// covers) and atomic inline that passes the point where the "…" still fits
/// at the line's end edge — the side the line leaves the box by — is hidden
/// whole, decorations and shadows with it, and the "…" is drawn right after
/// what is kept, in the block container's font and colour, undecorated.
/// Inline backgrounds and borders are not cut: an inline element keeps its
/// extent and the root's clip cuts it at the root's padding edge, as Chrome
/// 155 draws a pill the cut falls in. Text offsets, hit testing and caret
/// mapping read the lines, so they are unaffected by the cut.
#[derive(Clone)]
pub struct EllipsisCut {
    /// The layout byte ranges hidden, sorted and disjoint.
    pub hidden: Vec<std::ops::Range<usize>>,
    /// The atomic inlines hidden, whose box does not fit before the "…".
    pub hidden_boxes: Vec<RawNodeId>,
    /// One per cut line, in line order.
    pub marks: Vec<EllipsisMark>,
    /// The "…" shaped in the root's style, at the layout's origin.
    pub glyph: parley::layout::Layout<Brush>,
}

/// Where one cut line draws its "…": the top-left of
/// [`EllipsisCut::glyph`], in the lines' own coordinates, placed so the
/// "…"'s baseline is the line's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EllipsisMark {
    /// The line's index in the layout.
    pub line: usize,
    /// The left edge of the "…".
    pub x: f32,
    /// The top of the "…"'s layout.
    pub y: f32,
    /// When the "…" is at the line's right: the x past which everything on
    /// the line is hidden, so paint need not walk what lies past it.
    pub hidden_past: Option<f32>,
}

/// An out-of-flow box (`position: absolute` or `fixed`) met in an inline
/// formatting context's content, and where its box would have been had it
/// stayed in the flow — its **static position** (CSS 2.1 §10.3.7, §10.6.4).
/// The box takes no room in the lines; this only remembers its place.
///
/// Positions are in the lines' own coordinates (the root's content box), and
/// both answers are kept because which one applies is the box's own style
/// (`ComputedStyle::inline_level_before_blockify`), which can change with no
/// rebuild of these lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OutOfFlowMark {
    /// The out-of-flow box.
    pub id: RawNodeId,
    /// The flat-text byte the box sits at: everything before it was pushed
    /// before the box was met.
    pub flat: usize,
    /// The last atomic inline pushed before the box and the flat byte it was
    /// pushed at. It is the content right before the box when the two bytes
    /// are the same (an inline box takes no byte of the text).
    pub after_box: Option<(RawNodeId, usize)>,
    /// For a box that was inline-level: where the content before it ends on
    /// its line, and that line's top (Chrome 153: the line box's top,
    /// whatever makes the line tall).
    pub inline: (f32, f32),
    /// For a block-level box: below the line holding the content before it,
    /// or the first line's top when nothing precedes it. Its x is the content
    /// box's left edge whatever the `text-align`, moved only by the relative
    /// inline elements around the box (`block_x`, #1425).
    pub block_y: f32,
    /// The horizontal move of a block-level box's static position: the
    /// offset of the relative inline elements around it (#1425), else 0.
    pub block_x: f32,
}

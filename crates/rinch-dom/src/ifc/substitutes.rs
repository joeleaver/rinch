//! White-space collapsing modes and the substitutes preserved white space is laid out as (tabs,
//! `<wbr>`, the offset map).

#[cfg(doc)]
use super::IfcText;

/// Start a new stretch of a DOM↔flat `offset_map` at `(flat, dom)` when the
/// two have fallen out of step there ([`crate::node::IfcTextRange::offset_map`]).
pub(super) fn offset_map_note(map: &mut Vec<(usize, usize)>, flat: usize, dom: usize) {
    let (f, d) = map.last().copied().unwrap_or((0, 0));
    if d.wrapping_sub(f) != dom.wrapping_sub(flat) {
        map.push((flat, dom));
    }
}

/// What parley is handed for a character it would lay out differently from
/// Chrome 153 (#1181), or `None` for one it gets right. `preserved`: the
/// text's white space is preserved (`pre`, `pre-wrap`).
///
/// - U+2028 LINE SEPARATOR and U+2029 PARAGRAPH SEPARATOR: parley reads
///   either as a forced break (`Whitespace::Newline`, and line-break class BK
///   in the analysis). Chrome draws a space-wide character under every
///   `white-space` that is never collapsed, never trimmed or hung at a
///   line's edge, and has a break opportunity after it. That is an NBSP (a
///   space's advance, no break before it, kept at a line's end by
///   [`InlineLayout::measured_width`]) followed by a ZERO WIDTH SPACE (the
///   break opportunity after it).
/// - U+0085 NEXT LINE: parley draws a glyph; Chrome draws nothing, with a
///   break opportunity — a ZERO WIDTH SPACE.
/// - U+000C FORM FEED under preserved white space: zero-width in Chrome, with
///   no break opportunity and no `letter-spacing` (`x\fx` at 10px spacing is
///   37.47px, as `xx`) — so it is removed. Where white space collapses
///   Chrome draws it as a character, which parley does too (13.8px in
///   Chrome against parley's 10.3px for the bundled Inter: the glyph differs).
///
/// Preserved text takes [`PRESERVED_SUBSTITUTES`], which is also what the
/// rich-text editor's caret map is told
/// ([`DomLayout::substituted_char_flat_bytes`]), so the two count the same
/// flat bytes for each.
///
/// [`InlineLayout::measured_width`]: crate::node::InlineLayout::measured_width
/// [`DomLayout::substituted_char_flat_bytes`]: rinch_core::dom::DomLayout::substituted_char_flat_bytes
pub(super) fn laid_out_as(c: char, preserved: bool) -> Option<&'static str> {
    if !preserved && c == '\u{c}' {
        return None;
    }
    PRESERVED_SUBSTITUTES
        .iter()
        .find(|&&(k, _)| k == c)
        .map(|&(_, sub)| sub)
}

/// What a `<wbr>` element is laid out as ([`IfcText::push_wbr`]): Chrome 156
/// breaks `aaaa<wbr>bbbb` in a narrow box, where nothing else in the text
/// allows it, and draws nothing there.
pub(crate) const WBR_TEXT: &str = "\u{200b}";

/// What [`laid_out_as`] hands parley for each character in preserved text.
pub(crate) const PRESERVED_SUBSTITUTES: [(char, &str); 4] = [
    ('\u{2028}', "\u{a0}\u{200b}"),
    ('\u{2029}', "\u{a0}\u{200b}"),
    ('\u{85}', "\u{200b}"),
    ('\u{c}', ""),
];

/// The flat bytes each of [`PRESERVED_SUBSTITUTES`] occupies.
pub(crate) const PRESERVED_SUBSTITUTE_FLAT_BYTES: [(char, usize); 4] = {
    let mut out = [('\0', 0); 4];
    let mut i = 0;
    while i < PRESERVED_SUBSTITUTES.len() {
        out[i] = (PRESERVED_SUBSTITUTES[i].0, PRESERVED_SUBSTITUTES[i].1.len());
        i += 1;
    }
    out
};

/// Whether preserved text may hold a tab or a character [`laid_out_as`]
/// substitutes: a vectorisable scan for their UTF-8 lead bytes (`\t`, `\f`,
/// `0xC2` for U+0085, `0xE2` for U+2028/U+2029), so ordinary text is pushed
/// as is at about memchr's cost. A hit is checked char by char.
pub(super) fn may_rewrite_preserved(raw: &str) -> bool {
    raw.as_bytes().chunks(32).any(|chunk| {
        chunk
            .iter()
            .fold(false, |a, &b| a | matches!(b, b'\t' | 0x0C | 0xC2 | 0xE2))
    }) && raw.contains(|c| c == '\t' || laid_out_as(c, true).is_some())
}

/// Push `sub`, what [`laid_out_as`] lays one DOM character out as, onto
/// `out`, the character's DOM text ending at `dom_end`. The map's stretch
/// already starts at the first character; a position after it, inside the
/// substitute, maps to the DOM character's end — never into its UTF-8 bytes.
pub(super) fn push_substitute(
    out: &mut String,
    map: &mut Vec<(usize, usize)>,
    sub: &str,
    dom_end: usize,
) {
    for (k, ch) in sub.char_indices() {
        if k > 0 {
            offset_map_note(map, out.len(), dom_end);
        }
        out.push(ch);
    }
}

/// How a text node's white space is processed: CSS Text 3
/// `white-space-collapse`, read from the text's own element (#1192).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpaceCollapse {
    /// `normal`, `nowrap`: spaces, tabs and segment breaks collapse.
    Collapse,
    /// `pre-line`: spaces and tabs collapse, a segment break is a forced
    /// break and removes the collapsible spaces on both sides of it.
    PreserveBreaks,
    /// `pre`, `pre-wrap`, `break-spaces`: everything is kept.
    Preserve,
}

impl SpaceCollapse {
    pub(crate) fn of(white_space: crate::computed_style::WhiteSpaceValue) -> Self {
        use crate::computed_style::WhiteSpaceValue;
        match white_space {
            WhiteSpaceValue::Normal | WhiteSpaceValue::NoWrap => Self::Collapse,
            WhiteSpaceValue::PreLine => Self::PreserveBreaks,
            WhiteSpaceValue::Pre | WhiteSpaceValue::PreWrap | WhiteSpaceValue::BreakSpaces => {
                Self::Preserve
            }
        }
    }
}

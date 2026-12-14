//! Shaping a text leaf (`shape_text_leaf`, `LeafText`, `LeafShape`) and the line checks on its
//! layout.

use super::*;

/// A text **leaf**'s text — a flex or grid item's own text, measured through
/// `NodeContext::Text` rather than an IFC — as parley lays it out (#1279,
/// #1672): its white space processed by its element's `white-space` exactly
/// as an IFC processes a text node's ([`IfcText::push_text_node`]: collapsed
/// for `normal`/`nowrap`, spaces collapsed and newlines kept for `pre-line`,
/// a held space at the end removed, U+2028/U+2029/U+0085 substituted). A
/// preserved tab stays a tab: a leaf's tabs are not set to their stops
/// (#1585).
///
/// Offsets into a leaf's layout are offsets into this text, as an IFC
/// root's are into its flat text.
pub(crate) struct LeafText<'a> {
    pub text: std::borrow::Cow<'a, str>,
    /// Its spaces are preserved: only then can they hang or end a line as
    /// content ([`break_lines_hanging_spaces`],
    /// [`crate::node::measured_width_of`]).
    pub preserved: bool,
    /// The `pre` and `break-spaces` text, whose spaces do not hang.
    pub unhung: UnhungSpaces,
}

impl<'a> LeafText<'a> {
    pub(crate) fn of(raw: &'a str, white_space: crate::computed_style::WhiteSpaceValue) -> Self {
        use crate::computed_style::WhiteSpaceValue;
        let mut ifc = IfcText::new(false);
        ifc.push_text_node(
            std::borrow::Cow::Borrowed(raw),
            SpaceCollapse::of(white_space),
        );
        ifc.finish();
        let preserved = ifc.preserved();
        let tabs = ifc.tab_offsets();
        let mut text = ifc.into_text();
        if !tabs.is_empty() {
            let t = text.to_mut();
            for at in tabs {
                t.replace_range(at..at + 1, "\t");
            }
        }
        let mut unhung = UnhungSpaces::default();
        if !text.is_empty() {
            match white_space {
                WhiteSpaceValue::Pre => unhung.pre.push(0..text.len()),
                WhiteSpaceValue::BreakSpaces => unhung.breaking.push(0..text.len()),
                _ => {}
            }
        }
        Self {
            text,
            preserved,
            unhung,
        }
    }
}

/// A text leaf shaped and broken at `wrap_width`, and the size its measure
/// reports ([`crate::node::measured_width_of`]). The one place a leaf's
/// layout is built: the root compute's measure and an atomic inline's
/// (`measure_inline_blocks`) both call it.
///
/// `percent_basis` is what a percentage `text-indent` is of (#2628): the
/// item's width when it is known, else 0 (cyclic, as in Chrome 157).
pub(crate) fn shape_text_leaf(
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    text: &crate::node::TextMeasure,
    wrap_width: Option<f32>,
    percent_basis: f32,
) -> LeafShape {
    let leaf = LeafText::of(text.content, text.white_space);
    let font_family = crate::fonts::parley_text_family(font_cx, text.font_family, &leaf.text);
    let mut builder = layout_cx.ranged_builder(font_cx, &leaf.text, 1.0, true);
    // The parent's direction (#2940): parley's default, `Auto`, gives each
    // paragraph its own.
    builder.set_base_direction(text.base_direction);
    builder.set_line_break_override(Some(CHROME_LINE_BREAKS));
    use parley::style::StyleProperty as P;
    builder.push_default(P::FontSize(text.font_size));
    if (text.font_weight - 400.0).abs() > 1.0 {
        builder.push_default(P::FontWeight(parley::style::FontWeight::new(
            text.font_weight,
        )));
    }
    if let Some(lh) = text.line_height.to_parley() {
        builder.push_default(P::LineHeight(lh));
    }
    font_family.push_to(&mut builder);
    // So the cached layout can be rendered with a colour (paint draws a leaf
    // in its parent's current one, #904).
    builder.push_default(P::Brush(Brush::Solid(text.color)));
    // Emergency line breaking.
    builder.push_default(P::OverflowWrap(text.overflow_wrap.to_parley()));
    builder.push_default(P::WordBreak(text.word_break.to_parley()));
    builder.push_default(P::LineBreak(text.line_break.to_parley()));
    builder.push_default(P::Hyphens(hyphens_to_parley(text.hyphens_none)));
    // letter-/word-spacing (#698). The builder's scale is 1.0, so these are
    // CSS pixels either way.
    builder.push_default(P::LetterSpacing(text.letter_spacing));
    builder.push_default(P::WordSpacing(text.word_spacing));
    // OpenType features and variations (#3305).
    text.font_settings.push_to(&mut builder);
    builder.push_default(P::WhiteSpaceCollapse(white_space_hanging(text.white_space)));
    let mut layout = builder.build(&leaf.text);
    // A flex or grid container's own text is an anonymous item, whose first
    // line the container's `text-indent` indents (#2628).
    if !text.text_indent.is_zero() {
        layout.set_text_indent(
            text.text_indent.resolve(percent_basis),
            text.text_indent.options(),
        );
    }
    let hang = break_lines_hanging_spaces(
        &mut layout,
        &leaf.text,
        wrap_width,
        leaf.preserved,
        &leaf.unhung,
        None,
        // A text leaf is a flex or grid item, never beside a float.
        None,
        None,
    )
    .hang;
    // A flex or grid container's text that is all white space is not
    // rendered, whatever its `white-space` (css-flexbox-1 §4, css-grid-1
    // §6): Chrome 155 lays `"   "` out as nothing under `pre-wrap` too. Here
    // it measures 0x0 with no baseline, but is still an item (#1760).
    let blank = text
        .content
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'));
    let (width, height) = if blank {
        (0.0, 0.0)
    } else {
        let width = crate::node::measured_width_of(
            &layout,
            &leaf.text,
            leaf.preserved,
            wrap_width.unwrap_or(f32::INFINITY),
            &leaf.unhung.breaking,
        );
        // A word `break-word` split is still as wide as its min-content
        // contribution: the whole word (#2363).
        let width = width.max(crate::node::unbroken_min_content(&layout));
        (width, layout.height())
    };
    LeafShape {
        layout,
        hang,
        width,
        height,
        blank,
    }
}

/// What [`shape_text_leaf`] answers.
pub(crate) struct LeafShape {
    pub layout: parley::Layout<Brush>,
    pub hang: HangStats,
    /// The width the measure reports.
    pub width: f32,
    /// The height the measure reports.
    pub height: f32,
    /// All white space: measured 0x0, and reports no first baseline, so it
    /// moves no baseline-aligned item. It is still an item (a `gap` is laid
    /// out beside it), where Chrome makes none (#1760).
    pub blank: bool,
}

impl LeafShape {
    /// Its first line's baseline, from the content-box top; `None` when blank.
    pub(crate) fn first_baseline(&self) -> Option<f32> {
        if self.blank {
            None
        } else {
            first_line_baseline(&self.layout)
        }
    }
}

/// The line count to keep when `layout` ends in the empty line parley commits
/// after a forced break that ends the text, where CSS has no line box (#1172).
///
/// (Parley 0.11.1 also left an empty line after an inline box too wide for any
/// line that ended the paragraph, committing the box's line on the spot by an
/// emergency break (#1050). The fork ends such a line only at the next item
/// that starts the next one (rinch #2944), so nothing follows the last box.)
///
/// A `<br>` is pushed to parley as `"\n"`, and parley always lays out one more
/// line after a text-final newline, with an empty text run in it (its "copy
/// metrics from previous line" hack), so its height is counted. A line box
/// after the last forced break exists in CSS only
/// when something comes after the break: `<div>a<br></div>` and `<pre>a\n</pre>`
/// are one line in Chrome 153 (rinch made two), `<div><br></div>` one,
/// `<div>a<br><br></div>` two. What "something" is has been settled before
/// parley sees the text: a collapsed space, an empty element and an
/// out-of-flow box put nothing into it ([`IfcText`]), while a preserved space,
/// an NBSP, and any in-flow atomic inline (even a 0x0 one) do.
///
/// It is that line exactly: the last line, ended by the end of the text
/// (`BreakReason::None`), right after a forced break (`BreakReason::Explicit`),
/// with no text and no box. A line of real content — even a single space — has
/// text and is kept.
///
/// **This is not a `<textarea>`'s rule**, whose value ending in `"\n"` does
/// show an empty last line in Chrome (where its caret goes). A textarea is laid
/// out by the form-control text path, not by an IFC, and keeps it. Nor is it
/// the rich-text editor's, which needs the line for a caret after a trailing
/// hard break and renders a second `<br>` for it, as ProseMirror does.
pub(super) fn phantom_last_line(layout: &parley::Layout<Brush>) -> Option<usize> {
    use parley::PositionedLayoutItem;
    use parley::layout::BreakReason;
    let n = layout.len();
    if n < 2 {
        return None;
    }
    let last = layout.get(n - 1)?;
    let prev = layout.get(n - 2)?;
    if last.break_reason() != BreakReason::None {
        return None;
    }
    let phantom = prev.break_reason() == BreakReason::Explicit
        && last.text_range().is_empty()
        && !last
            .items()
            .any(|item| matches!(item, PositionedLayoutItem::InlineBox(_)));
    phantom.then_some(n - 1)
}

/// Whether `layout`'s lines are the lines its content has at any wider width
/// (#2540): no line ended at a soft wrap (`Regular` or `Emergency`), so each
/// one either fitted or had no opportunity to break, and neither changes with
/// more room, and no atomic inline is lined up in them, whose size can
/// depend on the width the lines are broken at
/// ([`AtomicContributions::size`]). A single line of text, or lines every one
/// of which a `<br>` or a preserved newline ends. The shrink-to-fit re-break
/// of a box wider than its room (`layout_engine`'s IFC measure, #2425) is
/// then the same lines and is not built.
pub(crate) fn lines_hold_when_wider(layout: &parley::Layout<Brush>) -> bool {
    use parley::layout::BreakReason;
    layout.inline_boxes().next().is_none()
        && layout.lines().all(|line| {
            matches!(
                line.break_reason(),
                BreakReason::None | BreakReason::Explicit
            )
        })
}

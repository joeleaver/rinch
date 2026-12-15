//! Inline text style: comparing inline styles, struts, text-wrap modes, and the Parley style
//! properties of an inline.

use super::*;

impl RinchDocument {
    /// Whether two computed styles agree on every property
    /// [`Self::inline_style_props`] reads.
    ///
    /// Inheritance means a child that declares none of them agrees with its
    /// parent on all of them, so this answers "did this element change the text
    /// style at all" — and a span that changes nothing need not be built or
    /// pushed. That matters because rsx emits a `display: contents` wrapper for
    /// every `if` / `match` / `for` and every reactive component, and virtually
    /// none of them declares anything: measured on 1000 undeclared wrappers,
    /// pushing a span for each cost **+8%** of the whole layout pass, and
    /// **+21%** with them nested three deep. With this test the same shapes are
    /// back at parity.
    ///
    /// Hand-written rather than `PartialEq`, because
    /// [`crate::computed_style::values::LineHeightValue`] does not derive it
    /// and giving an f32-carrying enum a derived equality is a worse trade than
    /// spelling out the ten fields that matter here. **If
    /// `inline_style_props` gains a property, it must gain one here too** —
    /// they are one list, and a field present there and missing here is a
    /// declaration that silently stops applying. Seven of the ten have a
    /// fixture in `contents_wrapper_inherited_style_tests` that dies when their
    /// line is deleted, `text_underline_offset` is covered elsewhere as below,
    /// and the `letter_spacing`/`word_spacing` pair added by #698 is
    /// `a_wrappers_letter_and_word_spacing_reach_its_text` in that same file —
    /// which covers **each clause separately**, over content the property under
    /// test can actually move.
    ///
    /// That last one is worth a paragraph, because two obvious fixtures do
    /// **not** cover it. This predicate gates only a boxless wrapper and the
    /// split-inline bridge; a real `display: inline` span pushes its properties
    /// unconditionally, so a span-scoped spacing test exercises
    /// `inline_style_props` and never reaches here. Measured: a mutant deleting
    /// both clauses survived the whole `rinch-dom` suite, #698's own fixtures
    /// included, until a `display: contents` fixture was written for it. And it
    /// had to measure the **line width** — spacing moves the same glyphs apart,
    /// so this file's ink and colour oracles cannot see it.
    ///
    /// Then the same trap a second time, one level down: with a single
    /// `letter-spacing` row the *word* clause was still unwitnessed across all
    /// 78 test binaries, because deleting it changes nothing in text that
    /// declares only the other property. Adjacent clauses invite a mutant that
    /// deletes both and dies on either; each needs content of its own.
    ///
    /// **`text_underline_offset` is inert but not untested** (#580). No CSS can
    /// make it `Some` — the property is gecko-only in this Stylo build, so the
    /// declaration is discarded before `ComputedStyle::from_stylo` runs, and
    /// that one line is the only place CSS could reach the field. It writes
    /// `None` unconditionally. (The field has two other writers and neither is a
    /// CSS path: `Default` holds `None`, and
    /// [`crate::computed_style::ComputedStyle::for_anonymous_box`] copies
    /// `parent.text_underline_offset` — the property inherits, so an anonymous
    /// box gets whatever its parent had, which today is `None` because the root
    /// had `None`.) So in production this comparison is always `None == None`,
    /// and the `if let Some(..)` arm in [`Self::inline_style_props`] never fires.
    ///
    /// That made a mutant deleting either one look equivalent by construction,
    /// which it is not: `crates/rinch-dom/tests/it/text_and_fonts/underline_offset_tests.rs` sets
    /// the field directly and kills all three — this clause, that arm, and the
    /// `root_text_style` assignment in [`Self::build_inline_layout`]. The
    /// clause's own witness is
    /// `a_contents_wrapper_is_not_skipped_when_only_its_offset_differs`, where
    /// the wrapper's offset is the only thing that differs from its parent's
    /// style, so dropping this line skips the wrapper and loses it.
    ///
    /// Kept for the one-list rule: whoever plumbs the property through gets the
    /// skip predicate already correct rather than discovering a year later that
    /// their declaration is dropped. The sign is already correct too — both
    /// consumers negate, because the field is CSS-signed and parley's offset is
    /// baseline-up. See the field's own doc.
    pub(super) fn same_inline_text_style(
        a: &crate::computed_style::ComputedStyle,
        b: &crate::computed_style::ComputedStyle,
    ) -> bool {
        Self::same_inline_text_style_but_wrap(a, b)
            && Self::text_wrap_mode(a) == Self::text_wrap_mode(b)
            && a.word_break == b.word_break
            && a.line_break == b.line_break
            && a.hyphens_none == b.hyphens_none
            && a.overflow_wrap == b.overflow_wrap
    }

    /// [`Self::same_inline_text_style`] less the wrap mode: every property
    /// that decides how a span's glyphs look.
    fn same_inline_text_style_but_wrap(
        a: &crate::computed_style::ComputedStyle,
        b: &crate::computed_style::ComputedStyle,
    ) -> bool {
        use crate::computed_style::values::LineHeightValue;
        let same_line_height = match (a.line_height, b.line_height) {
            (LineHeightValue::Normal, LineHeightValue::Normal) => true,
            (LineHeightValue::Absolute(x), LineHeightValue::Absolute(y)) => x == y,
            (LineHeightValue::Relative(x), LineHeightValue::Relative(y)) => x == y,
            _ => false,
        };
        a.font_size == b.font_size
            && a.font_weight == b.font_weight
            && a.font_family == b.font_family
            && a.font_style == b.font_style
            && a.color == b.color
            && a.text_decoration == b.text_decoration
            && a.text_underline_offset == b.text_underline_offset
            && same_line_height
            && a.letter_spacing == b.letter_spacing
            && a.word_spacing == b.word_spacing
            && a.font_settings == b.font_settings
    }

    /// `id`, or its nearest ancestor that is not `display: contents`: the
    /// element whose box an inline item of `id` sits in.
    /// Whether an inline element's strut (CSS 2.1 §10.8.1) is the one of
    /// `parent`, the box it sits in: the same font family at the same size
    /// and `line-height`, on the parent's baseline. An empty such element
    /// adds nothing to its line (#1463). Weight and style are not compared:
    /// a family's faces share their vertical metrics in practice, and an
    /// empty `<b>`/`<i>` is the common case this exists for.
    pub(super) fn same_strut(
        el: &crate::computed_style::ComputedStyle,
        parent: &crate::computed_style::ComputedStyle,
    ) -> bool {
        el.vertical_align == VerticalAlignValue::Baseline
            && el.font_size == parent.font_size
            && el.font_family == parent.font_family
            && el.line_height_px() == parent.line_height_px()
    }

    pub(super) fn box_ancestor(nodes: &crate::node_slab::NodeSlab, mut id: RawNodeId) -> RawNodeId {
        while nodes[id].computed_style.display
            == crate::computed_style::values::DisplayValue::Contents
            && let Some(up) = nodes[id].parent.filter(|&up| nodes.get_live(up).is_some())
        {
            id = up;
        }
        id
    }

    /// Whether an element's text may wrap: `nowrap` and `pre` forbid it
    /// (#1091). Pushed per inline element, so a `nowrap` span inside a
    /// wrapping root keeps its text on one line — and overflows that line,
    /// which is what draws its `text-overflow: ellipsis`. The IFC root's own
    /// mode is its root text style's (#1212), so a wrapping span inside a
    /// `nowrap`/`pre` root wraps while the root's own text does not.
    pub(super) fn text_wrap_mode(
        computed: &crate::computed_style::ComputedStyle,
    ) -> parley::style::TextWrapMode {
        use crate::computed_style::WhiteSpaceValue;
        match computed.white_space {
            WhiteSpaceValue::NoWrap | WhiteSpaceValue::Pre => parley::style::TextWrapMode::NoWrap,
            _ => parley::style::TextWrapMode::Wrap,
        }
    }

    /// The Parley style span an element contributes to the inline formatting
    /// context it flows into — the inherited text properties, scaled.
    ///
    /// Shared by the `display: inline` arm and the `display: contents` arm of
    /// [`Self::walk_inline_children`] (#574). A boxless element generates no
    /// box but is still in the inheritance chain, so the two arms owe their
    /// children the same properties; only the *box*-shaped work (the background
    /// span) is the inline element's alone.
    ///
    /// **Includes `font-family` (#677).** Without it a span inherited the IFC
    /// root's family whatever its own computed style said — `<code>`'s
    /// `font-family: monospace` inside a paragraph rendered in the paragraph's
    /// proportional face. Resolved through [`crate::fonts::parley_font_family`],
    /// the same generic/fallback resolution the root's own family goes through
    /// in [`Self::build_inline_layout`], so a generic such as `monospace` on a
    /// span is resolved identically to one on the root. One known gap stays
    /// open: an emoji-presentation cluster inside such a span is still shaped
    /// with the *root's* emoji family ([`Self::build_inline_layout`]'s
    /// `emoji_family`, computed once from `root_computed.font_family`), not the
    /// span's — out of scope for #677, which is about text glyphs, not emoji.
    ///
    /// **`parent_family` is the cheap skip (review of #1326).** `font-family`
    /// is an inherited CSS property, so an element that does not declare its
    /// own carries its parent's value already — `resolve_property`'s
    /// `FontFamily` resolution is the expensive half of this push (a cache
    /// lookup plus an owned `Cow` clone even on a hit), and calling it for
    /// every one of a document's spans whether or not the family actually
    /// changed cost 30-50% of wall time on an adversarial 3000-span document
    /// (measured, review of #1326). `parent_family` is every call site's own
    /// `nodes[parent_id].computed_style.font_family` — the enclosing IFC
    /// context's family — so `computed.font_family == parent_family` means
    /// Parley already has the right value from whichever ancestor last
    /// changed it, and no span-level override is needed at all.
    // The leading unconditional pushes (`FontSize` through `FontStyle`) read
    // as a `vec![]` candidate in isolation, but the conditional pushes further
    // down mean the whole function cannot be one literal.
    #[allow(clippy::vec_init_then_push)]
    pub(super) fn inline_style_props<'a>(
        computed: &'a crate::computed_style::ComputedStyle,
        parent_family: &str,
        vertical_align: parley::style::VerticalAlign,
        scale: f32,
        font_cx: &mut parley::FontContext,
        font_family_resolves: &std::cell::Cell<u64>,
    ) -> Vec<parley::style::StyleProperty<'a, Brush>> {
        let mut props: Vec<parley::style::StyleProperty<'a, Brush>> = Vec::new();
        if computed.font_family != parent_family {
            props.push(parley::style::StyleProperty::FontFamily(
                crate::fonts::shorten_family(crate::fonts::parley_font_family(
                    font_cx,
                    &computed.font_family,
                )),
            ));
            font_family_resolves.set(font_family_resolves.get() + 1);
        }
        props.push(parley::style::StyleProperty::FontSize(
            computed.font_size * scale,
        ));
        props.push(parley::style::StyleProperty::FontWeight(
            parley::style::FontWeight::new(computed.font_weight),
        ));
        props.push(parley::style::StyleProperty::FontStyle(
            computed.font_style.to_parley(),
        ));
        if let Some(color) = computed.color {
            props.push(parley::style::StyleProperty::Brush(Brush::Solid(color)));
        }
        // A wavy underline is painted by `paint::text` from a decoration span
        // (Parley has no wavy decoration), so a wavy element pushes no
        // `Underline` at all — and in particular does not turn one *off*. CSS
        // propagates an ancestor's decoration to every descendant's glyphs and a
        // descendant cannot remove it, so a misspelled word inside `<u>` or an
        // underlined link keeps its straight line and gains the squiggle, which
        // is what a browser draws (review of #836, finding 4).
        let wavy = computed.text_decoration.is_wavy_underline();
        if computed.text_decoration.underline && !wavy {
            props.push(parley::style::StyleProperty::Underline(true));
        }
        if computed.text_decoration.strikethrough {
            props.push(parley::style::StyleProperty::Strikethrough(true));
        }
        // `text-decoration-color`; see the sibling assignment in
        // `build_inline_layout` for why `currentcolor` pushes nothing. A wavy
        // element's colour belongs to its squiggle (the decoration span carries
        // it), not to an underline it inherited.
        if let Some(c) = computed.text_decoration.color {
            if !wavy {
                props.push(parley::style::StyleProperty::UnderlineBrush(Some(
                    Brush::Solid(c),
                )));
            }
            props.push(parley::style::StyleProperty::StrikethroughBrush(Some(
                Brush::Solid(c),
            )));
        }
        // Negated on the way out, for the reason spelled out at the sibling push
        // in [`Self::build_inline_layout`]: the field is CSS-signed (positive is
        // away from the text), parley's is baseline-up.
        //
        // **Always `None` in production, because no CSS path sets the field
        // today**: stylo parses `text-underline-offset` since 0.21, but
        // `ComputedStyle::from_stylo` does not read it (#580).
        if let Some(css_offset) = computed.text_underline_offset {
            props.push(parley::style::StyleProperty::UnderlineOffset(Some(
                -css_offset,
            )));
        }
        if let Some(lh) = computed.line_height.to_parley() {
            let scaled_lh = match lh {
                parley::style::LineHeight::Absolute(v) => {
                    parley::style::LineHeight::Absolute(v * scale)
                }
                other => other,
            };
            props.push(parley::style::StyleProperty::LineHeight(scaled_lh));
        }
        // letter-/word-spacing (#698), in CSS pixels — parley scales a pushed
        // `LetterSpacing`/`WordSpacing` by the builder's own factor, so this is
        // the sibling of the unscaled assignment in `build_inline_layout` and
        // not of the pre-scaled `FontSize` above.
        //
        // Unconditional, and that is the point: both properties inherit, so a
        // span nested in a spaced ancestor carries the ancestor's value and
        // pushing it changes nothing — while a span that declares
        // `letter-spacing: normal` inside one carries 0 and must push it to get
        // the reset CSS promises. A `!= 0.0` guard would drop exactly that push.
        props.push(parley::style::StyleProperty::LetterSpacing(
            computed.letter_spacing,
        ));
        props.push(parley::style::StyleProperty::WordSpacing(
            computed.word_spacing,
        ));
        // OpenType features and variations (#3305), unconditional for the
        // spacings' reason: a span's `normal` must reset an inherited list.
        // Borrowed from `computed`, not copied (#3382).
        props.extend(computed.font_settings.span_props());
        props.push(parley::style::StyleProperty::TextWrapMode(
            Self::text_wrap_mode(computed),
        ));
        props.push(parley::style::StyleProperty::WhiteSpaceCollapse(
            white_space_hanging(computed.white_space),
        ));
        // `word-break` and `line-break` inherit; pushed unconditionally for
        // the spacings' reason (#2388).
        props.push(parley::style::StyleProperty::WordBreak(
            computed.word_break.to_parley(),
        ));
        props.push(parley::style::StyleProperty::LineBreak(
            computed.line_break.to_parley(),
        ));
        // `hyphens` inherits too (#2621).
        props.push(parley::style::StyleProperty::Hyphens(hyphens_to_parley(
            computed.hyphens_none,
        )));
        // So does `overflow-wrap` (#2625): a span's own value, not only the
        // paragraph's.
        props.push(parley::style::StyleProperty::OverflowWrap(
            computed.overflow_wrap.to_parley(),
        ));
        // Unconditional for the reason the spacings are: parley's span style
        // inherits, and `vertical-align` does not (#1357).
        props.push(parley::style::StyleProperty::VerticalAlign(vertical_align));
        props
    }
}
